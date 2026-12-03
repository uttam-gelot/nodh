//! The append-only log that keeps a drive current *between* snapshots.
//!
//! [`crate::snapshot`] leaves a copy of the catalog on the destination at the end of a
//! run. That is the whole picture, and it is written once. A run that copies 400 GB and
//! is killed at 380 leaves the drive describing the state before any of it: the local
//! index has every committed batch, and the drive has none of them.
//!
//! The gap between those two is what this file holds. One line per row the run changed,
//! appended after the batch that changed it commits, on a destination that is spinning
//! rust — where a sequential append is the one access pattern the hardware is good at,
//! and re-exporting a few hundred megabytes every thousand files is not.
//!
//! # Who reads it
//!
//! Not this machine. A record is only appended after the local transaction commits, so
//! the local index is always a superset of its own journal and replaying it here would
//! be a guaranteed no-op that costs a full file read. The reader is whoever *adopts* the
//! drive — the reconcile protocol, when the drive's generation is ahead of the catalog's,
//! and `nodh restore` later. So every field is written to be meaningful away from the
//! machine that wrote it: no row ids, no flow ids, no paths that only resolve here.
//!
//! # Wire format
//!
//! One JSON object per line, and the conventions are [`nodh_core::sidecar::SidecarEntry`]'s
//! for the reasons stated there: raw bytes are base64, because a filename is a byte
//! sequence and a JSON string cannot hold one that is not valid UTF-8; and anything wider
//! than 53 bits is a string, because JSON numbers are `f64` and a nanosecond timestamp
//! past 2001 does not survive that round trip.
//!
//! The format is versioned from its first commit — see [`FORMAT_VERSION`] — because a
//! journal is read by whichever build picks the drive up, not by the one that wrote it.

use crate::models::{path_from_bytes, path_to_bytes};
use crate::store::files::{self, FileWrite};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use nodh_core::meta::{EntryKind, FileState, Meta};
use nodh_core::{NodhError, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// Format version stamped into every record.
///
/// On a record rather than in a header, because a journal is appended to across process
/// lifetimes and there is no moment at which a header could be rewritten.
pub const FORMAT_VERSION: u32 = 1;

/// One row's worth of the drive's picture, as it goes onto the drive.
///
/// Everything [`files::upsert`] takes, so a replayed row is one the next diff calls
/// `Skip` rather than one it re-copies. A journal that produced rows the diff distrusts
/// would be a file written for nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Format of this line. See [`FORMAT_VERSION`].
    pub v: u32,
    /// Path relative to the flow's source root, base64 of the raw bytes.
    pub path: String,
    /// [`EntryKind`] discriminant.
    pub kind: i64,
    /// [`FileState`] discriminant.
    pub state: i64,
    /// Size in bytes.
    pub size: String,
    /// Last modification, nanoseconds since the epoch.
    pub mtime_ns: String,
    /// Inode change time — the primary change-detection key.
    pub ctime_ns: String,
    /// Creation time, where the source filesystem recorded one.
    pub btime_ns: Option<String>,
    /// Last access time.
    pub atime_ns: String,
    /// `st_mode`, including the file-type bits.
    pub mode: u32,
    /// Owning user id.
    pub uid: u32,
    /// Owning group id.
    pub gid: u32,
    /// `st_flags` — the BSD flags.
    pub flags: u32,
    /// Source device number.
    pub dev: String,
    /// Source inode number.
    pub ino: String,
    /// Hard link count at the source.
    pub nlink: String,
    /// Extended attributes, name to base64 value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xattrs: Vec<(String, String)>,
    /// Textual ACL, if the entry had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acl: Option<String>,
    /// Windows attributes, if the source was Windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win_attrs: Option<u32>,
    /// Raw symlink target, base64, for a symlink.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_target: Option<String>,
    /// The **rel\_path** of the entry this one shares an inode with, base64.
    ///
    /// A path, never a `files.id`. An id is assigned by whichever catalog inserted the
    /// row and means nothing anywhere else, and the entire point of this file is that
    /// another machine can read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardlink_of: Option<String>,
    /// Whether the destination filesystem could not hold this entry's metadata.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub meta_offloaded: bool,
    /// BLAKE3-256 of the content, base64, once hashed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// Why the attempt failed, for [`FileState::Failed`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What a run changed about one entry, as the caller has it before it is encoded.
///
/// Deliberately the shape of [`FileWrite`], which is what the caller is holding anyway —
/// with two differences that are the whole reason this is a separate struct. There is no
/// `flow_id`, because the file name is the flow. And `hardlink_of` is the parent's path
/// rather than its row id, because an id means nothing on the machine that reads this.
#[derive(Debug)]
pub struct Change<'a> {
    /// Path relative to the flow's source root.
    pub rel_path: &'a Path,
    /// What kind of entry it is.
    pub kind: EntryKind,
    /// Source metadata as of this write.
    pub meta: &'a Meta,
    /// Where the entry is in the copy lifecycle.
    pub state: FileState,
    /// Raw symlink target, for a symlink.
    pub link_target: Option<&'a Path>,
    /// Path of the entry this one shares an inode with.
    pub hardlink_of: Option<&'a Path>,
    /// Whether the destination could not store some of the metadata.
    pub meta_offloaded: bool,
    /// BLAKE3-256 of the content, when the run hashed it.
    pub hash: Option<&'a [u8]>,
    /// Why the attempt failed, for [`FileState::Failed`].
    pub error: Option<&'a str>,
}

