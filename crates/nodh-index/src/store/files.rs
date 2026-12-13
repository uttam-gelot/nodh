//! Queries against `files`.
//!
//! One row per tracked entry per flow, written once per run: the copy loop looks a
//! path up, decides what to do, does it, and records the outcome.
//!
//! A file large enough to be worth resuming writes more than once. Every 64 MiB the copy
//! loop syncs the staging slot and upserts the row at `state = copying`, carrying
//! `bytes_done`, `staged_name` and the source metadata that prefix was read from — which
//! is what lets the next run decide whether appending to it is still sound. Everything
//! smaller never reaches a checkpoint and is still written exactly once.
//!
//! Every write stamps `last_run_id`, including the ones for entries that did not
//! change. That is what makes the end-of-run sweep possible: a row this run did not
//! touch is a path that is no longer at the source.

use crate::models::{FILE_COLUMNS, FileRow, i64_from_u32, i64_from_u64, path_to_bytes};
use nodh_core::meta::{EntryKind, FileState, Meta};
use nodh_core::xattr_codec;
use nodh_core::{NodhError, Result, time};
use rusqlite::{Connection, OptionalExtension, params};
use std::fmt::Write as _;
use std::ops::ControlFlow;
use std::path::Path;

/// The change-detection lookup, run once per walked entry.
///
/// A prepared point query on the `(flow_id, rel_path)` unique index costs a few
/// microseconds against a warm page cache, so a million-file walk spends a handful of
/// seconds here at constant memory. If that ever stops holding, the escape hatch is
/// to spill the walk into a temp table and merge-join it.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails or a row holds a discriminant this
/// build does not understand.
pub fn get_by_rel_path(
    conn: &Connection,
    flow_id: i64,
    rel_path: &Path,
) -> Result<Option<FileRow>> {
    // Cached: a backup calls this once per walked entry, and re-parsing the SQL each
    // time was about a third of a no-change run.
    let sql = format!("SELECT {FILE_COLUMNS} FROM files WHERE flow_id = ?1 AND rel_path = ?2");
    conn.prepare_cached(&sql)
        .and_then(|mut stmt| {
            stmt.query_row(params![flow_id, path_to_bytes(rel_path)], FileRow::from_row)
                .optional()
        })
        .map_err(|e| NodhError::catalog("files_get_by_rel_path", e))
}

/// Reads one tracked file row by its stable catalog id.
///
/// UI actions use the id from browse results so tag, note, and reveal operations still
/// target the selected entry if another file has the same relative path in another Flow.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails or a row holds a value this build
/// cannot decode.
pub fn get_by_id(conn: &Connection, file_id: i64) -> Result<Option<FileRow>> {
    let sql = format!("SELECT {FILE_COLUMNS} FROM files WHERE id = ?1");
    conn.query_row(&sql, params![file_id], FileRow::from_row)
        .optional()
        .map_err(|e| NodhError::catalog("files_get_by_id", e))
}

/// Everything one entry's row holds, for a single [`upsert`].
///
/// A struct rather than a dozen positional arguments because the row has twenty-seven
/// columns and the callers differ in which of them they have something to say about. A
/// skipped entry, a fresh copy, a metadata-only touch-up and a failure are all the same
/// write with different fields set, which is easier to keep correct than four functions
/// that each remember a different subset.
#[derive(Debug)]
pub struct FileWrite<'a> {
    /// Which flow this entry belongs to.
    pub flow_id: i64,
    /// Path relative to the flow's source root.
    pub rel_path: &'a Path,
    /// What kind of entry it is.
    pub kind: EntryKind,
    /// Source metadata as of this run.
    pub meta: &'a Meta,
    /// Where the entry ended up in the copy lifecycle.
    pub state: FileState,
    /// The run recording this, stamped into `last_run_id`.
    pub run_id: Option<i64>,
    /// Raw symlink target, for [`EntryKind::Symlink`].
    pub link_target: Option<&'a Path>,
    /// The `files.id` this entry shares an inode with, when the destination could not
    /// hold a hard link and the bytes were copied a second time.
    pub hardlink_of: Option<i64>,
    /// Whether the destination could not store some of this entry's metadata.
    pub meta_offloaded: bool,
    /// BLAKE3-256 of the content, hashed during the copy.
    pub content_hash: Option<&'a [u8]>,
    /// Why the attempt failed, for [`FileState::Failed`].
    pub error: Option<&'a str>,
    /// Bytes of this file already staged at the destination and made durable.
    ///
    /// Non-zero only on a checkpoint, where it travels with `staged_name` and with the
    /// source metadata the prefix was read from. Zero on every other write, which is
    /// what makes the last write of a completed copy clear the resume state.
    pub bytes_done: u64,
    /// The staging slot holding those bytes, e.g. `tmp/<uuid>-<pid>-0`.
    pub staged_name: Option<&'a str>,
}

/// Inserts or replaces the tracked state for one entry.
///
/// Upsert rather than select-then-insert so a re-run updates in place instead of
/// colliding on `UNIQUE (flow_id, rel_path)`.
///
/// `content_hash` is left alone when `None` rather than cleared. A metadata-only
/// reapplication does not re-read the bytes, so it has no hash to offer — and
/// overwriting the one from the last real copy would throw away what `nodh verify` needs.
///
/// `bytes_done` and `staged_name` are *not* treated that way: they are written exactly as
/// given, so the write that records a finished copy is also the write that forgets the
/// partial it was resumed from. Coalescing them would leave a completed file pointing at a
/// staging slot that no longer exists.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the write fails.
pub fn upsert(conn: &Connection, write: &FileWrite<'_>) -> Result<i64> {
    let meta = write.meta;
    let now = time::now_rfc3339();
    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO files (
                 flow_id, rel_path, kind, size, mtime_ns, ctime_ns, btime_ns, atime_ns,
                 mode, uid, gid, bsd_flags, src_dev, src_ino, nlink, link_target, state,
                 xattrs, acl, hardlink_of, meta_offloaded, content_hash, last_run_id, error,
                 bytes_done, staged_name, state_changed_at, win_attrs
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                     ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28)
             ON CONFLICT (flow_id, rel_path) DO UPDATE SET
                 kind = excluded.kind,
                 size = excluded.size,
                 mtime_ns = excluded.mtime_ns,
                 ctime_ns = excluded.ctime_ns,
                 btime_ns = excluded.btime_ns,
                 atime_ns = excluded.atime_ns,
                 mode = excluded.mode,
                 uid = excluded.uid,
                 gid = excluded.gid,
                 bsd_flags = excluded.bsd_flags,
                 src_dev = excluded.src_dev,
                 src_ino = excluded.src_ino,
                 nlink = excluded.nlink,
                 link_target = excluded.link_target,
                 state = excluded.state,
                 xattrs = excluded.xattrs,
                 acl = excluded.acl,
                 win_attrs = excluded.win_attrs,
                 hardlink_of = excluded.hardlink_of,
                 meta_offloaded = excluded.meta_offloaded,
                 content_hash = coalesce(excluded.content_hash, files.content_hash),
                 last_run_id = excluded.last_run_id,
                 error = excluded.error,
                 bytes_done = excluded.bytes_done,
                 staged_name = excluded.staged_name,
                 state_changed_at = CASE WHEN files.state != excluded.state
                                         THEN excluded.state_changed_at
                                         ELSE files.state_changed_at END
             RETURNING id",
        )
        .map_err(|e| NodhError::catalog("files_upsert_prepare", e))?;

    stmt.query_row(
        params![
            write.flow_id,
            path_to_bytes(write.rel_path),
            write.kind.as_i64(),
            i64_from_u64(meta.size),
            ns_to_i64(meta.mtime_ns),
            ns_to_i64(meta.ctime_ns),
            meta.btime_ns.map(ns_to_i64),
            ns_to_i64(meta.atime_ns),
            i64_from_u32(meta.mode),
            i64_from_u32(meta.uid),
            i64_from_u32(meta.gid),
            i64_from_u32(meta.flags),
            i64_from_u64(meta.dev),
            i64_from_u64(meta.ino),
            i64_from_u64(meta.nlink),
            write.link_target.map(path_to_bytes),
            write.state.as_i64(),
            xattr_codec::encode(&meta.xattrs),
            meta.acl.as_deref(),
            write.hardlink_of,
            i64::from(write.meta_offloaded),
            write.content_hash,
            write.run_id,
            write.error,
            i64_from_u64(write.bytes_done),
            write.staged_name,
            now,
            meta.win_attrs.map(i64::from),
        ],
        |row| row.get(0),
    )
    .map_err(|e| NodhError::catalog("files_upsert", e))
}

