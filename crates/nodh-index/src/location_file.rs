//! Reading and writing `.nodh/location.json` on a destination location.
//!
//! This file is the location's identity as seen *from the drive*. `nodh backup --auto`
//! finds a half-finished drive by scanning mounted volumes for it and matching the
//! UUID against the catalog — not by remembering a mount path, which is neither
//! stable across reboots nor meaningful for the S3 and SFTP sinks the `Sink` trait is
//! shaped for.
//!
//! It is written **lazily**, when a location is first used as the destination end of a
//! flow. Registering a folder as a source must leave no trace in it; a `.nodh/`
//! directory appearing inside someone's Documents because they typed
//! `nodh location add` is the tool making a mess of a place it was only asked to read.

use nodh_core::{LocationManifest, NodhError, Result};
use nodh_os::{Current, Platform as _};
use std::fs;
use std::path::{Path, PathBuf};

/// Directory holding all `nodh` state on a destination location.
pub const NODH_DIR: &str = ".nodh";
/// Staging area for in-flight writes, inside [`NODH_DIR`].
pub const TMP_DIR: &str = "tmp";
/// Where the mirrored source tree lives, alongside [`NODH_DIR`].
pub const DATA_DIR: &str = "data";
/// Per-flow run locks, inside [`NODH_DIR`].
pub const LOCKS_DIR: &str = "locks";
/// The marker file itself.
pub const MANIFEST_FILE: &str = "location.json";
/// End-of-run export of this destination's rows, inside [`NODH_DIR`].
pub const SNAPSHOT_FILE: &str = "index.sqlite";
/// The previous [`SNAPSHOT_FILE`], kept one deep.
pub const SNAPSHOT_BACKUP: &str = "index.sqlite.bak";
/// Per-flow crash journals, inside [`NODH_DIR`].
pub const JOURNAL_DIR: &str = "journal";
/// Extension of a journal file. The stem is the flow's uuid.
pub const JOURNAL_EXT: &str = "ndjson";

/// Path of the marker file for a destination root.
#[must_use]
pub fn manifest_path(dest: &Path) -> PathBuf {
    dest.join(NODH_DIR).join(MANIFEST_FILE)
}

/// Path of the staging directory for a destination root.
#[must_use]
pub fn tmp_path(dest: &Path) -> PathBuf {
    dest.join(NODH_DIR).join(TMP_DIR)
}

/// Path of the mirrored data tree for a destination root.
#[must_use]
pub fn data_path(dest: &Path) -> PathBuf {
    dest.join(DATA_DIR)
}

/// Path of the run-lock directory for a destination root.
///
/// Not created by [`create_layout`]: a lock directory is made by the first run that
/// takes a lock, and a destination that has only ever been registered should not carry
/// an empty one.
#[must_use]
pub fn locks_path(dest: &Path) -> PathBuf {
    dest.join(NODH_DIR).join(LOCKS_DIR)
}

/// Path of the index snapshot for a destination root.
///
/// Not created by [`create_layout`] either: a destination that has been registered but
/// never backed up to has nothing to snapshot, and an empty database file there would
/// be indistinguishable from a run that copied nothing.
#[must_use]
pub fn snapshot_path(dest: &Path) -> PathBuf {
    dest.join(NODH_DIR).join(SNAPSHOT_FILE)
}

/// Path of the previous index snapshot for a destination root.
#[must_use]
pub fn snapshot_backup_path(dest: &Path) -> PathBuf {
    dest.join(NODH_DIR).join(SNAPSHOT_BACKUP)
}

/// Directory holding the per-flow crash journals for a destination root.
///
/// Not created by [`create_layout`], for the reason [`locks_path`] is not: it is made by
/// the first run that writes a journal, and a destination that has only been registered
/// should not carry an empty one.
#[must_use]
pub fn journal_dir(dest: &Path) -> PathBuf {
    dest.join(NODH_DIR).join(JOURNAL_DIR)
}

/// Path of one flow's journal on a destination root.
///
/// One file per flow, not one per drive. The run lock keys on the flow (see
/// [`crate`]'s module docs), so two flows writing here can run at the same time, and two
/// processes appending records of a thousand rows each to one file is a torn-line problem
/// `O_APPEND` does not solve at that size. Separate files remove the contention rather
/// than managing it, and let a run clear its own journal without touching a concurrent
/// flow's.
///
/// The uuid is the stem because it is the flow's stable identity — a name can be taken by
/// something else after a `nodh flow rm`, and a `files.id` means nothing on another machine.
#[must_use]
pub fn journal_path(dest: &Path, flow_uuid: &str) -> PathBuf {
    journal_dir(dest).join(format!("{flow_uuid}.{JOURNAL_EXT}"))
}

