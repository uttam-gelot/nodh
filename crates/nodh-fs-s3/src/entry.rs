//! Maps rust-s3's `Object` (one row of a `ListObjectsV2` response) onto `nodh-core`'s
//! `Entry`/`Meta`, and synthesizes the directory entries S3 doesn't have.

use nodh_core::{Entry, EntryKind, Meta, NodhError, Result};
use s3::serde_types::Object;
use std::path::PathBuf;

/// Conventional mode bits for a synthesized entry — never applied to a real
/// filesystem (`caps::probe`'s `LocationCaps` for S3 already reports `posix_mode:
/// false`), but a non-zero, kind-appropriate default avoids a `0` mode value leaking
/// into a destination that *can* apply it.
pub(crate) const FILE_MODE: u32 = 0o100_644;
const DIR_MODE: u32 = 0o040_755;

/// Builds a `File` entry from one listed object.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if `obj.last_modified` isn't parseable RFC 3339 — a
/// malformed timestamp from the API is a source-read failure, not a validation problem
/// with anything `nodh` constructed.
pub fn from_object(obj: &Object, rel_path: PathBuf) -> Result<Entry> {
    let meta = meta_from_object(obj, FILE_MODE)?;
    Ok(Entry {
        rel_path,
        kind: EntryKind::File,
        meta,
        link_target: None,
    })
}

/// Builds a `Dir` entry from an S3 "folder marker" object (a zero-byte key ending in
/// `/`, as created by the console's "New Folder"), reusing its real `last_modified`
/// instead of the epoch placeholder [`synthetic_dir`] uses.
///
/// # Errors
///
/// As [`from_object`].
pub fn dir_from_marker(obj: &Object, rel_path: PathBuf) -> Result<Entry> {
    let meta = meta_from_object(obj, DIR_MODE)?;
    Ok(Entry {
        rel_path,
        kind: EntryKind::Dir,
        meta,
        link_target: None,
    })
}

/// Builds a `Dir` entry for a key prefix with no explicit marker object.
///
/// Epoch timestamps are fine here: `nodh-engine`'s copy loop treats directory metadata as
/// provisional, always (re)creating the directory regardless of what the diff says.
#[must_use]
pub fn synthetic_dir(rel_path: PathBuf) -> Entry {
    Entry {
        rel_path,
        kind: EntryKind::Dir,
        meta: Meta {
            size: 0,
            mtime_ns: 0,
            ctime_ns: 0,
            atime_ns: 0,
            btime_ns: None,
            mode: DIR_MODE,
            uid: 0,
            gid: 0,
            flags: 0,
            dev: 0,
            ino: 0,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        },
        link_target: None,
    }
}

pub(crate) fn meta_from_object(obj: &Object, mode: u32) -> Result<Meta> {
    let mtime_ns = parse_last_modified(&obj.last_modified, &obj.key)?;
    Ok(Meta {
        size: obj.size,
        // S3 has exactly one timestamp; there is no separate change-time or
        // access-time concept to fill mtime/ctime/atime with anything more precise.
        mtime_ns,
        ctime_ns: mtime_ns,
        atime_ns: mtime_ns,
        btime_ns: None,
        mode,
        uid: 0,
        gid: 0,
        flags: 0,
        dev: 0,
        ino: 0,
        nlink: 1,
        xattrs: Vec::new(),
        acl: None,
        win_attrs: None,
    })
}

/// S3's `LastModified` in a `ListObjectsV2` response body is RFC 3339 with fractional
/// seconds (e.g. `"2013-09-17T18:07:53.000Z"`) — a different shape than
/// `nodh_core::time`'s deliberately strict `parse_rfc3339`, which only accepts `nodh`'s own
/// 20-character no-fraction format. Parsed here instead of adding a second timestamp
/// convention to `nodh-core` for one caller.
fn parse_last_modified(raw: &str, key: &str) -> Result<i128> {
    time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
        .map(time::OffsetDateTime::unix_timestamp_nanos)
        .map_err(|e| {
            NodhError::source_io(
                PathBuf::from(key),
                std::io::Error::other(format!("unparseable S3 LastModified {raw:?}: {e}")),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(key: &str, size: u64, last_modified: &str) -> Object {
        Object {
            last_modified: last_modified.to_owned(),
            e_tag: None,
            storage_class: None,
            key: key.to_owned(),
            owner: None,
            size,
        }
    }

    #[test]
    fn a_listed_object_becomes_a_file_entry() {
        let obj = object("photos/a.jpg", 1024, "2013-09-17T18:07:53.000Z");
        let entry = from_object(&obj, PathBuf::from("photos/a.jpg")).unwrap();
        assert_eq!(entry.kind, EntryKind::File);
        assert_eq!(entry.meta.size, 1024);
        assert_eq!(entry.meta.mode, FILE_MODE);
        assert_eq!(entry.meta.mtime_ns, entry.meta.ctime_ns);
        assert_eq!(entry.meta.mtime_ns, entry.meta.atime_ns);
        assert!(entry.link_target.is_none());
    }

    #[test]
    fn fractional_seconds_parse_even_though_nodh_cores_own_parser_rejects_them() {
        let obj = object("k", 0, "2013-09-17T18:07:53.000Z");
        let entry = from_object(&obj, PathBuf::from("k")).unwrap();
        // 2013-09-17T18:07:53Z, verified against a known-good epoch conversion.
        assert_eq!(entry.meta.mtime_ns, 1_379_441_273_000_000_000);
    }

    #[test]
    fn a_malformed_timestamp_is_a_source_error_naming_the_key() {
        let obj = object("bad-key.txt", 0, "not-a-timestamp");
        let err = from_object(&obj, PathBuf::from("bad-key.txt")).unwrap_err();
        assert_eq!(err.exit_code(), 3);
        assert!(err.to_string().contains("bad-key.txt"), "{err}");
    }

    #[test]
    fn a_folder_marker_becomes_a_dir_entry_with_its_real_timestamp() {
        let obj = object("photos/vacation/", 0, "2013-09-17T18:07:53.000Z");
        let entry = dir_from_marker(&obj, PathBuf::from("photos/vacation")).unwrap();
        assert_eq!(entry.kind, EntryKind::Dir);
        assert_eq!(entry.meta.mode, DIR_MODE);
        assert_eq!(entry.meta.mtime_ns, 1_379_441_273_000_000_000);
    }

    #[test]
    fn a_synthetic_dir_uses_the_epoch() {
        let entry = synthetic_dir(PathBuf::from("photos"));
        assert_eq!(entry.kind, EntryKind::Dir);
        assert_eq!(entry.meta.mtime_ns, 0);
        assert_eq!(entry.meta.mode, DIR_MODE);
    }
}