impl Record {
    /// Encodes one change for the wire.
    #[must_use]
    pub fn new(change: &Change<'_>) -> Self {
        let meta = change.meta;
        Self {
            v: FORMAT_VERSION,
            path: encode_path(change.rel_path),
            kind: change.kind.as_i64(),
            state: change.state.as_i64(),
            size: meta.size.to_string(),
            mtime_ns: meta.mtime_ns.to_string(),
            ctime_ns: meta.ctime_ns.to_string(),
            btime_ns: meta.btime_ns.map(|ns| ns.to_string()),
            atime_ns: meta.atime_ns.to_string(),
            mode: meta.mode,
            uid: meta.uid,
            gid: meta.gid,
            flags: meta.flags,
            dev: meta.dev.to_string(),
            ino: meta.ino.to_string(),
            nlink: meta.nlink.to_string(),
            xattrs: meta
                .xattrs
                .iter()
                .map(|(k, v)| (k.clone(), BASE64.encode(v)))
                .collect(),
            acl: meta.acl.clone(),
            win_attrs: meta.win_attrs,
            link_target: change.link_target.map(encode_path),
            hardlink_of: change.hardlink_of.map(encode_path),
            meta_offloaded: change.meta_offloaded,
            hash: change.hash.map(|h| BASE64.encode(h)),
            error: change.error.map(ToOwned::to_owned),
        }
    }

    /// The path this record describes.
    fn rel_path(&self) -> Result<PathBuf> {
        decode_path(&self.path, "path")
    }

    /// Turns the record back into the metadata half of an index row.
    fn meta(&self) -> Result<Meta> {
        Ok(Meta {
            size: number(&self.size, "size")?,
            mtime_ns: number(&self.mtime_ns, "mtime_ns")?,
            ctime_ns: number(&self.ctime_ns, "ctime_ns")?,
            btime_ns: match &self.btime_ns {
                Some(raw) => Some(number(raw, "btime_ns")?),
                None => None,
            },
            atime_ns: number(&self.atime_ns, "atime_ns")?,
            mode: self.mode,
            uid: self.uid,
            gid: self.gid,
            flags: self.flags,
            dev: number(&self.dev, "dev")?,
            ino: number(&self.ino, "ino")?,
            nlink: number(&self.nlink, "nlink")?,
            xattrs: self
                .xattrs
                .iter()
                .map(|(name, value)| Ok((name.clone(), decode(value, "xattr")?)))
                .collect::<Result<Vec<_>>>()?,
            acl: self.acl.clone(),
            win_attrs: self.win_attrs,
        })
    }
}

