//! Row structs and the one `from_row` per table that every query reuses.
//!
//! This module owns the byte boundary. Paths cross into `SQLite` as raw bytes and come
//! back as raw bytes; the conversion happens in exactly two functions,
//! [`path_to_bytes`] and [`path_from_bytes`], and nowhere else.

use nodh_core::meta::{EntryKind, FileState, Meta};
use nodh_core::xattr_codec;
use nodh_core::{Flow, Location, LocationCaps, LocationKind, S3Config};
use nodh_os::{Current, Platform as _};
use rusqlite::Row;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Encodes a path for storage in a `BLOB` column.
///
/// macOS filenames are arbitrary byte sequences. Any that are not valid UTF-8 — and
/// on a real disk there are always some — would be corrupted or rejected by a
/// `String` round trip, after which the tool can never find that file again. The
/// encoding itself is [`nodh_os::path_bytes`]: raw bytes on Unix, WTF-8 on Windows.
#[must_use]
pub fn path_to_bytes(path: &Path) -> std::borrow::Cow<'_, [u8]> {
    nodh_os::path_bytes(path)
}

/// Decodes a path previously stored by [`path_to_bytes`].
#[must_use]
pub fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    Current::path_from_bytes(bytes)
}

/// Canonical column list for `locations`. Never `SELECT *` — column order changes
/// break positional `row.get(i)` silently.
pub const LOCATION_COLUMNS: &str = "id, uuid, name, kind, path, volume_id, caps_json, \
     probed_at, created_at, generation, snapshot_id, s3_config_json";

/// A location row, paired with the primary key the catalog addresses it by.
///
/// The domain type is [`nodh_core::Location`]; the `id` and `generation` are
/// storage-specific, so they ride alongside rather than being duplicated into a parallel
/// struct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationRow {
    /// Primary key.
    pub id: i64,
    /// The location itself.
    pub location: Location,
    /// How many index snapshots this machine believes it has written to the location.
    ///
    /// Compared against the `generation` in the location's own `.nodh/location.json`
    /// to work out whether the drive is ahead of this machine or behind it. Zero for a
    /// location that has never been a destination.
    pub generation: u64,
    /// Which snapshot this machine last wrote there, or `None` if it never has.
    ///
    /// Two machines can independently reach the same `generation` over unrelated
    /// content. This is how that is told apart from genuine agreement: the same number
    /// with a different identifier means the histories forked.
    pub snapshot_id: Option<String>,
}

impl LocationRow {
    /// Maps a row selected with [`LOCATION_COLUMNS`].
    ///
    /// An unknown `kind`, or `caps_json`/`s3_config_json` that will not parse, is an
    /// error rather than a default. All three mean the row was written by a newer
    /// `nodh`, and a location that silently degrades to "local directory that can store
    /// nothing" would send a backup somewhere it does not belong.
    ///
    /// # Errors
    ///
    /// Returns a `rusqlite` error if a column is missing, mistyped, or holds a value
    /// this build does not understand.
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind_raw: String = row.get(3)?;
        let kind = LocationKind::from_str(&kind_raw).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                e.to_string().into(),
            )
        })?;

        let caps_json: String = row.get(6)?;
        let caps: LocationCaps = serde_json::from_str(&caps_json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
        })?;

        let s3_config_json: Option<String> = row.get(11)?;
        let s3 = s3_config_json
            .map(|json| {
                serde_json::from_str::<S3Config>(&json).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        11,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?;

        Ok(Self {
            id: row.get(0)?,
            location: Location {
                uuid: row.get(1)?,
                name: row.get(2)?,
                kind,
                path: path_from_bytes(row.get(4)?),
                volume_id: row.get(5)?,
                caps,
                s3,
                probed_at: row.get(7)?,
                created_at: row.get(8)?,
            },
            generation: row.get(9)?,
            snapshot_id: row.get(10)?,
        })
    }
}

/// Canonical column list for `flows`.
pub const FLOW_COLUMNS: &str = "id, uuid, name, src_id, dst_id, dest_prefix, excludes, created_at";

/// A flow row, paired with its primary key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRow {
    /// Primary key.
    pub id: i64,
    /// The flow itself.
    pub flow: Flow,
}

impl FlowRow {
    /// Maps a row selected with [`FLOW_COLUMNS`].
    ///
    /// # Errors
    ///
    /// Returns a `rusqlite` error if a column is missing, mistyped, or `excludes` is
    /// not a JSON array of strings.
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let excludes_json: String = row.get(6)?;
        let excludes: Vec<String> = serde_json::from_str(&excludes_json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
        })?;

        Ok(Self {
            id: row.get(0)?,
            flow: Flow {
                uuid: row.get(1)?,
                name: row.get(2)?,
                src_id: row.get(3)?,
                dst_id: row.get(4)?,
                dest_prefix: path_from_bytes(row.get(5)?),
                excludes,
                created_at: row.get(7)?,
            },
        })
    }
}

