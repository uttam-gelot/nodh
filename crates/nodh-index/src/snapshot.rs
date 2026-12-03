//! Exporting one flow's rows to the destination as a standalone `SQLite` file.
//!
//! The index lives on the laptop. That is the right place for it — random writes to a
//! spinning disk are the slowest thing in the pipeline, and `nodh status` has to answer
//! with the drive unplugged. But it leaves the drive holding a mirror tree and no
//! record of *what nodh believed about it*: which files were current, how far the last
//! run got, where the source was. Lose the laptop and that is gone.
//!
//! So each run that changed something leaves a copy behind at `.nodh/index.sqlite`,
//! and [`import`] is how a machine takes it back — which the reconcile protocol does when
//! the drive's generation is ahead of the catalog's. Between snapshots the delta lives in
//! [`crate::journal`]; the two are read together, snapshot first.
//!
//! **Filtered, never a file copy.** One database per machine holds every flow's rows,
//! so copying `nodh.sqlite` onto a drive would put the file list of trees that drive has
//! never seen on it. The export therefore attaches a fresh database and inserts only the
//! rows belonging to that drive. A file copy would also be wrong for a second reason:
//! the index is in WAL mode, so it is three files on disk, and copying the first alone
//! yields a torn database.
//!
//! **Scoped to the destination, not to the flow.** There is one `index.sqlite` per
//! location, and two flows can write to one drive. Exporting a single flow's rows would
//! make each of them overwrite the other's snapshot, so the drive would end up
//! describing whichever flow ran last and nothing else. The filter is therefore every
//! flow whose destination is this location — which still excludes every tree the drive
//! has never seen.

use crate::location_file;
use crate::migrations::migrate;
use crate::store::{files, flows};
use nodh_core::{NodhError, Result, time};
use nodh_os::{Current, Platform as _};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Temporary name the export is built under before it is published.
const SNAPSHOT_STAGED: &str = "index.sqlite.new";

/// `app_meta` key naming the location a snapshot describes.
pub const META_LOCATION_UUID: &str = "snapshot_location_uuid";
/// `app_meta` key holding the generation the snapshot was written at.
pub const META_GENERATION: &str = "snapshot_generation";
/// `app_meta` key holding the identity of this particular snapshot.
pub const META_SNAPSHOT_ID: &str = "snapshot_id";
/// `app_meta` key holding when the snapshot was written, RFC 3339 UTC.
pub const META_WRITTEN_AT: &str = "snapshot_written_at";

/// What a snapshot stamps itself with, so a reader can place it without the manifest.
///
/// The two travel together because neither means much alone. The generation orders two
/// snapshots of the same history; the id says whether they *are* the same history. Two
/// machines writing to one drive independently both reach generation 5, and only the id
/// tells that apart from agreement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    /// How many snapshots the drive has received, counting this one.
    pub generation: u64,
    /// Identity of this snapshot. Minted fresh every time, by the caller — `nodh-index`
    /// has no uuid dependency and does not need one to compare two strings.
    pub id: String,
}

/// Writes a fresh snapshot to `dest_root` and rotates the previous one to `.bak`.
///
/// Returns the number of rows exported. `stamp` is what the caller is about to record in
/// `location.json` and in the catalog; it is written into the file too, so a reader can
/// tell what it is holding without the manifest beside it.
///
/// The staged file is renamed into place last, so the published name is either the
/// previous snapshot or the new one and never a partial write.
///
/// `SQLite` builds the export on the local disk, and only the finished file is copied to
/// the destination. On FAT32 under macOS, a new empty file gets a new inode number when
/// its first data is written. `SQLite` reads that as the database file being moved and
/// refuses every later write (`SQLITE_READONLY_DBMOVED`), so an export built on such a
/// drive never finished.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the destination cannot be written or the paths
/// cannot be rotated, [`NodhError::Catalog`] if the export itself fails, or
/// [`NodhError::Validation`] if the destination path is not valid UTF-8 — `ATTACH` takes
/// a string, and guessing at a lossy conversion would attach a *different* file.
pub fn publish(conn: &Connection, dst_id: i64, stamp: &Stamp, dest_root: &Path) -> Result<u64> {
    let dir = dest_root.join(location_file::NODH_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| NodhError::destination_io(&dir, e))?;

    let local = local_build_path(stamp);
    let rows = export(conn, dst_id, stamp, &local)?;
    let staged = dir.join(SNAPSHOT_STAGED);
    let copied = copy_durably(&local, &staged);
    discard(&local);
    copied.inspect_err(|_| discard(&staged))?;

    let published = location_file::snapshot_path(dest_root);
    let backup = location_file::snapshot_backup_path(dest_root);

    // One deep. The previous snapshot is worth keeping — it is the fallback if the
    // newest one turns out to be unreadable — but a second history level is a retention
    // policy, and this tool does not have one.
    if published.exists() {
        Current::rename_replace(&published, &backup).map_err(|e| {
            // The export is already written by this point. Failing without clearing it
            // would leave `index.sqlite.new` on the drive for good — nothing else knows
            // that name, so nothing else would ever tidy it up.
            discard(&staged);
            NodhError::destination_io(&backup, e)
        })?;
    }

    Current::rename_replace(&staged, &published).map_err(|e| {
        discard(&staged);
        NodhError::destination_io(&published, e)
    })?;

    Ok(rows)
}