/// Whether `dest` already holds nodh location state.
#[must_use]
pub fn exists(dest: &Path) -> bool {
    manifest_path(dest).is_file()
}

/// Reads the manifest from a destination root.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the file cannot be read, or
/// [`NodhError::Validation`] if it is not parseable or was written by a newer `nodh`.
pub fn read(dest: &Path) -> Result<LocationManifest> {
    let path = manifest_path(dest);
    let text = fs::read_to_string(&path).map_err(|e| NodhError::destination_io(&path, e))?;
    let manifest: LocationManifest =
        serde_json::from_str(&text).map_err(|e| NodhError::Validation {
            message: format!(
                "{} is not a valid nodh location marker: {e}",
                path.display()
            ),
        })?;

    if !manifest.is_supported() {
        return Err(NodhError::Validation {
            message: format!(
                "{} was written by a newer version of nodh (location format {}); \
                 upgrade nodh rather than risking a partial read",
                path.display(),
                manifest.format_version
            ),
        });
    }
    Ok(manifest)
}

/// Writes the manifest atomically: to a temp file, then rename into place.
///
/// A crash mid-write would otherwise leave a truncated `location.json`, which is
/// indistinguishable from a corrupt one. `rename(2)` on the same filesystem is
/// atomic, so the marker is either the old one or the new one, never half of each.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the directory or file cannot be written.
pub fn write(dest: &Path, manifest: &LocationManifest) -> Result<()> {
    let dir = dest.join(NODH_DIR);
    fs::create_dir_all(&dir).map_err(|e| NodhError::destination_io(&dir, e))?;

    let json = serde_json::to_string_pretty(manifest).map_err(|e| NodhError::Catalog {
        op: "serialize_location_manifest",
        source: Box::new(e),
    })?;

    let staged = dir.join(format!("{MANIFEST_FILE}.tmp"));
    fs::write(&staged, json.as_bytes()).map_err(|e| NodhError::destination_io(&staged, e))?;

    let final_path = manifest_path(dest);
    Current::rename_replace(&staged, &final_path).map_err(|e| {
        // Leave no debris if the rename is the thing that failed.
        fs::remove_file(&staged).ok();
        NodhError::destination_io(&final_path, e)
    })?;
    Ok(())
}

/// Creates `.nodh/`, `.nodh/tmp/` and `data/` under a destination root.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if any directory cannot be created.
pub fn create_layout(dest: &Path) -> Result<()> {
    for dir in [tmp_path(dest), data_path(dest)] {
        fs::create_dir_all(&dir).map_err(|e| NodhError::destination_io(&dir, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::LocationCaps;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-locfile-{tag}-{}-{:?}",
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

    fn manifest() -> LocationManifest {
        LocationManifest::new(
            "uuid-1",
            LocationCaps::default(),
            "laptop",
            "2026-08-07T00:00:00Z",
        )
    }

    #[test]
    fn write_then_read_round_trips() {
        let dir = TempDir::new("roundtrip");
        assert!(!exists(&dir.0));
        write(&dir.0, &manifest()).unwrap();
        assert!(exists(&dir.0));
        assert_eq!(read(&dir.0).unwrap(), manifest());
    }

    #[test]
    fn writing_leaves_no_temp_file_behind() {
        let dir = TempDir::new("notemp");
        write(&dir.0, &manifest()).unwrap();
        assert!(
            !dir.0
                .join(NODH_DIR)
                .join(format!("{MANIFEST_FILE}.tmp"))
                .exists()
        );
    }

    #[test]
    fn a_corrupt_marker_is_a_validation_error_not_a_panic() {
        let dir = TempDir::new("corrupt");
        fs::create_dir_all(dir.0.join(NODH_DIR)).unwrap();
        fs::write(manifest_path(&dir.0), b"{ this is not json").unwrap();
        let err = read(&dir.0).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
    }

    #[test]
    fn a_location_from_the_future_is_refused() {
        let dir = TempDir::new("future");
        let mut m = manifest();
        m.format_version = 999;
        write(&dir.0, &m).unwrap();
        let err = read(&dir.0).unwrap_err();
        assert!(err.to_string().contains("newer version"), "{err}");
    }

    #[test]
    fn create_layout_makes_every_directory() {
        let dir = TempDir::new("layout");
        create_layout(&dir.0).unwrap();
        assert!(tmp_path(&dir.0).is_dir());
        assert!(data_path(&dir.0).is_dir());
    }
}
