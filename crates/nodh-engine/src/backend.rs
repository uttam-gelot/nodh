//! Maps a registered location to a live backend.
//!
//! This is the one place that knows which [`LocationKind`] is served by which
//! implementation. Everything downstream holds `Box<dyn Source>` or `Box<dyn Sink>`
//! and cannot tell a local directory from an S3 bucket — which is the property that
//! makes "any location as source, any location as destination" a real statement rather
//! than an aspiration.
//!
//! Adding a remote kind is a variant in [`LocationKind`], a crate, and one arm in each
//! function below. No caller changes.

use nodh_core::{Location, LocationCaps, LocationKind, NodhError, Result, Sink, Source};
use nodh_fs_local::{LocalSink, LocalSource};
use std::path::Path;

/// Opens `location` for reading.
///
/// # Errors
///
/// Returns whatever the backend for `location.kind` returns opening it — for S3, a
/// [`NodhError::Validation`] if the location has no `s3` config.
pub fn open_source(location: &Location) -> Result<Box<dyn Source>> {
    match location.kind {
        LocationKind::Local => Ok(Box::new(LocalSource::new())),
        LocationKind::S3 => Ok(Box::new(nodh_fs_s3::S3Source::new(location)?)),
    }
}

/// Opens `location` for writing, using the capabilities recorded at registration.
///
/// The caps come from the catalog rather than from a fresh probe: probing writes to
/// the destination, and a `nodh backup` that dirties the drive before the user has asked
/// for anything is doing work it was not told to do.
///
/// # Errors
///
/// Returns [`NodhError::NotImplemented`] for a location kind this build cannot serve.
pub fn open_sink(location: &Location) -> Result<Box<dyn Sink>> {
    open_sink_at(location, Path::new(""), "")
}

/// Opens `location` for writing into one flow's subtree of `data/`.
///
/// This is what `nodh backup` uses. The prefix lives in the sink rather than being
/// joined on at each of the dozen call sites in the copy loop: forgetting it at one of
/// them would write outside the flow's tree, and into a *different flow's* tree when
/// two flows share a drive.
///
/// `stage_tag` is the flow's UUID. Staging is shared by every flow writing into one
/// destination, and the tag is how [`Sink::prune_staging`] tells this flow's abandoned
/// writes from another flow's live ones.
///
/// # Errors
///
/// Returns whatever the backend for `location.kind` returns opening it — for S3, a
/// [`NodhError::Validation`] if the location has no `s3` config.
pub fn open_sink_at(
    location: &Location,
    dest_prefix: &Path,
    stage_tag: &str,
) -> Result<Box<dyn Sink>> {
    match location.kind {
        LocationKind::Local => Ok(Box::new(LocalSink::with_prefix(
            location.path.clone(),
            location.caps.clone(),
            dest_prefix,
            stage_tag,
        ))),
        LocationKind::S3 => Ok(Box::new(nodh_fs_s3::S3Sink::new(
            location,
            dest_prefix,
            stage_tag,
        )?)),
    }
}

/// Measures what `location`'s filesystem can actually store.
///
/// Writes probe files and deletes them again, so it is only run when the user asks for
/// it — at `nodh location add` and `nodh location probe`.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the probe cannot be written, or
/// [`NodhError::Validation`] if an S3 location has no `s3` config.
pub fn probe(location: &Location) -> Result<LocationCaps> {
    match location.kind {
        LocationKind::Local => nodh_fs_local::probe(&location.path),
        LocationKind::S3 => {
            let config = location.s3.as_ref().ok_or_else(|| NodhError::Validation {
                message: format!("location {:?} has kind s3 but no s3 config", location.name),
            })?;
            nodh_fs_s3::probe(config)
        }
    }
}

/// Confirms that `location` accepts a write now, which a probe of a bucket does not: it only
/// lists. Separate from [`probe`] because a bucket that refuses writes is still a good source.
///
/// Does nothing for a local folder, whose probe already writes to it.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the bucket refuses the write or the delete after it,
/// or [`NodhError::Validation`] if its configuration or credentials are missing.
pub fn check_writable(location: &Location) -> Result<()> {
    match (location.kind, &location.s3) {
        (LocationKind::S3, Some(config)) => nodh_fs_s3::check_writable(config),
        _ => Ok(()),
    }
}