/// Exports one destination's rows into a standalone database at `out`.
///
/// `dst_id` is the `locations` row of the destination: every flow writing there travels
/// with it. Returns the number of rows written. Any existing file at `out` is replaced.
///
/// # Errors
///
/// As [`publish`]. On failure `out` is deleted rather than left behind: a half-written
/// export that survives is worse than none, because the next thing to look at it would
/// have no way to tell it was incomplete.
pub fn export(conn: &Connection, dst_id: i64, stamp: &Stamp, out: &Path) -> Result<u64> {
    // `ATTACH` binds a string, and `to_string_lossy` on a path that is not UTF-8 would
    // silently name a *different* file. Refusing is the honest answer; the caller treats
    // a failed snapshot as a warning, so a destination with an undecodable path still
    // gets its files backed up.
    let out_str = out.to_str().ok_or_else(|| NodhError::Validation {
        message: format!(
            "cannot write an index snapshot to {}: the path is not valid UTF-8",
            out.display()
        ),
    })?;

    discard(out);
    create_schema(out).inspect_err(|_| discard(out))?;

    conn.execute("ATTACH DATABASE ?1 AS snap", [out_str])
        .map_err(|e| NodhError::catalog("snapshot_attach", e))?;

    let filled = fill(conn, dst_id, stamp);

    // Detached whether or not the fill worked: leaving `snap` attached would make the
    // next export on this connection fail with a name collision, and the connection
    // outlives this call.
    let detached = conn
        .execute_batch("DETACH DATABASE snap")
        .map_err(|e| NodhError::catalog("snapshot_detach", e));

    match (filled, detached) {
        (Ok(rows), Ok(())) => Ok(rows),
        (Err(e), _) | (Ok(_), Err(e)) => {
            discard(out);
            Err(e)
        }
    }
}

/// Where `publish` builds the export before it copies it to the drive. The process id
/// and the stamp id keep two runs, or two flows of one run, from sharing a file.
fn local_build_path(stamp: &Stamp) -> PathBuf {
    std::env::temp_dir().join(format!(
        "nodh-snapshot-{}-{}.sqlite",
        std::process::id(),
        stamp.id
    ))
}

/// Copies the finished export at `from` to `to` and waits until it is on the drive, so
/// the rename that publishes it never names a file whose bytes are still in memory.
fn copy_durably(from: &Path, to: &Path) -> Result<()> {
    let mut reader = std::fs::File::open(from).map_err(|e| NodhError::destination_io(from, e))?;
    let mut writer = std::fs::File::create(to).map_err(|e| NodhError::destination_io(to, e))?;
    std::io::copy(&mut reader, &mut writer).map_err(|e| NodhError::destination_io(to, e))?;
    writer
        .sync_all()
        .map_err(|e| NodhError::destination_io(to, e))
}

/// Creates the snapshot's tables by running the same migrations the index runs.
///
/// Not [`crate::connection::open`]: that forces WAL, and WAL means two sidecar files
/// beside the database. A snapshot has to be one self-contained file — the whole point
/// is that it can be picked up off a drive on its own — so it is opened in rollback
/// journal mode instead, which leaves nothing behind once the connection closes.
///
/// Reusing `migrate` rather than a hand-written `CREATE TABLE` is what guarantees the
/// snapshot's schema is byte-for-byte the index's, which is in turn what makes the
/// `SELECT *` copies below safe: both sides were built by the same ordered list of
/// statements, so both have the same columns in the same order, today and after the
/// next migration is appended.
fn create_schema(out: &Path) -> Result<()> {
    let mut conn = Connection::open(out).map_err(|e| NodhError::catalog("snapshot_create", e))?;
    conn.pragma_update(None, "journal_mode", "DELETE")
        .map_err(|e| NodhError::catalog("snapshot_journal_mode", e))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| NodhError::catalog("snapshot_foreign_keys", e))?;
    migrate(&mut conn)?;
    Ok(())
}