/// Canonical column list for `files`.
pub const FILE_COLUMNS: &str = "id, flow_id, rel_path, kind, size, mtime_ns, ctime_ns, \
     btime_ns, atime_ns, mode, uid, gid, bsd_flags, src_dev, src_ino, nlink, \
     link_target, hardlink_of, xattrs, acl, meta_offloaded, content_hash, state, \
     bytes_done, staged_name, last_run_id, error, state_changed_at, win_attrs";

/// One tracked file, directory, or special node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    /// Primary key.
    pub id: i64,
    /// Which flow this entry belongs to.
    pub flow_id: i64,
    /// Path relative to the flow's source root. Stored as bytes — see [`path_to_bytes`].
    pub rel_path: PathBuf,
    /// What kind of entry this is.
    pub kind: EntryKind,
    /// Source metadata as of the last copy.
    pub meta: Meta,
    /// Raw symlink target, for [`EntryKind::Symlink`].
    pub link_target: Option<PathBuf>,
    /// The `files.id` this entry shares an inode with, if any.
    pub hardlink_of: Option<i64>,
    /// Whether the destination filesystem could not hold this entry's metadata.
    ///
    /// On a restore, entries flagged here take their metadata from the index rather
    /// than from the file on the drive.
    pub meta_offloaded: bool,
    /// BLAKE3-256 of the content, once hashed.
    pub content_hash: Option<Vec<u8>>,
    /// Where this entry is in the copy lifecycle.
    pub state: FileState,
    /// Resume offset for a partially copied large file.
    pub bytes_done: u64,
    /// `tmp/<uuid>` while a partial copy exists on the destination.
    pub staged_name: Option<String>,
    /// The run that last touched this row.
    pub last_run_id: Option<i64>,
    /// Why the last attempt failed, for [`FileState::Failed`].
    pub error: Option<String>,
    /// When `state` last changed, RFC 3339 UTC. `None` for a row written before this
    /// column existed — not eligible for `nodh prune` until a later write gives it a
    /// real timestamp.
    pub state_changed_at: Option<String>,
}

impl FileRow {
    /// Maps a row selected with [`FILE_COLUMNS`].
    ///
    /// Unknown `kind` or `state` discriminants are surfaced as an error rather than
    /// defaulted: they mean the index was written by a newer `nodh`, and guessing would
    /// mean treating an unknown state as "done".
    ///
    /// # Errors
    ///
    /// Returns a `rusqlite` error if a column is missing, mistyped, or holds a
    /// discriminant this build does not know.
    #[allow(clippy::too_many_lines)]
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind_raw: i64 = row.get(3)?;
        let kind = EntryKind::from_i64(kind_raw).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Integer,
                format!("unknown files.kind discriminant {kind_raw}").into(),
            )
        })?;
        let state_raw: i64 = row.get(22)?;
        let state = FileState::from_i64(state_raw).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                22,
                rusqlite::types::Type::Integer,
                format!("unknown files.state discriminant {state_raw}").into(),
            )
        })?;

        let meta = Meta {
            size: u64_from_i64(row.get(4)?),
            mtime_ns: i128::from(row.get::<_, i64>(5)?),
            ctime_ns: i128::from(row.get::<_, i64>(6)?),
            btime_ns: row.get::<_, Option<i64>>(7)?.map(i128::from),
            atime_ns: i128::from(row.get::<_, i64>(8)?),
            mode: u32_from_i64(row.get(9)?),
            uid: u32_from_i64(row.get(10)?),
            gid: u32_from_i64(row.get(11)?),
            flags: u32_from_i64(row.get(12)?),
            dev: u64_from_i64(row.get(13)?),
            ino: u64_from_i64(row.get(14)?),
            nlink: u64_from_i64(row.get(15)?),
            // The `xattrs` and `acl` columns live on `Meta`, not beside it: one home
            // for the data means a query cannot read the columns and forget to put
            // them where the diff and the restore look.
            xattrs: xattr_codec::decode(&row.get::<_, Option<Vec<u8>>>(18)?.unwrap_or_default())
                .map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        18,
                        rusqlite::types::Type::Blob,
                        Box::new(e),
                    )
                })?,
            acl: row.get(19)?,
            win_attrs: row.get::<_, Option<i64>>(28)?.map(u32_from_i64),
        };

        Ok(Self {
            id: row.get(0)?,
            flow_id: row.get(1)?,
            rel_path: path_from_bytes(row.get(2)?),
            kind,
            meta,
            link_target: row.get::<_, Option<Vec<u8>>>(16)?.map(path_from_bytes),
            hardlink_of: row.get(17)?,
            meta_offloaded: row.get::<_, i64>(20)? != 0,
            content_hash: row.get(21)?,
            state,
            bytes_done: u64_from_i64(row.get(23)?),
            staged_name: row.get(24)?,
            last_run_id: row.get(25)?,
            error: row.get(26)?,
            state_changed_at: row.get(27)?,
        })
    }
}