/// Stamps `last_run_id` on an entry this run inspected and left alone.
///
/// The cheap write for the SKIP branch, which is almost every entry on almost every
/// run. Without it a file that never changes would look untouched to the end-of-run
/// sweep and be marked as deleted from the source.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the update fails.
pub fn touch(conn: &Connection, id: i64, run_id: i64) -> Result<()> {
    conn.prepare_cached("UPDATE files SET last_run_id = ?2 WHERE id = ?1")
        .and_then(|mut stmt| stmt.execute(params![id, run_id]))
        .map_err(|e| NodhError::catalog("files_touch", e))?;
    Ok(())
}

/// Removes every tracked entry of one flow, and returns how many went.
///
/// Called by [`crate::snapshot::import`]/[`crate::snapshot::import_flow`], adopting a
/// drive whose picture of a flow is newer than this machine's, and by `nodh reindex` before
/// it rebuilds a flow's rows from scratch. It is a delete rather than a merge on purpose: a
/// local row the drive has no record of is one this machine believes in and the
/// authoritative side does not, and leaving it would make the next diff report SKIP for a
/// file that is not on the drive. Dropping it costs one re-copy; keeping it loses the
/// file at restore time.
///
/// **This does not delete anything from the destination.** Like [`mark_missing`], it only
/// touches the catalog.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the delete fails.
pub fn delete_for_flow(conn: &Connection, flow_id: i64) -> Result<usize> {
    conn.execute("DELETE FROM files WHERE flow_id = ?1", params![flow_id])
        .map_err(|e| NodhError::catalog("files_delete_for_flow", e))
}

/// Removes one tracked entry by id.
///
/// Narrower than [`delete_for_flow`]: `nodh reindex` uses this to drop a single row it
/// seeded from the destination's own snapshot once a fresh walk of the destination shows
/// the file is no longer there — the snapshot was accurate as of its own generation, and
/// this reconciles it against what the drive holds right now, without touching any other
/// row `nodh reindex` seeded for the same flow.
///
/// **This does not delete anything from the destination.**
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the delete fails.
pub fn delete_row(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM files WHERE id = ?1", params![id])
        .map_err(|e| NodhError::catalog("files_delete_row", e))?;
    Ok(())
}

/// Points one entry at the entry it shares an inode with.
///
/// Separate from [`upsert`] because the two callers that need it — replaying a journal
/// and importing a snapshot — both learn the relationship only after every row exists.
/// A hard link cluster can name a parent that appears later in the file, so the id to
/// point at does not exist yet at the moment the child is written.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the update fails.
pub fn set_hardlink_of(conn: &Connection, id: i64, hardlink_of: Option<i64>) -> Result<()> {
    conn.prepare_cached("UPDATE files SET hardlink_of = ?2 WHERE id = ?1")
        .and_then(|mut stmt| stmt.execute(params![id, hardlink_of]))
        .map_err(|e| NodhError::catalog("files_set_hardlink_of", e))?;
    Ok(())
}

/// The staging slots this flow's rows still refer to.
///
/// The keep-set for `Sink::prune_staging`. A staged file left by a dead process and a
/// staged file a checkpoint is waiting to resume are the same thing on disk; this query is
/// the only thing that tells them apart, and the run that skips it deletes the partial it
/// was about to continue.
///
/// Scoped to `copying` rows on purpose. A row in any other state has finished with its
/// staging slot, and a name lingering on one is debris to be collected rather than a claim
/// to be honoured.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn staged_names(conn: &Connection, flow_id: i64) -> Result<Vec<String>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT staged_name FROM files
              WHERE flow_id = ?1 AND state = ?2 AND staged_name IS NOT NULL",
        )
        .map_err(|e| NodhError::catalog("files_staged_names_prepare", e))?;

    let names = stmt
        .query_map(params![flow_id, FileState::Copying.as_i64()], |row| {
            row.get::<_, String>(0)
        })
        .and_then(Iterator::collect::<rusqlite::Result<Vec<String>>>)
        .map_err(|e| NodhError::catalog("files_staged_names", e))?;

    Ok(names)
}

/// Marks every entry this run did not touch as gone from the source.
///
/// **This does not delete anything from the destination.** Removing destination files
/// whose source is gone is `nodh prune`, which is opt-in and gated in M4. A backup tool
/// that deletes on its own because a laptop's disk was not mounted that morning is not
/// a backup tool.
///
/// Returns how many entries changed. There is no index on `last_run_id`, so this is one
/// scan of the flow's rows per run — cheaper at M1 scale than maintaining a fourth
/// index on `files`, and worth measuring rather than assuming once runs get large.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the update fails.
pub fn mark_missing(conn: &Connection, flow_id: i64, run_id: i64) -> Result<usize> {
    conn.execute(
        // The resume state goes with it. A path that is no longer at the source has no
        // partial worth keeping, and leaving the name behind would protect a staging slot
        // from being pruned for as long as the row lives.
        //
        // state_changed_at is stamped unconditionally here, unlike upsert's CASE: every
        // row this statement touches is filtered by `state != ?3`, so every one of them
        // is, by construction, a real transition into DeletedFromSource.
        "UPDATE files
            SET state = ?3, bytes_done = 0, staged_name = NULL, state_changed_at = ?4
          WHERE flow_id = ?1
            AND state != ?3
            AND (last_run_id IS NULL OR last_run_id != ?2)",
        params![
            flow_id,
            run_id,
            FileState::DeletedFromSource.as_i64(),
            time::now_rfc3339(),
        ],
    )
    .map_err(|e| NodhError::catalog("files_mark_missing", e))
}