/// Copies one destination's rows into the attached `snap` database.
fn fill(conn: &Connection, dst_id: i64, stamp: &Stamp) -> Result<u64> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| NodhError::catalog("snapshot_begin", e))?;

    // `files.hardlink_of` points at another `files` row, so a bulk copy inserts children
    // before parents. That happens to survive without this — SQLite checks immediate
    // constraints at the end of the *statement*, not the row — but the copy below is not
    // one statement, and relying on which of its four the self-reference lands in is a
    // detail no future migration should have to keep in mind. The constraints are still
    // enforced; they are enforced at commit.
    tx.pragma_update(None, "defer_foreign_keys", true)
        .map_err(|e| NodhError::catalog("snapshot_defer_fk", e))?;

    let mut rows = 0_u64;

    // Parents first. Both ends of every flow travel with it: a snapshot that named a
    // source only by id would be unreadable away from the machine that wrote it.
    rows += count(
        tx.execute(
            "INSERT INTO snap.locations SELECT * FROM main.locations
             WHERE id = ?1
                OR id IN (SELECT src_id FROM main.flows WHERE dst_id = ?1)",
            [dst_id],
        )
        .map_err(|e| NodhError::catalog("snapshot_copy_locations", e))?,
    );

    // `locations.generation` counts what *this machine* has written to a location. That
    // count means nothing to another machine reading this file off the drive, and
    // leaving it populated would invite a reconcile that compares one machine's tally
    // against another's. `location.json` is the drive-side authority.
    tx.execute("UPDATE snap.locations SET generation = 0", [])
        .map_err(|e| NodhError::catalog("snapshot_reset_generation", e))?;

    for (op, sql) in [
        (
            "snapshot_copy_flows",
            "INSERT INTO snap.flows SELECT * FROM main.flows WHERE dst_id = ?1",
        ),
        (
            "snapshot_copy_files",
            "INSERT INTO snap.files SELECT * FROM main.files
             WHERE flow_id IN (SELECT id FROM main.flows WHERE dst_id = ?1)",
        ),
        (
            "snapshot_copy_runs",
            "INSERT INTO snap.runs SELECT * FROM main.runs
             WHERE flow_id IN (SELECT id FROM main.flows WHERE dst_id = ?1)",
        ),
    ] {
        rows += count(
            tx.execute(sql, [dst_id])
                .map_err(|e| NodhError::catalog(op, e))?,
        );
    }

    let location_uuid: String = tx
        .query_row(
            "SELECT uuid FROM main.locations WHERE id = ?1",
            [dst_id],
            |r| r.get(0),
        )
        .map_err(|e| NodhError::catalog("snapshot_location_uuid", e))?;

    for (key, value) in [
        (META_LOCATION_UUID, location_uuid),
        (META_GENERATION, stamp.generation.to_string()),
        (META_SNAPSHOT_ID, stamp.id.clone()),
        (META_WRITTEN_AT, time::now_rfc3339()),
    ] {
        tx.execute(
            "INSERT INTO snap.app_meta (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, value],
        )
        .map_err(|e| NodhError::catalog("snapshot_write_meta", e))?;
    }

    tx.commit()
        .map_err(|e| NodhError::catalog("snapshot_commit", e))?;
    Ok(rows)
}

/// Deletes a database file and the WAL sidecars an interrupted attempt may have left.
///
/// Best effort on purpose: this runs on the failure path, and a snapshot that cannot be
/// cleaned up is not a reason to fail a backup whose files are already copied.
fn discard(path: &Path) {
    std::fs::remove_file(path).ok();
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        std::fs::remove_file(PathBuf::from(sidecar)).ok();
    }
}

/// Widens a row count without a fallible cast in the middle of a statement list.
fn count(changed: usize) -> u64 {
    u64::try_from(changed).unwrap_or(u64::MAX)
}

/// Opens a published snapshot for reading. Test support and future readers.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the file cannot be opened.
pub fn open(path: &Path) -> Result<Connection> {
    Connection::open(path).map_err(|e| NodhError::catalog("snapshot_open", e))
}

/// Reads one of the `app_meta` values a snapshot stamps itself with.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    conn.query_row("SELECT value FROM app_meta WHERE key = ?1", [key], |r| {
        r.get(0)
    })
    .optional()
    .map_err(|e| NodhError::catalog("snapshot_read_meta", e))
}

/// What [`import`] took off a drive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Imported {
    /// Flows the drive and this catalog both know about, and which were replaced.
    pub flows: usize,
    /// File rows written.
    pub rows: u64,
    /// Names of flows the drive carries that this catalog has never heard of.
    pub skipped: Vec<String>,
}