/// Canonical column list for `runs`.
pub const RUN_COLUMNS: &str = "id, flow_id, started_at, finished_at, status, host, \
     files_copied, bytes_copied, created_at, kind, summary_json";

/// One operation recorded against a flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Primary key.
    pub id: i64,
    /// Which flow was run.
    pub flow_id: i64,
    /// When the run started, RFC 3339 UTC.
    pub started_at: String,
    /// When it ended. `NULL` while in flight — and a run that is still `NULL` on the
    /// next start is how a crashed run is recognised.
    pub finished_at: Option<String>,
    /// `running` | `complete` | `interrupted` | `failed`.
    pub status: String,
    /// Which machine ran it.
    pub host: String,
    /// Files successfully copied.
    pub files_copied: i64,
    /// Bytes successfully copied.
    pub bytes_copied: i64,
    /// Row creation time, RFC 3339 UTC.
    pub created_at: String,
    /// `backup` | `verify` | `restore` | `prune` | `reindex`.
    pub kind: String,
    /// Operation-specific summary as JSON, when the operation records richer totals.
    pub summary_json: Option<String>,
}

impl Run {
    /// Maps a row selected with [`RUN_COLUMNS`].
    ///
    /// # Errors
    ///
    /// Returns a `rusqlite` error if a column is missing or has an unexpected type.
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            flow_id: row.get(1)?,
            started_at: row.get(2)?,
            finished_at: row.get(3)?,
            status: row.get(4)?,
            host: row.get(5)?,
            files_copied: row.get(6)?,
            bytes_copied: row.get(7)?,
            created_at: row.get(8)?,
            kind: row.get(9)?,
            summary_json: row.get(10)?,
        })
    }
}

/// Reinterprets a `SQLite` integer as `u64`.
///
/// `SQLite` has one integer type and it is signed 64-bit, so a `u64` above
/// `i64::MAX` — an inode number on some filesystems — round-trips through the
/// negative range. Reinterpreting the bits is lossless; `try_into` would not be.
// The sign reinterpretation is the point of this function, not an oversight.
#[allow(clippy::cast_sign_loss)]
fn u64_from_i64(value: i64) -> u64 {
    value as u64
}

/// Narrows a `SQLite` integer to `u32`, keeping the low bits.
///
/// `mode`, `uid`, `gid` and `st_flags` are all 32-bit at the source, so the high half
/// is never populated.
// Truncation and sign loss are both intended: the source values are 32-bit.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn u32_from_i64(value: i64) -> u32 {
    value as u32
}

/// Widens a `u64` for storage in a `SQLite` integer column. Inverse of [`u64_from_i64`].
// Wrapping into the negative range is how values above `i64::MAX` are stored, and
// `u64_from_i64` reverses it exactly.
#[allow(clippy::cast_possible_wrap)]
#[must_use]
pub fn i64_from_u64(value: u64) -> i64 {
    value as i64
}

/// Widens a `u32` for storage in a `SQLite` integer column.
#[must_use]
pub fn i64_from_u32(value: u32) -> i64 {
    i64::from(value)
}

/// Builds a `LIKE` pattern that matches `substr` as a literal case-insensitive
/// substring, for use with `... LIKE <pattern> ESCAPE '\'`.
///
/// `%`/`_` are `LIKE` wildcards and `\` is the escape character this pairs with, so a
/// literal one of any of them in `substr` must not be read back as a wildcard. Shared
/// by [`crate::store::tags`] and [`crate::store::notes`], the two free-text search
/// filters `nodh find` has.
#[must_use]
pub fn like_pattern(substr: &str) -> String {
    let escaped = substr
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(test, unix))]
    use std::ffi::OsStr;
    #[cfg(all(test, unix))]
    use std::os::unix::ffi::OsStrExt;

    #[cfg(all(test, unix))]
    #[test]
    fn a_non_utf8_filename_round_trips_byte_for_byte() {
        // The reason rel_path is BLOB. `String` cannot hold this name.
        let raw = b"photos/\xff\xfe caf\xc3\xa9.jpg";
        let path = PathBuf::from(OsStr::from_bytes(raw));
        assert_eq!(path_to_bytes(&path).as_ref(), raw);
        assert_eq!(path_from_bytes(path_to_bytes(&path).to_vec()), path);
        assert!(
            path.to_str().is_none(),
            "test fixture must be invalid UTF-8"
        );
    }

    #[test]
    fn ordinary_paths_round_trip_too() {
        let path = PathBuf::from("Users/uttam/Documents/a.pdf");
        assert_eq!(path_from_bytes(path_to_bytes(&path).to_vec()), path);
    }

    #[test]
    fn large_inode_numbers_survive_the_signed_column() {
        // Inode numbers above i64::MAX exist; they must not be clamped or rejected.
        let big = u64::MAX - 3;
        assert_eq!(u64_from_i64(i64_from_u64(big)), big);
    }

    #[test]
    fn modes_survive_the_widening() {
        let mode = 0o104_755_u32;
        assert_eq!(u32_from_i64(i64_from_u32(mode)), mode);
    }
}