/// Finds an entry by the inode it was copied from.
///
/// Backed by the partial index `ix_files__flow_id_src_dev_src_ino`, which only covers
/// `nlink > 1` — the only rows this is ever asked about.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_by_inode(
    conn: &Connection,
    flow_id: i64,
    dev: u64,
    ino: u64,
) -> Result<Option<FileRow>> {
    let sql = format!(
        "SELECT {FILE_COLUMNS} FROM files
          WHERE flow_id = ?1 AND src_dev = ?2 AND src_ino = ?3 AND nlink > 1
          ORDER BY id LIMIT 1"
    );
    conn.query_row(
        &sql,
        params![flow_id, i64_from_u64(dev), i64_from_u64(ino)],
        FileRow::from_row,
    )
    .optional()
    .map_err(|e| NodhError::catalog("files_find_by_inode", e))
}

/// Lists a flow's entries, optionally under one path prefix. Backs `nodh ls`.
///
/// The prefix is a *path* prefix, not a byte prefix: `docs` matches `docs` and
/// `docs/a.pdf` but not `docsomething.txt`. It is applied as a range over the `BLOB`
/// column so the `UNIQUE (flow_id, rel_path)` index does the work, rather than as a
/// `LIKE` that would scan the table and mangle any name that is not UTF-8.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list(
    conn: &Connection,
    flow_id: i64,
    prefix: Option<&Path>,
    limit: Option<i64>,
) -> Result<Vec<FileRow>> {
    let mut sql = format!("SELECT {FILE_COLUMNS} FROM files WHERE flow_id = ?1");
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(flow_id)];

    if let Some(prefix) = prefix.filter(|p| !p.as_os_str().is_empty()) {
        let exact = path_to_bytes(prefix).to_vec();
        let mut under = exact.clone();
        under.push(b'/');

        sql.push_str(" AND (rel_path = ?2 OR (rel_path >= ?3");
        args.push(Box::new(exact));

        // A prefix of nothing but 0xFF bytes has no successor, so there is no upper
        // bound to apply and the lower one alone is exact.
        if let Some(end) = byte_range_end(&under) {
            sql.push_str(" AND rel_path < ?4)");
            args.push(Box::new(under));
            args.push(Box::new(end));
        } else {
            sql.push(')');
            args.push(Box::new(under));
        }
        sql.push(')');
    }

    sql.push_str(" ORDER BY rel_path");
    if let Some(limit) = limit {
        write!(sql, " LIMIT {limit}").map_err(|e| NodhError::catalog("files_list_limit", e))?;
    }

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("files_list_prepare", e))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), FileRow::from_row)
        .map_err(|e| NodhError::catalog("files_list", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("files_list_map", e))?;
    Ok(rows)
}

/// How to order a [`find`] result set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortField {
    /// Path order — the same default as [`list`].
    Name,
    /// Ascending by `size`.
    Size,
    /// Ascending by `mtime_ns`.
    Mtime,
    /// By the `kind` discriminant (file/dir/symlink/fifo/socket/device).
    Kind,
    /// By the `state` discriminant.
    State,
}

/// What to search for. Backs `nodh find`.
///
/// Every field here runs in SQL. Free-text search does not — `rel_path` is a `BLOB`,
/// and a naive `LIKE` would both mis-match (see [`list`]'s doc comment) and mangle a
/// non-UTF8 name, so matching a query string against the path is the caller's job
/// against the `Vec<FileRow>` this returns.
#[derive(Debug)]
pub struct FindFilter {
    /// `None` searches every flow; `Some` scopes to one.
    pub flow_id: Option<i64>,
    /// Empty means no kind filter.
    pub kinds: Vec<EntryKind>,
    /// Only entries at least this many bytes.
    pub min_size: Option<u64>,
    /// Only entries at most this many bytes.
    pub max_size: Option<u64>,
    /// Which column to order by.
    pub sort: SortField,
    /// Reverses the order given by `sort`.
    pub descending: bool,
    /// Caps the number of rows returned.
    pub limit: Option<i64>,
}

/// Searches across the `files` table, optionally scoped to one flow. Backs `nodh find`.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find(conn: &Connection, filter: &FindFilter) -> Result<Vec<FileRow>> {
    let mut rows = Vec::new();
    find_each(conn, filter, &mut |row| {
        rows.push(row);
        ControlFlow::Continue(())
    })?;
    Ok(rows)
}

/// Visits [`find`]'s rows in order, one at a time, until `visit` breaks.
///
/// For a caller that filters rows in Rust (free text against the `BLOB` path, tags,
/// notes) and wants the first N matches. Such a caller must not put N in
/// `filter.limit`: SQL would cut the rows before the Rust filter sees them, and a match
/// past the cut would never be found. It sets no limit and breaks after N matches.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_each(
    conn: &Connection,
    filter: &FindFilter,
    visit: &mut dyn FnMut(FileRow) -> ControlFlow<()>,
) -> Result<()> {
    let mut sql = format!("SELECT {FILE_COLUMNS} FROM files WHERE 1 = 1");
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

    if let Some(flow_id) = filter.flow_id {
        sql.push_str(" AND flow_id = ?");
        args.push(Box::new(flow_id));
    }

    if !filter.kinds.is_empty() {
        let placeholders = vec!["?"; filter.kinds.len()].join(", ");
        write!(sql, " AND kind IN ({placeholders})")
            .map_err(|e| NodhError::catalog("files_find_kinds", e))?;
        for kind in &filter.kinds {
            args.push(Box::new(kind.as_i64()));
        }
    }

    if let Some(min_size) = filter.min_size {
        sql.push_str(" AND size >= ?");
        args.push(Box::new(i64_from_u64(min_size)));
    }

    if let Some(max_size) = filter.max_size {
        sql.push_str(" AND size <= ?");
        args.push(Box::new(i64_from_u64(max_size)));
    }

    sql.push_str(match filter.sort {
        SortField::Name => " ORDER BY rel_path",
        SortField::Size => " ORDER BY size",
        SortField::Mtime => " ORDER BY mtime_ns",
        SortField::Kind => " ORDER BY kind",
        SortField::State => " ORDER BY state",
    });
    if filter.descending {
        sql.push_str(" DESC");
    }

    if let Some(limit) = filter.limit {
        write!(sql, " LIMIT {limit}").map_err(|e| NodhError::catalog("files_find_limit", e))?;
    }

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("files_find_prepare", e))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args.iter()))
        .map_err(|e| NodhError::catalog("files_find", e))?;
    while let Some(row) = rows
        .next()
        .map_err(|e| NodhError::catalog("files_find_next", e))?
    {
        let row = FileRow::from_row(row).map_err(|e| NodhError::catalog("files_find_map", e))?;
        if visit(row).is_break() {
            break;
        }
    }
    Ok(())
}