/// Replaces this catalog's picture of a drive's flows with the drive's own.
///
/// Called when the drive's generation is ahead of the catalog's: another machine backed
/// up to it, or this machine's catalog was rolled back. Either way the drive is the
/// authoritative side, so the merge is a *replacement* per flow, not a union. See
/// [`files::delete_for_flow`] for why the two mistakes are not symmetric.
///
/// Matched on flow **uuid**. A `files.id` or a `flows.id` is assigned by whichever
/// catalog inserted the row, so nothing in a snapshot addressed by id resolves here. A
/// flow the drive carries that this catalog has never seen is reported in
/// [`Imported::skipped`] rather than created: registering locations and flows from a
/// drive is `nodh reindex`, which is M5.
///
/// A Rust loop rather than `ATTACH` and `INSERT ... SELECT`. The SQL version would have
/// to spell out all of [`crate::models::FILE_COLUMNS`] with `flow_id` and `hardlink_of`
/// remapped mid-statement, plus a self-join to fix the links up afterwards. Going through
/// [`crate::FileRow`] and [`files::upsert`] reuses the row mapping that is already tested
/// and keeps the column list in the one place that owns it.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the snapshot cannot be read or the catalog cannot be
/// written. Nothing is committed unless all of it is: a failure part-way must not leave a
/// flow's rows deleted and not replaced.
pub fn import(conn: &Connection, snapshot: &Path) -> Result<Imported> {
    let snap = open(snapshot)?;

    let mut ours: HashMap<String, i64> = HashMap::new();
    for row in flows::list(conn)? {
        ours.insert(row.flow.uuid, row.id);
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| NodhError::catalog("snapshot_import_begin", e))?;

    let mut imported = Imported::default();
    for theirs in flows::list(&snap)? {
        let Some(&our_id) = ours.get(&theirs.flow.uuid) else {
            imported.skipped.push(theirs.flow.name);
            continue;
        };
        imported.rows += replace_flow(&tx, &snap, theirs.id, our_id)?;
        imported.flows += 1;
    }

    tx.commit()
        .map_err(|e| NodhError::catalog("snapshot_import_commit", e))?;
    Ok(imported)
}

/// Replaces `our_id`'s rows with a matching flow's rows from `snapshot`, if it has one.
///
/// Scoped to one flow, unlike [`import`] — which rewrites every flow the snapshot knows
/// about, by design, for the mount-time reconcile case. `nodh reindex <flow>` names exactly
/// one flow, and rewriting other flows on the same drive as a side effect of that command
/// would be a surprising, unrequested change to catalog history the operator did not ask
/// to touch.
///
/// `Ok(None)` means the snapshot has nothing for this flow — absent entirely, or a drive
/// that has never carried it. That is a normal outcome for the caller to fall back from,
/// not an error.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the snapshot cannot be read or the catalog cannot be
/// written.
pub fn import_flow(
    conn: &Connection,
    snapshot: &Path,
    flow_uuid: &str,
    our_id: i64,
) -> Result<Option<u64>> {
    let snap = open(snapshot)?;

    let Some(their_id) = flows::list(&snap)?
        .into_iter()
        .find(|row| row.flow.uuid == flow_uuid)
        .map(|row| row.id)
    else {
        return Ok(None);
    };

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| NodhError::catalog("snapshot_import_flow_begin", e))?;
    let written = replace_flow(&tx, &snap, their_id, our_id)?;
    tx.commit()
        .map_err(|e| NodhError::catalog("snapshot_import_flow_commit", e))?;
    Ok(Some(written))
}