/// A journal open for appending.
///
/// Held for the length of a run rather than reopened per batch: a run appends once per
/// committed transaction, and paying an `open` and a directory lookup for each of those
/// on a spinning disk is the cost this design exists to avoid.
#[derive(Debug)]
pub struct Journal {
    file: File,
    path: PathBuf,
}

impl Journal {
    /// Opens — creating if needed — the journal for one flow on a destination.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Destination`] if the directory or the file cannot be opened.
    pub fn open(dest: &Path, flow_uuid: &str) -> Result<Self> {
        let dir = crate::location_file::journal_dir(dest);
        fs::create_dir_all(&dir).map_err(|e| NodhError::destination_io(&dir, e))?;

        let path = crate::location_file::journal_path(dest, flow_uuid);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| NodhError::destination_io(&path, e))?;
        Ok(Self { file, path })
    }

    /// Appends a batch of records and flushes them to the platter.
    ///
    /// One write and one `fsync` for the whole batch, not per record. A batch is a
    /// thousand rows or two seconds (see [`crate::store::Batch`]), so this is the cost
    /// the journal was chosen over continuous snapshotting to pay — and it has to be
    /// paid, because a record still sitting in a kernel buffer when the machine dies
    /// describes exactly the run this file exists to survive.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Destination`] if the write or the sync fails, or
    /// [`NodhError::Catalog`] if a record cannot be serialized.
    pub fn append(&mut self, records: &[Record]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }

        let mut buf = Vec::with_capacity(records.len() * 256);
        for record in records {
            serde_json::to_writer(&mut buf, record)
                .map_err(|e| NodhError::catalog("journal_serialize", e))?;
            buf.push(b'\n');
        }

        self.file
            .write_all(&buf)
            .map_err(|e| NodhError::destination_io(&self.path, e))?;
        self.file
            .sync_data()
            .map_err(|e| NodhError::destination_io(&self.path, e))?;
        Ok(())
    }
}

/// Empties one flow's journal, keeping the file.
///
/// Called after a snapshot publishes, because the snapshot supersedes everything the
/// journal held. Only ever this flow's: a concurrent flow on the same drive is still
/// appending to its own, and truncating that would drop records it has just written.
///
/// Truncating rather than unlinking so an open handle held by this run keeps writing to
/// the file the next reader will open, instead of to an unlinked inode nothing can find.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the file exists and cannot be truncated.
pub fn clear(dest: &Path, flow_uuid: &str) -> Result<()> {
    let path = crate::location_file::journal_path(dest, flow_uuid);
    if !path.exists() {
        return Ok(());
    }
    File::create(&path).map_err(|e| NodhError::destination_io(&path, e))?;
    Ok(())
}