/// Whether `nodh` keeps its own files at `location`: the manifest, the index snapshot and the
/// journal that let another computer take a drive over.
///
/// A bucket holds only the backed-up files, their metadata sidecars and the run lock. Its
/// index is in the catalog on this computer alone.
#[must_use]
pub fn keeps_index_files(location: &Location) -> bool {
    match location.kind {
        LocationKind::Local => true,
        LocationKind::S3 => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::traits::ScanCfg;
    use std::fs;
    use std::path::{Path, PathBuf};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-backend-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::remove_dir_all(&path).ok();
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn location(path: &Path, caps: LocationCaps) -> Location {
        Location {
            uuid: "uuid-1".to_owned(),
            name: "tmp".to_owned(),
            kind: LocationKind::Local,
            path: path.to_path_buf(),
            volume_id: None,
            caps,
            s3: None,
            probed_at: None,
            created_at: "2026-08-07T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn a_local_location_opens_as_both_a_source_and_a_sink() {
        // The property the whole restructure is for: one registered place, either
        // role, chosen at runtime.
        let dir = TempDir::new("both");
        fs::write(dir.0.join("a.txt"), b"x").unwrap();
        let caps = probe(&location(&dir.0, LocationCaps::default())).unwrap();
        let loc = location(&dir.0, caps);

        let source = open_source(&loc).unwrap();
        let found = source
            .walk(&dir.0, &ScanCfg::default())
            .filter_map(std::result::Result::ok)
            .any(|e| e.rel_path == Path::new("a.txt"));
        assert!(found, "the same location did not read back");

        let sink = open_sink(&loc).unwrap();
        let fs_type = {
            use nodh_os::{Current, Platform as _};
            Current::fs_type_name(&dir.0).unwrap()
        };
        assert_eq!(
            sink.caps().fs_type,
            fs_type,
            "the sink did not probe its folder"
        );
    }

    #[test]
    fn the_sink_uses_the_recorded_caps_not_a_fresh_probe() {
        // Opening a sink must not touch the destination. Recorded caps that disagree
        // with reality prove the probe was not re-run behind the caller's back.
        let dir = TempDir::new("caps");
        let caps = LocationCaps {
            fs_type: "recorded-not-probed".to_owned(),
            ..LocationCaps::default()
        };

        let sink = open_sink(&location(&dir.0, caps)).unwrap();
        assert_eq!(sink.caps().fs_type, "recorded-not-probed");
        assert!(
            !dir.0.join(".nodh").exists(),
            "opening a sink must not write to the destination"
        );
    }

    #[test]
    fn probing_leaves_nothing_behind() {
        let dir = TempDir::new("clean");
        probe(&location(&dir.0, LocationCaps::default())).unwrap();
        let leftovers: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(std::result::Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert!(leftovers.is_empty(), "probe left {leftovers:?}");
    }

    fn s3_location() -> Location {
        Location {
            uuid: "uuid-s3".to_owned(),
            name: "cloud".to_owned(),
            kind: LocationKind::S3,
            path: PathBuf::from("s3://bucket/prefix"),
            volume_id: None,
            caps: LocationCaps::default(),
            s3: None,
            probed_at: None,
            created_at: "2026-08-07T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn an_s3_location_without_config_is_a_validation_error() {
        // Every entry point routes S3 into nodh-fs-s3 now, which itself refuses a
        // location with no `s3` config — this proves that check is actually reached
        // rather than misrouting through the local backend or panicking.
        let Err(source_err) = open_source(&s3_location()) else {
            panic!("expected a Validation error from open_source");
        };
        let Err(sink_err) = open_sink(&s3_location()) else {
            panic!("expected a Validation error from open_sink");
        };
        let probe_err = probe(&s3_location()).unwrap_err();

        for err in [source_err, sink_err, probe_err] {
            assert_eq!(err.exit_code(), 2, "{err}");
        }
    }
}