/// Replaces one flow's rows in `tx` with the ones the snapshot holds for it.
fn replace_flow(tx: &Connection, snap: &Connection, their_id: i64, our_id: i64) -> Result<u64> {
    files::delete_for_flow(tx, our_id)?;

    // Only rows that *can* be a hard link parent are remembered, which is what keeps this
    // proportional to the links rather than to the tree. A cluster's paths are all this
    // needs; the ids on either side are meaningless to the other.
    let mut parents: HashMap<i64, PathBuf> = HashMap::new();
    let mut children: Vec<(PathBuf, i64)> = Vec::new();
    let mut written = 0_u64;

    // `for_each` hands rows to a closure that cannot return, so the first error is
    // captured and re-raised once the walk is over.
    let mut failure: Option<NodhError> = None;
    files::for_each(snap, their_id, &mut |row| {
        if failure.is_some() {
            return;
        }
        if row.meta.nlink > 1 {
            parents.insert(row.id, row.rel_path.clone());
        }
        if let Some(parent) = row.hardlink_of {
            children.push((row.rel_path.clone(), parent));
        }

        let outcome = files::upsert(
            tx,
            &files::FileWrite {
                flow_id: our_id,
                rel_path: &row.rel_path,
                kind: row.kind,
                meta: &row.meta,
                state: row.state,
                // The snapshot's `last_run_id` addresses a `runs` row this catalog does
                // not have. Runs are not imported: another machine's run history is not
                // this machine's.
                run_id: None,
                link_target: row.link_target.as_deref(),
                // Resolved below, once every row has an id here.
                hardlink_of: None,
                meta_offloaded: row.meta_offloaded,
                content_hash: row.content_hash.as_deref(),
                error: row.error.as_deref(),
                // Dropped, not carried. A partial belongs to the machine whose process
                // staged it — the staged name holds that machine's pid, and the bytes
                // were hashed by a run this catalog knows nothing about. Importing the
                // claim would have this machine resume a copy it never started.
                bytes_done: 0,
                staged_name: None,
            },
        );
        match outcome {
            Ok(_) => written += 1,
            Err(e) => failure = Some(e),
        }
    })?;
    if let Some(e) = failure {
        return Err(e);
    }

    for (child_path, their_parent) in children {
        // A parent the snapshot names but does not carry is dropped rather than errored:
        // the relationship is a restore-time optimisation on filesystems without hard
        // links, never worth refusing an import over.
        let Some(parent_path) = parents.get(&their_parent) else {
            continue;
        };
        let (Some(parent), Some(child)) = (
            files::get_by_rel_path(tx, our_id, parent_path)?,
            files::get_by_rel_path(tx, our_id, &child_path)?,
        ) else {
            continue;
        };
        files::set_hardlink_of(tx, child.id, Some(parent.id))?;
    }

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::open_in_memory;
    use crate::store::{flows, locations};
    use nodh_core::meta::{EntryKind, FileState, Meta};
    use nodh_core::{Flow, Location, LocationCaps, LocationKind};
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-snapshot-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    /// A stamp whose id is derived from the generation, so a test can name either one.
    fn stamp(generation: u64) -> Stamp {
        Stamp {
            generation,
            id: format!("snap-{generation}"),
        }
    }

    fn location(name: &str, path: &str) -> Location {
        Location {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            kind: LocationKind::Local,
            path: PathBuf::from(path),
            volume_id: None,
            caps: LocationCaps::default(),
            s3: None,
            probed_at: None,
            created_at: "2026-08-08T00:00:00Z".to_owned(),
        }
    }

    /// Two flows sharing one destination, and a third flow onto a second destination
    /// that must never appear in the first one's snapshot.
    struct Seeded {
        conn: Connection,
        /// The destination two flows write to.
        dst: i64,
        /// A second destination, with its own flow.
        other: i64,
        /// One of the two flows writing to `dst`.
        flow: i64,
    }

    fn seeded() -> Seeded {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();

        let src_a = locations::insert(&conn, &location("srca", "/src/a")).unwrap();
        let src_b = locations::insert(&conn, &location("srcb", "/src/b")).unwrap();
        let src_c = locations::insert(&conn, &location("srcc", "/src/c")).unwrap();
        let dst = locations::insert(&conn, &location("dst", "/dst")).unwrap();
        let other = locations::insert(&conn, &location("other", "/other")).unwrap();

        let mut flow = 0;
        for (name, src, into) in [
            ("one", src_a, dst),
            ("two", src_b, dst),
            ("elsewhere", src_c, other),
        ] {
            let id = flows::insert(
                &conn,
                &Flow {
                    uuid: format!("uuid-{name}"),
                    name: name.to_owned(),
                    src_id: src,
                    dst_id: into,
                    dest_prefix: PathBuf::from(name),
                    excludes: Vec::new(),
                    created_at: "2026-08-08T00:00:00Z".to_owned(),
                },
            )
            .unwrap();
            add_file(&conn, id, &format!("{name}.txt"));
            if name == "one" {
                flow = id;
            }
        }
        Seeded {
            conn,
            dst,
            other,
            flow,
        }
    }

    fn file_meta() -> Meta {
        Meta {
            size: 4096,
            mtime_ns: 1_700_000_000_000_000_000,
            ctime_ns: 1_700_000_000_000_000_001,
            btime_ns: None,
            atime_ns: 1_700_000_000_000_000_002,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 16_777_233,
            ino: 12_345_678,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    fn add_file(conn: &Connection, flow_id: i64, rel: &str) {
        use crate::store::files::{self, FileWrite};
        files::upsert(
            conn,
            &FileWrite {
                flow_id,
                rel_path: Path::new(rel),
                kind: EntryKind::File,
                meta: &file_meta(),
                link_target: None,
                hardlink_of: None,
                meta_offloaded: false,
                content_hash: None,
                state: FileState::Copied,
                run_id: Some(1),
                error: None,
                bytes_done: 0,
                staged_name: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn a_snapshot_carries_this_drives_flows_and_no_others() {
        // The obligation the whole module exists for, in both directions. Every flow
        // writing to this drive is in the file, because there is one snapshot per drive
        // and a per-flow export would have each of them overwrite the other. No flow
        // writing anywhere else is, because a drive must never end up carrying the file
        // list of a tree it has never seen.
        let fx = seeded();
        let dir = TempDir::new("one-drive");
        let out = dir.0.join("snap.sqlite");

        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let snap = open(&out).unwrap();
        let flows: Vec<String> = snap
            .prepare("SELECT name FROM flows ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(flows, ["one", "two"]);

        let files: i64 = snap
            .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(files, 2, "one per flow on this drive");

        // The destination and both its sources. Not `srcc`, and not `other`.
        let names: Vec<String> = snap
            .prepare("SELECT name FROM locations ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(names, ["dst", "srca", "srcb"]);
    }

    #[test]
    fn a_snapshot_is_one_self_contained_file() {
        // WAL would leave `-wal` and `-shm` beside it, and a snapshot picked up off a
        // drive without them is torn.
        let fx = seeded();
        let dir = TempDir::new("selfcontained");
        let out = dir.0.join("snap.sqlite");

        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let leftovers: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, ["snap.sqlite"], "{leftovers:?}");
    }

    #[test]
    fn a_snapshot_opens_as_an_ordinary_index() {
        let fx = seeded();
        let dir = TempDir::new("readable");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(3), &out).unwrap();

        let snap = open(&out).unwrap();
        assert_eq!(
            crate::migrations::user_version(&snap).unwrap(),
            crate::migrations::latest_version()
        );
        assert_eq!(
            meta(&snap, META_LOCATION_UUID).unwrap().as_deref(),
            Some("uuid-dst")
        );
        assert_eq!(meta(&snap, META_GENERATION).unwrap().as_deref(), Some("3"));
        assert_eq!(
            meta(&snap, META_SNAPSHOT_ID).unwrap().as_deref(),
            Some("snap-3")
        );
        assert!(meta(&snap, META_WRITTEN_AT).unwrap().is_some());
    }

    #[test]
    fn the_snapshot_id_is_what_tells_two_histories_apart() {
        // Same generation, different id. Nothing in the file's *contents* distinguishes
        // these two — that is the whole case the id exists for, and it is why reconcile
        // compares identifiers rather than counters alone.
        let fx = seeded();
        let dir = TempDir::new("identity");
        let mine = dir.0.join("mine.sqlite");
        let theirs = dir.0.join("theirs.sqlite");

        let generation = 5;
        export(
            &fx.conn,
            fx.dst,
            &Stamp {
                generation,
                id: "from-the-laptop".to_owned(),
            },
            &mine,
        )
        .unwrap();
        export(
            &fx.conn,
            fx.dst,
            &Stamp {
                generation,
                id: "from-the-other-machine".to_owned(),
            },
            &theirs,
        )
        .unwrap();

        let a = open(&mine).unwrap();
        let b = open(&theirs).unwrap();
        assert_eq!(
            meta(&a, META_GENERATION).unwrap(),
            meta(&b, META_GENERATION).unwrap()
        );
        assert_ne!(
            meta(&a, META_SNAPSHOT_ID).unwrap(),
            meta(&b, META_SNAPSHOT_ID).unwrap()
        );
    }

    #[test]
    fn a_hardlinked_pair_exports_without_a_foreign_key_error() {
        // `files.hardlink_of` is a self-reference, so the copy inserts a child before
        // its parent. Guards the case, not the mechanism: this passes with or without
        // `defer_foreign_keys` today, and the point is that it keeps passing.
        let fx = seeded();
        add_file(&fx.conn, fx.flow, "link.txt");
        fx.conn
            .execute(
                "UPDATE files SET hardlink_of = (SELECT max(id) FROM files WHERE flow_id = ?1)
                 WHERE flow_id = ?1 AND rel_path = x'6f6e652e747874'",
                [fx.flow],
            )
            .unwrap();

        let dir = TempDir::new("hardlink");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let snap = open(&out).unwrap();
        let linked: i64 = snap
            .query_row(
                "SELECT count(*) FROM files WHERE hardlink_of IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(linked, 1, "the hardlink must survive the export");
    }

    #[test]
    fn the_locations_generation_is_not_carried_onto_the_drive() {
        // It counts what this machine wrote. Another machine reading the file must not
        // mistake it for its own tally.
        let fx = seeded();
        locations::set_snapshot(&fx.conn, fx.dst, 9, Some("snap-9")).unwrap();

        let dir = TempDir::new("gen");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(10), &out).unwrap();

        let snap = open(&out).unwrap();
        let carried: i64 = snap
            .query_row("SELECT max(generation) FROM locations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(carried, 0);
    }

    #[test]
    fn publishing_twice_keeps_the_previous_snapshot_one_deep() {
        let fx = seeded();
        let dir = TempDir::new("rotate");

        publish(&fx.conn, fx.dst, &stamp(1), &dir.0).unwrap();
        assert!(location_file::snapshot_path(&dir.0).is_file());
        assert!(!location_file::snapshot_backup_path(&dir.0).exists());

        publish(&fx.conn, fx.dst, &stamp(2), &dir.0).unwrap();
        publish(&fx.conn, fx.dst, &stamp(3), &dir.0).unwrap();

        let nodh_dir = dir.0.join(location_file::NODH_DIR);
        let mut names: Vec<_> = std::fs::read_dir(&nodh_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["index.sqlite", "index.sqlite.bak"], "{names:?}");

        // The .bak is the one before last, not the one before that.
        let backup = open(&location_file::snapshot_backup_path(&dir.0)).unwrap();
        assert_eq!(
            meta(&backup, META_GENERATION).unwrap().as_deref(),
            Some("2")
        );
    }

    #[test]
    fn publishing_leaves_nothing_behind_on_the_local_disk_or_the_drive() {
        // The export is built in the temp folder and copied over, so both the local
        // build and the staged name on the drive have to be gone afterwards.
        let fx = seeded();
        let dir = TempDir::new("local");
        let stamp = stamp(7);

        publish(&fx.conn, fx.dst, &stamp, &dir.0).unwrap();

        assert!(!local_build_path(&stamp).exists());
        let nodh_dir = dir.0.join(location_file::NODH_DIR);
        assert!(!nodh_dir.join(SNAPSHOT_STAGED).exists());
        let snap = open(&location_file::snapshot_path(&dir.0)).unwrap();
        assert_eq!(meta(&snap, META_GENERATION).unwrap().as_deref(), Some("7"));
    }

    #[test]
    fn a_failed_export_leaves_no_file_to_mistake_for_a_snapshot() {
        let fx = seeded();
        let dir = TempDir::new("failed");
        let out = dir.0.join("snap.sqlite");

        // No location has this id, so the uuid lookup inside the transaction fails.
        assert!(export(&fx.conn, 4004, &stamp(1), &out).is_err());
        assert!(!out.exists());
    }

    #[test]
    fn exporting_twice_to_the_same_path_replaces_it() {
        let fx = seeded();
        let dir = TempDir::new("replace");
        let out = dir.0.join("snap.sqlite");

        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();
        export(&fx.conn, fx.other, &stamp(2), &out).unwrap();

        let snap = open(&out).unwrap();
        assert_eq!(
            meta(&snap, META_LOCATION_UUID).unwrap().as_deref(),
            Some("uuid-other")
        );
    }

    /// A catalog on a different machine: the same flow uuids, deliberately different ids.
    ///
    /// The ids differ because `elsewhere` is registered first here and last there. An
    /// import that matched on id instead of uuid would file rows under the wrong flow,
    /// and this is what makes that fail loudly rather than silently.
    fn other_machine() -> (Connection, i64) {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();

        let src_c = locations::insert(&conn, &location("srcc", "/src/c")).unwrap();
        let src_a = locations::insert(&conn, &location("srca", "/src/a")).unwrap();
        let dst = locations::insert(&conn, &location("dst", "/dst")).unwrap();
        let other = locations::insert(&conn, &location("other", "/other")).unwrap();

        let mut one = 0;
        for (name, src, into) in [("elsewhere", src_c, other), ("one", src_a, dst)] {
            let id = flows::insert(
                &conn,
                &Flow {
                    uuid: format!("uuid-{name}"),
                    name: name.to_owned(),
                    src_id: src,
                    dst_id: into,
                    dest_prefix: PathBuf::from(name),
                    excludes: Vec::new(),
                    created_at: "2026-08-08T00:00:00Z".to_owned(),
                },
            )
            .unwrap();
            if name == "one" {
                one = id;
            }
        }
        (conn, one)
    }

    #[test]
    fn importing_replaces_a_flows_rows_rather_than_merging_them() {
        // The drive is the authoritative side, so a row this machine believes in and the
        // drive has no record of has to go. Keeping it would make the next diff report
        // SKIP for a file that is not on the drive — which is a file lost at restore
        // time, not a re-copy.
        let fx = seeded();
        let dir = TempDir::new("import-replace");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let (mine, one) = other_machine();
        add_file(&mine, one, "one.txt");
        add_file(&mine, one, "stale.txt");

        let imported = import(&mine, &out).unwrap();

        assert_eq!(imported.flows, 1, "only `one` is on both sides");
        assert_eq!(imported.rows, 1);
        assert!(imported.skipped.contains(&"two".to_owned()), "{imported:?}");

        assert!(
            files::get_by_rel_path(&mine, one, Path::new("one.txt"))
                .unwrap()
                .is_some()
        );
        assert!(
            files::get_by_rel_path(&mine, one, Path::new("stale.txt"))
                .unwrap()
                .is_none(),
            "a row the drive never knew about must not survive the adoption"
        );
    }

    #[test]
    fn importing_leaves_a_flow_the_drive_does_not_carry_alone() {
        // `elsewhere` backs up to a different drive entirely. Adopting this one must not
        // touch it.
        let fx = seeded();
        let dir = TempDir::new("import-untouched");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let (mine, _) = other_machine();
        let elsewhere = flows::find_by_name(&mine, "elsewhere").unwrap().unwrap().id;
        add_file(&mine, elsewhere, "untouched.txt");

        import(&mine, &out).unwrap();

        assert!(
            files::get_by_rel_path(&mine, elsewhere, Path::new("untouched.txt"))
                .unwrap()
                .is_some(),
            "a flow writing to another drive was caught in the adoption"
        );
    }

    #[test]
    fn a_hardlink_survives_an_import_with_ids_that_do_not_match() {
        // `files.hardlink_of` is an id, and the two catalogs number their rows
        // differently. Carrying the number across would point the link at whatever row
        // happened to land on it here.
        let fx = seeded();
        add_file(&fx.conn, fx.flow, "link.txt");
        fx.conn
            .execute("UPDATE files SET nlink = 2 WHERE flow_id = ?1", [fx.flow])
            .unwrap();
        fx.conn
            .execute(
                "UPDATE files SET hardlink_of = (SELECT max(id) FROM files WHERE flow_id = ?1)
                 WHERE flow_id = ?1 AND rel_path = x'6f6e652e747874'",
                [fx.flow],
            )
            .unwrap();

        let dir = TempDir::new("import-hardlink");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let (mine, one) = other_machine();
        import(&mine, &out).unwrap();

        let parent = files::get_by_rel_path(&mine, one, Path::new("link.txt"))
            .unwrap()
            .unwrap();
        let child = files::get_by_rel_path(&mine, one, Path::new("one.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(child.hardlink_of, Some(parent.id));
    }

    #[test]
    fn import_flow_replaces_only_the_named_flows_rows() {
        // `nodh reindex <flow>` names exactly one flow. Importing from a snapshot that also
        // carries a second flow on the same drive must not touch that second flow's rows.
        let fx = seeded();
        let dir = TempDir::new("import-flow-scoped");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let (mine, one) = other_machine();
        let dst = locations::find_by_name(&mine, "dst").unwrap().unwrap().id;
        let src_b = locations::insert(&mine, &location("srcb", "/src/b")).unwrap();
        let two = flows::insert(
            &mine,
            &Flow {
                uuid: "uuid-two".to_owned(),
                name: "two".to_owned(),
                src_id: src_b,
                dst_id: dst,
                dest_prefix: PathBuf::from("two"),
                excludes: Vec::new(),
                created_at: "2026-08-08T00:00:00Z".to_owned(),
            },
        )
        .unwrap();
        add_file(&mine, two, "local-only.txt");
        add_file(&mine, one, "stale.txt");

        let written = import_flow(&mine, &out, "uuid-one", one).unwrap();

        assert_eq!(written, Some(1));
        assert!(
            files::get_by_rel_path(&mine, one, Path::new("one.txt"))
                .unwrap()
                .is_some()
        );
        assert!(
            files::get_by_rel_path(&mine, one, Path::new("stale.txt"))
                .unwrap()
                .is_none(),
            "a row the drive never knew about must not survive the adoption"
        );
        assert!(
            files::get_by_rel_path(&mine, two, Path::new("local-only.txt"))
                .unwrap()
                .is_some(),
            "a flow not named in the import_flow call must be untouched"
        );
    }

    #[test]
    fn import_flow_with_nothing_on_the_drive_for_it_returns_none() {
        let fx = seeded();
        let dir = TempDir::new("import-flow-absent");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let (mine, _) = other_machine();
        let elsewhere = flows::find_by_name(&mine, "elsewhere").unwrap().unwrap().id;

        let written = import_flow(&mine, &out, "uuid-does-not-exist", elsewhere).unwrap();
        assert_eq!(written, None);
    }

    #[test]
    fn importing_a_snapshot_of_flows_this_catalog_has_never_seen_changes_nothing() {
        // The `nodh reindex` case, which is M5. Naming the flows is all this can honestly
        // do about it.
        let fx = seeded();
        let dir = TempDir::new("import-unknown");
        let out = dir.0.join("snap.sqlite");
        export(&fx.conn, fx.dst, &stamp(1), &out).unwrap();

        let mut empty = open_in_memory().unwrap();
        migrate(&mut empty).unwrap();

        let imported = import(&empty, &out).unwrap();
        assert_eq!(imported.flows, 0);
        assert_eq!(imported.rows, 0);
        assert_eq!(imported.skipped, ["one", "two"]);
    }
}