/// Visits every one of a flow's entries in path order, one at a time.
///
/// Streaming rather than returning a `Vec` because `nodh diff` has to consider every
/// tracked path to work out which have disappeared, and a million-file flow's rows do
/// not want to be resident at once.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn for_each(conn: &Connection, flow_id: i64, visit: &mut dyn FnMut(FileRow)) -> Result<()> {
    let sql = format!("SELECT {FILE_COLUMNS} FROM files WHERE flow_id = ?1 ORDER BY rel_path");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("files_for_each_prepare", e))?;
    let mut rows = stmt
        .query(params![flow_id])
        .map_err(|e| NodhError::catalog("files_for_each", e))?;

    while let Some(row) = rows
        .next()
        .map_err(|e| NodhError::catalog("files_for_each_next", e))?
    {
        visit(FileRow::from_row(row).map_err(|e| NodhError::catalog("files_for_each_map", e))?);
    }
    Ok(())
}

/// How many of a flow's entries are in each state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StateCounts {
    /// Known to need copying, not started.
    pub pending: i64,
    /// A copy was in flight when the run ended.
    pub copying: i64,
    /// Written and renamed into place.
    pub copied: i64,
    /// Re-read from the destination and confirmed by hash.
    pub verified: i64,
    /// The last attempt failed.
    pub failed: i64,
    /// No longer present at the source.
    pub deleted_from_source: i64,
}

impl StateCounts {
    /// Every tracked entry, in any state.
    #[must_use]
    pub fn total(self) -> i64 {
        self.pending
            + self.copying
            + self.copied
            + self.verified
            + self.failed
            + self.deleted_from_source
    }

    /// Entries that still need work — what `nodh status` reports as outstanding.
    ///
    /// A source file that is gone is not outstanding work; there is nothing left to do
    /// about it until someone runs `nodh prune`.
    #[must_use]
    pub fn outstanding(self) -> i64 {
        self.pending + self.copying + self.failed
    }
}

/// Counts a flow's entries by state, in one pass. Backs `nodh status`.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails, or if a row holds a state
/// discriminant this build does not understand.
pub fn counts_by_state(conn: &Connection, flow_id: i64) -> Result<StateCounts> {
    let mut stmt = conn
        .prepare_cached("SELECT state, count(*) FROM files WHERE flow_id = ?1 GROUP BY state")
        .map_err(|e| NodhError::catalog("files_counts_prepare", e))?;

    let rows = stmt
        .query_map(params![flow_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|e| NodhError::catalog("files_counts", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("files_counts_map", e))?;

    let mut counts = StateCounts::default();
    for (raw, n) in rows {
        let state = FileState::from_i64(raw).ok_or_else(|| NodhError::Validation {
            message: format!(
                "the index holds a files.state of {raw}, which this build does not \
                     understand: it was written by a newer nodh"
            ),
        })?;
        match state {
            FileState::Pending => counts.pending = n,
            FileState::Copying => counts.copying = n,
            FileState::Copied => counts.copied = n,
            FileState::Verified => counts.verified = n,
            FileState::Failed => counts.failed = n,
            FileState::DeletedFromSource => counts.deleted_from_source = n,
        }
    }
    Ok(counts)
}

/// Total size of a flow's entries that still exist at the source.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn total_bytes(conn: &Connection, flow_id: i64) -> Result<i64> {
    conn.query_row(
        "SELECT coalesce(sum(size), 0) FROM files
          WHERE flow_id = ?1 AND state != ?2 AND kind = ?3",
        params![
            flow_id,
            FileState::DeletedFromSource.as_i64(),
            EntryKind::File.as_i64()
        ],
        |row| row.get(0),
    )
    .map_err(|e| NodhError::catalog("files_total_bytes", e))
}

/// Counts entries not yet in [`FileState::Verified`].
///
/// Backed by the partial index `ix_files__flow_id_state`, so this stays fast even when
/// almost everything is done — which is the normal case for `nodh status`.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn count_outstanding(conn: &Connection, flow_id: i64) -> Result<i64> {
    conn.query_row(
        "SELECT count(*) FROM files WHERE flow_id = ?1 AND state != ?2",
        params![flow_id, FileState::Verified.as_i64()],
        |row| row.get(0),
    )
    .map_err(|e| NodhError::catalog("files_count_outstanding", e))
}

/// The smallest byte string greater than every string starting with `prefix`.
///
/// The upper half of the range scan in [`list`]. `None` when the prefix is all `0xFF`
/// bytes and therefore has no successor — a name that cannot occur on any filesystem
/// `nodh` reads, handled anyway because the alternative is a wrong answer rather than a
/// missing one.
fn byte_range_end(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < 0xFF {
            end.push(last + 1);
            return Some(end);
        }
    }
    None
}