/// Applies a journal to `flow_id` in an index, and returns how many rows it wrote.
///
/// Idempotent: [`files::upsert`] keys on `(flow_id, rel_path)`, so replaying a journal
/// whose records are already in the index changes nothing. That is what makes it safe to
/// replay one that a crash left holding records the snapshot beside it already carries.
///
/// Two passes, because a record's `hardlink_of` may name a path that appears later in the
/// file. The first writes every row with no link; the second resolves the parents once
/// every row has an id.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the file cannot be read, [`NodhError::Validation`]
/// if a line is not a record this build understands — naming the line — or
/// [`NodhError::Catalog`] if the index cannot be written.
pub fn replay(conn: &Connection, flow_id: i64, path: &Path) -> Result<u64> {
    let records = read(path)?;
    if records.is_empty() {
        return Ok(0);
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| NodhError::catalog("journal_replay_begin", e))?;

    let mut written = 0_u64;
    for record in &records {
        let rel_path = record.rel_path()?;
        let meta = record.meta()?;
        let kind = discriminant(EntryKind::from_i64(record.kind), "kind", record.kind)?;
        let state = discriminant(FileState::from_i64(record.state), "state", record.state)?;
        let link_target = match &record.link_target {
            Some(raw) => Some(decode_path(raw, "link_target")?),
            None => None,
        };
        let hash = match &record.hash {
            Some(raw) => Some(decode(raw, "hash")?),
            None => None,
        };

        files::upsert(
            &tx,
            &FileWrite {
                flow_id,
                rel_path: &rel_path,
                kind,
                meta: &meta,
                state,
                // Not the run that wrote the record: that run happened on another
                // machine, and its id addresses a `runs` row this catalog does not have.
                run_id: None,
                link_target: link_target.as_deref(),
                hardlink_of: None,
                meta_offloaded: record.meta_offloaded,
                content_hash: hash.as_deref(),
                error: record.error.as_deref(),
                // A journal records rows that were committed, never a copy in flight, so
                // there is no resume state to carry — and one from another machine would
                // not be actionable here anyway. See the same note in `snapshot::import`.
                bytes_done: 0,
                staged_name: None,
            },
        )?;
        written += 1;
    }

    // Second pass. Every row exists now, so a parent named anywhere in the file resolves.
    for record in &records {
        let Some(raw) = &record.hardlink_of else {
            continue;
        };
        let parent_path = decode_path(raw, "hardlink_of")?;
        let child_path = record.rel_path()?;

        // A parent the journal names but does not carry is dropped rather than errored.
        // It means the cluster straddled the last snapshot, and the relationship is a
        // restore-time optimisation on filesystems without hard links — worth keeping
        // when it is there, never worth refusing a replay over.
        let (Some(parent), Some(child)) = (
            files::get_by_rel_path(&tx, flow_id, &parent_path)?,
            files::get_by_rel_path(&tx, flow_id, &child_path)?,
        ) else {
            continue;
        };
        files::set_hardlink_of(&tx, child.id, Some(parent.id))?;
    }

    tx.commit()
        .map_err(|e| NodhError::catalog("journal_replay_commit", e))?;
    Ok(written)
}

/// Parses every line of a journal.
///
/// A malformed line is an error naming its number, not a skip. A journal that is half
/// garbage means something wrote to the drive that was not `nodh`, and importing the good
/// half of it would put a picture into the catalog that nothing on the drive matches.
fn read(path: &Path) -> Result<Vec<Record>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(NodhError::destination_io(path, e)),
    };

    let mut records = Vec::new();
    for (offset, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|e| NodhError::destination_io(path, e))?;
        if line.trim().is_empty() {
            continue;
        }
        let record: Record = serde_json::from_str(&line).map_err(|e| NodhError::Validation {
            message: format!(
                "{}: line {} is not a journal record: {e}",
                path.display(),
                offset + 1
            ),
        })?;
        if record.v > FORMAT_VERSION {
            return Err(NodhError::Validation {
                message: format!(
                    "{}: line {} is journal format {}, and this build of nodh understands \
                     up to {FORMAT_VERSION}; upgrade nodh rather than risking a partial read",
                    path.display(),
                    offset + 1,
                    record.v
                ),
            });
        }
        records.push(record);
    }
    Ok(records)
}

/// Encodes a path for a JSON string. See the module docs.
fn encode_path(path: &Path) -> String {
    BASE64.encode(path_to_bytes(path))
}

/// Decodes a path written by [`encode_path`].
fn decode_path(raw: &str, field: &str) -> Result<PathBuf> {
    Ok(path_from_bytes(decode(raw, field)?))
}

/// Decodes one base64 field.
fn decode(raw: &str, field: &str) -> Result<Vec<u8>> {
    BASE64.decode(raw).map_err(|e| NodhError::Validation {
        message: format!("journal record has an unreadable {field}: {e}"),
    })
}

/// Parses one of the fields held as a string because JSON numbers are `f64`.
fn number<T: std::str::FromStr>(raw: &str, field: &str) -> Result<T> {
    raw.parse().map_err(|_| NodhError::Validation {
        message: format!("journal record has an unreadable {field}: {raw:?}"),
    })
}