/// Clamps a nanosecond timestamp into `SQLite`'s signed 64-bit integer column.
///
/// `i128` nanoseconds cover years far outside anything a filesystem reports; the
/// saturating conversion means a corrupt or absurd source timestamp is stored at the
/// boundary rather than failing the whole run over one file.
fn ns_to_i64(ns: i128) -> i64 {
    i64::try_from(ns).unwrap_or(if ns.is_negative() { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{flows, runs};
    #[cfg(all(test, unix))]
    use std::ffi::OsStr;
    #[cfg(all(test, unix))]
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;

    fn meta() -> Meta {
        Meta {
            size: 4096,
            mtime_ns: 1_700_000_000_000_000_000,
            ctime_ns: 1_700_000_000_000_000_001,
            btime_ns: Some(1_600_000_000_000_000_000),
            atime_ns: 1_700_000_000_000_000_002,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 16_777_233,
            ino: 12_345_678,
            nlink: 1,
            xattrs: vec![
                ("com.apple.FinderInfo".to_owned(), vec![0, 255, 0, 128]),
                ("com.apple.quarantine".to_owned(), b"0081;abc".to_vec()),
            ],
            acl: Some("!#acl 1\ngroup:everyone:deny:write".to_owned()),
            win_attrs: None,
        }
    }

    fn seeded() -> (Connection, i64) {
        let (conn, src, dst) = flows::tests::seeded();
        let flow_id = flows::insert(&conn, &flows::tests::flow("nightly", src, dst)).unwrap();
        (conn, flow_id)
    }

    /// The minimal write: a copied regular file with default everything.
    fn write<'a>(flow_id: i64, rel_path: &'a Path, meta: &'a Meta) -> FileWrite<'a> {
        FileWrite {
            flow_id,
            rel_path,
            kind: EntryKind::File,
            meta,
            state: FileState::Copied,
            run_id: None,
            link_target: None,
            hardlink_of: None,
            meta_offloaded: false,
            content_hash: None,
            error: None,
            bytes_done: 0,
            staged_name: None,
        }
    }

    fn put(conn: &Connection, flow_id: i64, rel: &str, state: FileState) -> i64 {
        let meta = meta();
        upsert(
            conn,
            &FileWrite {
                state,
                ..write(flow_id, Path::new(rel), &meta)
            },
        )
        .unwrap()
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_non_utf8_rel_path_round_trips_through_the_index() {
        // The regression test for the BLOB decision. A TEXT column loses this name
        // and the file becomes permanently invisible to every later run.
        let (conn, flow_id) = seeded();
        let weird = PathBuf::from(OsStr::from_bytes(b"photos/\xff\xfe.jpg"));
        let meta = meta();
        upsert(&conn, &write(flow_id, &weird, &meta)).unwrap();

        let found = get_by_rel_path(&conn, flow_id, &weird).unwrap().unwrap();
        assert_eq!(found.rel_path, weird);
        assert_eq!(
            path_to_bytes(&found.rel_path).as_ref(),
            b"photos/\xff\xfe.jpg"
        );
        assert_eq!(found.state, FileState::Copied);
    }

    #[test]
    fn every_meta_field_survives_the_round_trip() {
        let (conn, flow_id) = seeded();
        let path = Path::new("a/b.txt");
        let meta = meta();
        upsert(&conn, &write(flow_id, path, &meta)).unwrap();

        let found = get_by_rel_path(&conn, flow_id, path).unwrap().unwrap();
        assert_eq!(found.meta, meta, "xattrs and the ACL live on Meta");
        assert_eq!(found.kind, EntryKind::File);
        assert!(!found.meta_offloaded);
    }

    #[test]
    fn a_file_id_lookup_returns_the_selected_row() {
        let (conn, flow_id) = seeded();
        let first_id = put(&conn, flow_id, "a.txt", FileState::Copied);
        let second_id = put(&conn, flow_id, "b.txt", FileState::Verified);

        let found = get_by_id(&conn, second_id).unwrap().unwrap();

        assert_eq!(found.id, second_id);
        assert_eq!(found.rel_path, Path::new("b.txt"));
        assert_eq!(found.state, FileState::Verified);
        assert_ne!(found.id, first_id);
    }

    #[test]
    fn the_copy_result_columns_are_written_not_just_the_metadata() {
        // M0's upsert wrote 17 of 27 columns and quietly dropped the rest, which meant
        // a run could report success with no hash, no run id and no offload flag - and
        // nothing downstream could tell a copied file from a guessed one.
        let (conn, flow_id) = seeded();
        let meta = meta();
        let hash = [0xAB_u8; 32];

        upsert(
            &conn,
            &FileWrite {
                run_id: Some(7),
                meta_offloaded: true,
                content_hash: Some(&hash),
                ..write(flow_id, Path::new("a.txt"), &meta)
            },
        )
        .unwrap();

        let found = get_by_rel_path(&conn, flow_id, Path::new("a.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(found.last_run_id, Some(7));
        assert!(found.meta_offloaded);
        assert_eq!(found.content_hash.as_deref(), Some(&hash[..]));
    }

    #[test]
    fn a_metadata_only_write_keeps_the_hash_from_the_last_real_copy() {
        // The META-ONLY branch does not re-read the bytes, so it has no hash to offer.
        // Clearing the stored one would throw away what `nodh verify` needs.
        let (conn, flow_id) = seeded();
        let meta = meta();
        let hash = [0x11_u8; 32];
        let path = Path::new("a.txt");

        upsert(
            &conn,
            &FileWrite {
                content_hash: Some(&hash),
                ..write(flow_id, path, &meta)
            },
        )
        .unwrap();

        let mut changed = meta.clone();
        changed.mode = 0o100_600;
        upsert(&conn, &write(flow_id, path, &changed)).unwrap();

        let found = get_by_rel_path(&conn, flow_id, path).unwrap().unwrap();
        assert_eq!(found.meta.mode, 0o100_600, "the new mode was not stored");
        assert_eq!(found.content_hash.as_deref(), Some(&hash[..]));
    }

    #[test]
    fn a_failure_is_recorded_with_its_reason() {
        let (conn, flow_id) = seeded();
        let meta = meta();
        upsert(
            &conn,
            &FileWrite {
                state: FileState::Failed,
                error: Some("Permission denied (os error 13)"),
                ..write(flow_id, Path::new("locked.txt"), &meta)
            },
        )
        .unwrap();

        let found = get_by_rel_path(&conn, flow_id, Path::new("locked.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(found.state, FileState::Failed);
        assert_eq!(
            found.error.as_deref(),
            Some("Permission denied (os error 13)")
        );
    }

    #[test]
    fn upsert_updates_in_place_rather_than_colliding() {
        let (conn, flow_id) = seeded();
        let path = Path::new("a/b.txt");
        let meta = meta();
        let first = upsert(&conn, &write(flow_id, path, &meta)).unwrap();

        let mut changed = meta.clone();
        changed.ctime_ns += 1;
        let second = upsert(&conn, &write(flow_id, path, &changed)).unwrap();

        assert_eq!(
            first, second,
            "upsert must reuse the row, not insert a second one"
        );
        let found = get_by_rel_path(&conn, flow_id, path).unwrap().unwrap();
        assert_eq!(found.meta.ctime_ns, changed.ctime_ns);
    }

    #[test]
    fn state_changed_at_is_stamped_on_insert_and_only_moves_when_state_does() {
        let (conn, flow_id) = seeded();
        let path = Path::new("a.txt");
        let meta = meta();

        upsert(&conn, &write(flow_id, path, &meta)).unwrap();
        let inserted = get_by_rel_path(&conn, flow_id, path).unwrap().unwrap();
        assert!(
            inserted.state_changed_at.is_some(),
            "a fresh row must get a real timestamp, not NULL"
        );

        // Same state, metadata-only touch-up: the timestamp must not move.
        let mut touched = meta.clone();
        touched.mode = 0o100_600;
        upsert(&conn, &write(flow_id, path, &touched)).unwrap();
        let same_state = get_by_rel_path(&conn, flow_id, path).unwrap().unwrap();
        assert_eq!(same_state.state_changed_at, inserted.state_changed_at);

        // A real state transition must move it.
        upsert(
            &conn,
            &FileWrite {
                state: FileState::Verified,
                ..write(flow_id, path, &meta)
            },
        )
        .unwrap();
        let transitioned = get_by_rel_path(&conn, flow_id, path).unwrap().unwrap();
        assert!(transitioned.state_changed_at.is_some());
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_symlink_keeps_its_raw_target() {
        let (conn, flow_id) = seeded();
        let link = Path::new("link");
        let target = PathBuf::from(OsStr::from_bytes(b"../\xff\xfe"));
        let meta = meta();
        upsert(
            &conn,
            &FileWrite {
                kind: EntryKind::Symlink,
                link_target: Some(&target),
                ..write(flow_id, link, &meta)
            },
        )
        .unwrap();

        let found = get_by_rel_path(&conn, flow_id, link).unwrap().unwrap();
        assert_eq!(found.link_target.as_deref(), Some(target.as_path()));
    }

    #[test]
    fn touch_stamps_the_run_without_disturbing_anything_else() {
        // The SKIP branch, which is almost every entry on almost every run.
        let (conn, flow_id) = seeded();
        let id = put(&conn, flow_id, "a.txt", FileState::Copied);

        touch(&conn, id, 42).unwrap();

        let found = get_by_rel_path(&conn, flow_id, Path::new("a.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(found.last_run_id, Some(42));
        assert_eq!(found.state, FileState::Copied);
        assert_eq!(found.meta, meta());
    }

    #[test]
    fn delete_row_removes_only_the_named_row() {
        let (conn, flow_id) = seeded();
        put(&conn, flow_id, "keep.txt", FileState::Copied);
        let drop_id = put(&conn, flow_id, "drop.txt", FileState::Copied);

        delete_row(&conn, drop_id).unwrap();

        assert!(
            get_by_rel_path(&conn, flow_id, Path::new("drop.txt"))
                .unwrap()
                .is_none()
        );
        assert!(
            get_by_rel_path(&conn, flow_id, Path::new("keep.txt"))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn the_sweep_marks_what_this_run_did_not_touch() {
        let (conn, flow_id) = seeded();
        let still_there = put(&conn, flow_id, "keep.txt", FileState::Copied);
        put(&conn, flow_id, "gone.txt", FileState::Copied);

        touch(&conn, still_there, 9).unwrap();
        assert_eq!(mark_missing(&conn, flow_id, 9).unwrap(), 1);

        let keep = get_by_rel_path(&conn, flow_id, Path::new("keep.txt"))
            .unwrap()
            .unwrap();
        let gone = get_by_rel_path(&conn, flow_id, Path::new("gone.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(keep.state, FileState::Copied);
        assert_eq!(gone.state, FileState::DeletedFromSource);
        assert!(
            gone.state_changed_at.is_some(),
            "the sweep must stamp the transition it just made"
        );

        // Idempotent: a second sweep at the same run finds nothing new.
        assert_eq!(mark_missing(&conn, flow_id, 9).unwrap(), 0);
    }

    /// A checkpoint: a partial copy of `rel`, `bytes` of it durable in `slot`.
    fn checkpoint(conn: &Connection, flow_id: i64, rel: &str, slot: &str, bytes: u64) -> i64 {
        let meta = meta();
        upsert(
            conn,
            &FileWrite {
                state: FileState::Copying,
                bytes_done: bytes,
                staged_name: Some(slot),
                ..write(flow_id, Path::new(rel), &meta)
            },
        )
        .unwrap()
    }

    #[test]
    fn a_checkpoint_is_readable_as_the_offset_to_resume_from() {
        let (conn, flow_id) = seeded();
        checkpoint(&conn, flow_id, "big.bin", "tmp/uuid-1-0", 67_108_864);

        let row = get_by_rel_path(&conn, flow_id, Path::new("big.bin"))
            .unwrap()
            .unwrap();
        assert_eq!(row.state, FileState::Copying);
        assert_eq!(row.bytes_done, 67_108_864);
        assert_eq!(row.staged_name.as_deref(), Some("tmp/uuid-1-0"));

        // And the metadata travels with it. The offset alone says nothing about whether
        // appending to that prefix is still sound; the meta it was read from is what the
        // next run compares the source against.
        assert_eq!(row.meta, meta());
    }

    #[test]
    fn finishing_a_copy_forgets_the_partial_it_resumed_from() {
        // The staging slot has been renamed into place by now. A completed row still
        // naming it would protect a file that no longer exists from being pruned, and
        // would offer the next run an offset into nothing.
        let (conn, flow_id) = seeded();
        checkpoint(&conn, flow_id, "big.bin", "tmp/uuid-1-0", 67_108_864);
        put(&conn, flow_id, "big.bin", FileState::Copied);

        let row = get_by_rel_path(&conn, flow_id, Path::new("big.bin"))
            .unwrap()
            .unwrap();
        assert_eq!(row.bytes_done, 0);
        assert_eq!(row.staged_name, None);
    }

    #[test]
    fn only_a_copy_still_in_flight_protects_its_staging_slot() {
        // The keep-set for pruning. Too wide and abandoned debris accumulates forever;
        // too narrow and a run deletes the partial it was about to resume.
        let (conn, flow_id) = seeded();
        checkpoint(&conn, flow_id, "big.bin", "tmp/uuid-1-0", 4096);
        checkpoint(&conn, flow_id, "other.bin", "tmp/uuid-1-1", 8192);
        put(&conn, flow_id, "done.txt", FileState::Copied);

        let mut names = staged_names(&conn, flow_id).unwrap();
        names.sort();
        assert_eq!(names, vec!["tmp/uuid-1-0", "tmp/uuid-1-1"]);

        // Finishing one releases its slot to the next prune.
        put(&conn, flow_id, "big.bin", FileState::Copied);
        assert_eq!(staged_names(&conn, flow_id).unwrap(), vec!["tmp/uuid-1-1"]);
    }

    #[test]
    fn a_swept_row_stops_protecting_its_staging_slot() {
        // The source file went away while a partial copy of it sat in staging. Nothing
        // will ever resume it, and the row must stop holding the space hostage.
        let (conn, flow_id) = seeded();
        checkpoint(&conn, flow_id, "big.bin", "tmp/uuid-1-0", 4096);

        assert_eq!(mark_missing(&conn, flow_id, 9).unwrap(), 1);
        assert!(staged_names(&conn, flow_id).unwrap().is_empty());

        let row = get_by_rel_path(&conn, flow_id, Path::new("big.bin"))
            .unwrap()
            .unwrap();
        assert_eq!(row.state, FileState::DeletedFromSource);
        assert_eq!(row.bytes_done, 0);
        assert_eq!(row.staged_name, None);
    }

    #[test]
    fn the_sweep_does_not_reach_into_another_flow() {
        // One database holds every flow. A sweep that ignored flow_id would mark the
        // whole of an unrelated flow as deleted on every run.
        let (conn, src, dst) = flows::tests::seeded();
        let nightly = flows::insert(&conn, &flows::tests::flow("nightly", src, dst)).unwrap();
        let weekly = flows::insert(&conn, &flows::tests::flow("weekly", src, dst)).unwrap();

        put(&conn, nightly, "a.txt", FileState::Copied);
        put(&conn, weekly, "b.txt", FileState::Copied);

        assert_eq!(mark_missing(&conn, nightly, 1).unwrap(), 1);
        let untouched = get_by_rel_path(&conn, weekly, Path::new("b.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(untouched.state, FileState::Copied);
    }

    #[test]
    fn an_inode_lookup_finds_the_first_path_of_a_hardlink_cluster() {
        let (conn, flow_id) = seeded();
        let mut shared = meta();
        shared.nlink = 3;

        let first = upsert(&conn, &write(flow_id, Path::new("a.txt"), &shared)).unwrap();
        upsert(&conn, &write(flow_id, Path::new("b.txt"), &shared)).unwrap();

        let found = find_by_inode(&conn, flow_id, shared.dev, shared.ino)
            .unwrap()
            .unwrap();
        assert_eq!(found.id, first, "the earliest row is the link target");
    }

    #[test]
    fn an_inode_lookup_ignores_files_with_one_link() {
        // The index behind this is partial - `WHERE nlink > 1` - so a single-link file
        // is not findable this way, and must not be: linking to it would be wrong.
        let (conn, flow_id) = seeded();
        let meta = meta();
        upsert(&conn, &write(flow_id, Path::new("a.txt"), &meta)).unwrap();
        assert!(
            find_by_inode(&conn, flow_id, meta.dev, meta.ino)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn listing_by_prefix_is_a_path_prefix_not_a_byte_prefix() {
        // `docs` must match `docs` and `docs/a.pdf` but not `docsomething.txt`, which a
        // naive `rel_path LIKE 'docs%'` would also return.
        let (conn, flow_id) = seeded();
        for rel in [
            "docs",
            "docs/a.pdf",
            "docs/sub/b.pdf",
            "docsomething.txt",
            "other.txt",
        ] {
            put(&conn, flow_id, rel, FileState::Copied);
        }

        // Compared as paths, so the separator Windows prints does not matter.
        let found: Vec<PathBuf> = list(&conn, flow_id, Some(Path::new("docs")), None)
            .unwrap()
            .into_iter()
            .map(|r| r.rel_path)
            .collect();
        let want: Vec<PathBuf> = ["docs", "docs/a.pdf", "docs/sub/b.pdf"]
            .iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(found, want);
    }

    #[test]
    fn listing_without_a_prefix_returns_everything_in_path_order() {
        let (conn, flow_id) = seeded();
        for rel in ["c.txt", "a.txt", "b.txt"] {
            put(&conn, flow_id, rel, FileState::Copied);
        }

        let found: Vec<String> = list(&conn, flow_id, None, None)
            .unwrap()
            .into_iter()
            .map(|r| r.rel_path.display().to_string())
            .collect();
        assert_eq!(found, ["a.txt", "b.txt", "c.txt"]);
        assert_eq!(list(&conn, flow_id, None, Some(2)).unwrap().len(), 2);
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_prefix_of_high_bytes_still_lists_correctly() {
        // The `byte_range_end` edge: a prefix that is all 0xFF has no successor, so
        // there is no upper bound to apply.
        let (conn, flow_id) = seeded();
        let dir = PathBuf::from(OsStr::from_bytes(b"\xff\xff"));
        let child = PathBuf::from(OsStr::from_bytes(b"\xff\xff/a.txt"));
        let meta = meta();
        upsert(&conn, &write(flow_id, &dir, &meta)).unwrap();
        upsert(&conn, &write(flow_id, &child, &meta)).unwrap();
        upsert(&conn, &write(flow_id, Path::new("other.txt"), &meta)).unwrap();

        let found = list(&conn, flow_id, Some(&dir), None).unwrap();
        assert_eq!(
            found.len(),
            2,
            "{:?}",
            found.iter().map(|r| &r.rel_path).collect::<Vec<_>>()
        );
    }

    fn no_filter(flow_id: Option<i64>) -> FindFilter {
        FindFilter {
            flow_id,
            kinds: Vec::new(),
            min_size: None,
            max_size: None,
            sort: SortField::Name,
            descending: false,
            limit: None,
        }
    }

    #[test]
    fn find_filters_by_kind() {
        let (conn, flow_id) = seeded();
        put(&conn, flow_id, "a.txt", FileState::Copied);
        upsert(
            &conn,
            &FileWrite {
                kind: EntryKind::Dir,
                ..write(flow_id, Path::new("adir"), &meta())
            },
        )
        .unwrap();

        let found = find(
            &conn,
            &FindFilter {
                kinds: vec![EntryKind::Dir],
                ..no_filter(Some(flow_id))
            },
        )
        .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, EntryKind::Dir);
    }

    #[test]
    fn find_filters_by_size_range() {
        let (conn, flow_id) = seeded();
        for (rel, size) in [
            ("small.txt", 100u64),
            ("mid.txt", 5_000),
            ("big.txt", 50_000),
        ] {
            let mut m = meta();
            m.size = size;
            upsert(&conn, &write(flow_id, Path::new(rel), &m)).unwrap();
        }

        let found = find(
            &conn,
            &FindFilter {
                min_size: Some(1_000),
                max_size: Some(10_000),
                ..no_filter(Some(flow_id))
            },
        )
        .unwrap();
        assert_eq!(
            found.into_iter().map(|r| r.rel_path).collect::<Vec<_>>(),
            [PathBuf::from("mid.txt")]
        );
    }

    #[test]
    fn find_sorts_by_size_descending() {
        let (conn, flow_id) = seeded();
        for (rel, size) in [("a.txt", 300u64), ("b.txt", 100), ("c.txt", 200)] {
            let mut m = meta();
            m.size = size;
            upsert(&conn, &write(flow_id, Path::new(rel), &m)).unwrap();
        }

        let found = find(
            &conn,
            &FindFilter {
                sort: SortField::Size,
                descending: true,
                ..no_filter(Some(flow_id))
            },
        )
        .unwrap();
        assert_eq!(
            found.into_iter().map(|r| r.meta.size).collect::<Vec<_>>(),
            [300, 200, 100]
        );
    }

    #[test]
    fn find_each_stops_when_the_visitor_breaks() {
        let (conn, flow_id) = seeded();
        for rel in ["a.txt", "b.txt", "c.txt"] {
            put(&conn, flow_id, rel, FileState::Copied);
        }

        let mut seen = Vec::new();
        find_each(&conn, &no_filter(Some(flow_id)), &mut |row| {
            seen.push(row.rel_path);
            if seen.len() == 2 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();
        assert_eq!(seen, [PathBuf::from("a.txt"), PathBuf::from("b.txt")]);
    }

    #[test]
    fn find_with_no_flow_id_searches_every_flow() {
        let (conn, src, dst) = flows::tests::seeded();
        let nightly = flows::insert(&conn, &flows::tests::flow("nightly", src, dst)).unwrap();
        let weekly = flows::insert(&conn, &flows::tests::flow("weekly", src, dst)).unwrap();
        put(&conn, nightly, "a.txt", FileState::Copied);
        put(&conn, weekly, "b.txt", FileState::Copied);

        let found = find(&conn, &no_filter(None)).unwrap();
        assert_eq!(
            found.into_iter().map(|r| r.rel_path).collect::<Vec<_>>(),
            [PathBuf::from("a.txt"), PathBuf::from("b.txt")]
        );
    }

    #[test]
    fn find_respects_a_limit() {
        let (conn, flow_id) = seeded();
        for rel in ["a.txt", "b.txt", "c.txt"] {
            put(&conn, flow_id, rel, FileState::Copied);
        }

        let found = find(
            &conn,
            &FindFilter {
                limit: Some(2),
                ..no_filter(Some(flow_id))
            },
        )
        .unwrap();
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn byte_range_end_has_no_successor_for_all_high_bytes() {
        assert_eq!(byte_range_end(b"abc"), Some(b"abd".to_vec()));
        assert_eq!(byte_range_end(b"ab\xff"), Some(b"ac".to_vec()));
        assert_eq!(byte_range_end(b"\xff\xff"), None);
        assert_eq!(byte_range_end(b""), None);
    }

    #[test]
    fn for_each_visits_every_entry_of_one_flow() {
        let (conn, src, dst) = flows::tests::seeded();
        let nightly = flows::insert(&conn, &flows::tests::flow("nightly", src, dst)).unwrap();
        let weekly = flows::insert(&conn, &flows::tests::flow("weekly", src, dst)).unwrap();
        put(&conn, nightly, "a.txt", FileState::Copied);
        put(&conn, nightly, "b.txt", FileState::Copied);
        put(&conn, weekly, "c.txt", FileState::Copied);

        let mut seen = Vec::new();
        for_each(&conn, nightly, &mut |row| {
            seen.push(row.rel_path.display().to_string());
        })
        .unwrap();
        assert_eq!(seen, ["a.txt", "b.txt"]);
    }

    #[test]
    fn state_counts_are_broken_out_and_totalled() {
        let (conn, flow_id) = seeded();
        put(&conn, flow_id, "a", FileState::Copied);
        put(&conn, flow_id, "b", FileState::Copied);
        put(&conn, flow_id, "c", FileState::Failed);
        put(&conn, flow_id, "d", FileState::Pending);
        put(&conn, flow_id, "e", FileState::DeletedFromSource);

        let counts = counts_by_state(&conn, flow_id).unwrap();
        assert_eq!(counts.copied, 2);
        assert_eq!(counts.failed, 1);
        assert_eq!(counts.pending, 1);
        assert_eq!(counts.deleted_from_source, 1);
        assert_eq!(counts.total(), 5);
        // A source file that is gone is not outstanding work - there is nothing left
        // to do about it until someone runs `nodh prune`.
        assert_eq!(counts.outstanding(), 2);
    }

    #[test]
    fn outstanding_counts_only_unverified_entries() {
        let (conn, flow_id) = seeded();
        put(&conn, flow_id, "a", FileState::Pending);
        put(&conn, flow_id, "b", FileState::Verified);
        put(&conn, flow_id, "c", FileState::Failed);
        assert_eq!(count_outstanding(&conn, flow_id).unwrap(), 2);
    }

    #[test]
    fn total_bytes_counts_files_that_still_exist_at_the_source() {
        let (conn, flow_id) = seeded();
        let meta = meta();
        upsert(&conn, &write(flow_id, Path::new("a.txt"), &meta)).unwrap();
        upsert(&conn, &write(flow_id, Path::new("b.txt"), &meta)).unwrap();

        // A directory's `size` is whatever the filesystem reports for the directory
        // itself, which is not data anyone backed up.
        upsert(
            &conn,
            &FileWrite {
                kind: EntryKind::Dir,
                ..write(flow_id, Path::new("sub"), &meta)
            },
        )
        .unwrap();
        upsert(
            &conn,
            &FileWrite {
                state: FileState::DeletedFromSource,
                ..write(flow_id, Path::new("gone.txt"), &meta)
            },
        )
        .unwrap();

        assert_eq!(total_bytes(&conn, flow_id).unwrap(), 4096 * 2);
    }

    #[test]
    fn get_returns_none_for_an_untracked_path() {
        let (conn, flow_id) = seeded();
        assert!(
            get_by_rel_path(&conn, flow_id, Path::new("nope"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_run_id_is_a_real_foreign_key_target() {
        // last_run_id has no FK constraint in the schema, so this checks the value the
        // engine actually writes is a run that exists rather than an invented number.
        let (conn, flow_id) = seeded();
        let run_id = runs::start(&conn, flow_id, "laptop", "2026-08-07T10:00:00Z").unwrap();
        let meta = meta();
        upsert(
            &conn,
            &FileWrite {
                run_id: Some(run_id),
                ..write(flow_id, Path::new("a.txt"), &meta)
            },
        )
        .unwrap();

        let found = get_by_rel_path(&conn, flow_id, Path::new("a.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(found.last_run_id, Some(run_id));
    }

    #[test]
    fn deleting_a_flow_cascades_to_its_files() {
        // Proves foreign_keys=ON actually took effect; without it this leaves orphans.
        // It is also what makes `nodh flow rm` a single statement rather than a manual
        // sweep through a table that may hold millions of rows.
        let (conn, flow_id) = seeded();
        put(&conn, flow_id, "a", FileState::Pending);
        conn.execute("DELETE FROM flows WHERE id = ?1", params![flow_id])
            .unwrap();
        let remaining: i64 = conn
            .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn windows_attributes_round_trip_through_the_index() {
        let (conn, flow_id) = seeded();
        let windows = Meta {
            win_attrs: Some(0x22),
            ..meta()
        };
        let id = upsert(&conn, &write(flow_id, Path::new("hidden.txt"), &windows)).unwrap();
        let row = get_by_id(&conn, id).unwrap().unwrap();
        assert_eq!(row.meta.win_attrs, Some(0x22));

        let plain = meta();
        let id = upsert(&conn, &write(flow_id, Path::new("plain.txt"), &plain)).unwrap();
        let row = get_by_id(&conn, id).unwrap().unwrap();
        assert_eq!(row.meta.win_attrs, None);
    }
}