/// Turns an unknown discriminant into an error rather than a default.
///
/// A `kind` or `state` this build does not know means the journal was written by a newer
/// `nodh`. Defaulting would file the row under something wrong; guessing "copied" would
/// tell the next diff to skip a file nobody has copied.
fn discriminant<T>(parsed: Option<T>, field: &str, raw: i64) -> Result<T> {
    parsed.ok_or_else(|| NodhError::Validation {
        message: format!(
            "journal record has a {field} of {raw}, which this build of nodh does not \
             understand; upgrade nodh rather than risking a partial read"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::open_in_memory;
    use crate::migrations::migrate;
    use crate::store::flows;
    use nodh_core::{Flow, Location, LocationCaps, LocationKind};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-journal-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    /// An index with one flow, and the flow's id and uuid.
    fn seeded() -> (Connection, i64, String) {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();

        let mut ids = Vec::new();
        for name in ["src", "dst"] {
            ids.push(
                crate::store::locations::insert(
                    &conn,
                    &Location {
                        uuid: format!("uuid-{name}"),
                        name: name.to_owned(),
                        kind: LocationKind::Local,
                        path: PathBuf::from(format!("/{name}")),
                        volume_id: None,
                        caps: LocationCaps::default(),
                        s3: None,
                        probed_at: None,
                        created_at: "2026-08-08T00:00:00Z".to_owned(),
                    },
                )
                .unwrap(),
            );
        }

        let uuid = "uuid-nightly".to_owned();
        let flow_id = flows::insert(
            &conn,
            &Flow {
                uuid: uuid.clone(),
                name: "nightly".to_owned(),
                src_id: ids[0],
                dst_id: ids[1],
                dest_prefix: PathBuf::from("nightly"),
                excludes: Vec::new(),
                created_at: "2026-08-08T00:00:00Z".to_owned(),
            },
        )
        .unwrap();
        (conn, flow_id, uuid)
    }

    /// Metadata with every awkward field populated.
    fn awkward_meta() -> Meta {
        Meta {
            size: 4096,
            // Past 2001, so a naive JSON number round trip loses the low digits.
            mtime_ns: 1_763_000_000_123_456_789,
            ctime_ns: 1_763_000_000_987_654_321,
            btime_ns: Some(1_600_000_000_000_000_001),
            atime_ns: 1_763_000_000_000_000_002,
            mode: 0o100_640,
            uid: 501,
            gid: 20,
            flags: 0x0000_8000,
            dev: 16_777_233,
            ino: 9_007_199_254_740_995,
            nlink: 2,
            // Not valid UTF-8, and not valid UTF-8 on purpose.
            xattrs: vec![("com.apple.quarantine".to_owned(), vec![0xff, 0xfe, 0x00, 1])],
            acl: Some("!#acl 1\ngroup:everyone:deny:delete".to_owned()),
            win_attrs: None,
        }
    }

    /// A `rel_path` that is not valid UTF-8, which is the case a lossy conversion loses.
    fn awkward_path() -> PathBuf {
        path_from_bytes(b"photos/\xff\xfe.jpg".to_vec())
    }

    fn record(path: &Path, meta: &Meta, hardlink_of: Option<&Path>) -> Record {
        Record::new(&Change {
            rel_path: path,
            kind: EntryKind::File,
            meta,
            state: FileState::Copied,
            link_target: None,
            hardlink_of,
            meta_offloaded: true,
            hash: Some(&[7_u8; 32]),
            error: None,
        })
    }

    #[test]
    fn a_record_round_trips_through_json_unchanged() {
        // The one that catches a lazy `to_string_lossy` or a nanosecond timestamp put
        // through a JSON number.
        let meta = awkward_meta();
        let original = record(&awkward_path(), &meta, None);

        let line = serde_json::to_string(&original).unwrap();
        let parsed: Record = serde_json::from_str(&line).unwrap();

        assert_eq!(parsed, original);
        assert_eq!(parsed.rel_path().unwrap(), awkward_path());
        assert_eq!(parsed.meta().unwrap(), meta);
    }

    #[test]
    fn replaying_onto_an_empty_index_reproduces_the_row() {
        // If the row that comes back is not the row that went in, the next diff re-copies
        // the file and the journal earned nothing.
        let (conn, flow_id, uuid) = seeded();
        let dir = TempDir::new("replay");
        let meta = awkward_meta();

        let mut journal = Journal::open(&dir.0, &uuid).unwrap();
        journal
            .append(&[record(&awkward_path(), &meta, None)])
            .unwrap();

        let path = crate::location_file::journal_path(&dir.0, &uuid);
        assert_eq!(replay(&conn, flow_id, &path).unwrap(), 1);

        let row = files::get_by_rel_path(&conn, flow_id, &awkward_path())
            .unwrap()
            .unwrap();
        assert_eq!(row.rel_path, awkward_path());
        assert_eq!(row.meta, meta);
        assert_eq!(row.state, FileState::Copied);
        assert!(row.meta_offloaded);
        assert_eq!(row.content_hash.as_deref(), Some(&[7_u8; 32][..]));
    }

    #[test]
    fn replaying_the_same_journal_twice_changes_nothing() {
        let (conn, flow_id, uuid) = seeded();
        let dir = TempDir::new("idempotent");

        let mut journal = Journal::open(&dir.0, &uuid).unwrap();
        journal
            .append(&[record(Path::new("a.txt"), &awkward_meta(), None)])
            .unwrap();

        let path = crate::location_file::journal_path(&dir.0, &uuid);
        replay(&conn, flow_id, &path).unwrap();
        replay(&conn, flow_id, &path).unwrap();

        let rows: i64 = conn
            .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1, "a second replay must not duplicate the row");
    }

    #[test]
    fn a_hardlink_replays_whichever_end_comes_first() {
        // The parent may be named before or after the child in the file, and the second
        // pass is what makes both orders work.
        for (first, second) in [("parent.txt", "child.txt"), ("child.txt", "parent.txt")] {
            let (conn, flow_id, uuid) = seeded();
            let dir = TempDir::new(&format!("hardlink-{first}"));
            let meta = awkward_meta();

            let mut journal = Journal::open(&dir.0, &uuid).unwrap();
            let mut records = vec![
                record(Path::new("parent.txt"), &meta, None),
                record(Path::new("child.txt"), &meta, Some(Path::new("parent.txt"))),
            ];
            if first == "child.txt" {
                records.reverse();
            }
            journal.append(&records).unwrap();

            let path = crate::location_file::journal_path(&dir.0, &uuid);
            replay(&conn, flow_id, &path).unwrap();

            let parent = files::get_by_rel_path(&conn, flow_id, Path::new("parent.txt"))
                .unwrap()
                .unwrap();
            let child = files::get_by_rel_path(&conn, flow_id, Path::new("child.txt"))
                .unwrap()
                .unwrap();
            assert_eq!(
                child.hardlink_of,
                Some(parent.id),
                "{first} before {second} lost the link"
            );
        }
    }

    #[test]
    fn a_torn_last_line_is_refused_rather_than_half_imported() {
        // What a SIGKILL mid-append leaves. Taking the good half would put rows into the
        // catalog that nothing on the drive matches.
        let (conn, flow_id, uuid) = seeded();
        let dir = TempDir::new("torn");

        let mut journal = Journal::open(&dir.0, &uuid).unwrap();
        journal
            .append(&[record(Path::new("whole.txt"), &awkward_meta(), None)])
            .unwrap();

        let path = crate::location_file::journal_path(&dir.0, &uuid);
        let mut raw = fs::read(&path).unwrap();
        raw.extend_from_slice(br#"{"v":1,"path":"YQ==","kind":0,"si"#);
        fs::write(&path, raw).unwrap();

        let err = replay(&conn, flow_id, &path).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
        assert!(err.to_string().contains("line 2"), "{err}");

        let rows: i64 = conn
            .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            rows, 0,
            "nothing may be committed when a line is unreadable"
        );
    }

    #[test]
    fn a_journal_from_a_newer_nodh_is_refused() {
        let (conn, flow_id, uuid) = seeded();
        let dir = TempDir::new("future");
        let path = crate::location_file::journal_path(&dir.0, &uuid);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        let mut record = record(Path::new("a.txt"), &awkward_meta(), None);
        record.v = FORMAT_VERSION + 1;
        fs::write(
            &path,
            format!("{}\n", serde_json::to_string(&record).unwrap()),
        )
        .unwrap();

        let err = replay(&conn, flow_id, &path).unwrap_err();
        assert!(err.to_string().contains("upgrade nodh"), "{err}");
    }

    #[test]
    fn an_unknown_state_is_refused_rather_than_defaulted() {
        // Guessing "copied" here would tell the next diff to skip a file nobody copied.
        let (conn, flow_id, uuid) = seeded();
        let dir = TempDir::new("state");
        let path = crate::location_file::journal_path(&dir.0, &uuid);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        let mut record = record(Path::new("a.txt"), &awkward_meta(), None);
        record.state = 99;
        fs::write(
            &path,
            format!("{}\n", serde_json::to_string(&record).unwrap()),
        )
        .unwrap();

        let err = replay(&conn, flow_id, &path).unwrap_err();
        assert!(err.to_string().contains("state of 99"), "{err}");
    }

    #[test]
    fn replaying_a_journal_that_is_not_there_is_not_an_error() {
        // A destination that has been backed up to only by a build without journals.
        let (conn, flow_id, _) = seeded();
        let dir = TempDir::new("absent");
        let path = crate::location_file::journal_path(&dir.0, "nobody");
        assert_eq!(replay(&conn, flow_id, &path).unwrap(), 0);
    }

    #[test]
    fn clearing_empties_the_file_and_keeps_it() {
        let dir = TempDir::new("clear");
        let uuid = "uuid-nightly";

        let mut journal = Journal::open(&dir.0, uuid).unwrap();
        journal
            .append(&[record(Path::new("a.txt"), &awkward_meta(), None)])
            .unwrap();

        let path = crate::location_file::journal_path(&dir.0, uuid);
        assert!(fs::metadata(&path).unwrap().len() > 0);

        clear(&dir.0, uuid).unwrap();
        assert!(path.is_file(), "the file stays; only its contents go");
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    }

    #[test]
    fn two_flows_on_one_drive_keep_separate_journals() {
        // The reason there is a directory rather than one `journal.ndjson`: the run lock
        // is per flow, so both of these can be appending at the same moment.
        let dir = TempDir::new("two-flows");
        for uuid in ["uuid-a", "uuid-b"] {
            let mut journal = Journal::open(&dir.0, uuid).unwrap();
            journal
                .append(&[record(Path::new("a.txt"), &awkward_meta(), None)])
                .unwrap();
        }

        clear(&dir.0, "uuid-a").unwrap();

        assert_eq!(
            fs::metadata(crate::location_file::journal_path(&dir.0, "uuid-a"))
                .unwrap()
                .len(),
            0
        );
        assert!(
            fs::metadata(crate::location_file::journal_path(&dir.0, "uuid-b"))
                .unwrap()
                .len()
                > 0,
            "one flow's snapshot must not clear another's journal"
        );
    }

    #[test]
    fn appending_nothing_writes_nothing() {
        // A no-op run must not touch the drive at all, not even to fsync an empty write.
        let dir = TempDir::new("empty");
        let mut journal = Journal::open(&dir.0, "uuid-a").unwrap();
        journal.append(&[]).unwrap();
        assert_eq!(
            fs::metadata(crate::location_file::journal_path(&dir.0, "uuid-a"))
                .unwrap()
                .len(),
            0
        );
    }
}
