//! Whether a location is there, before a run and during it.
//!
//! A drive and a bucket go away in different ways. A drive is there while its mount point
//! is a directory on the device the run started against. A bucket has no mount point: it is
//! there while it answers. A run asks through this module so that it does not look for a
//! bucket's name on the local disk.

use crate::backend;
use nodh_core::{Location, LocationKind, NodhError, Result};
use nodh_os::{Current, Platform as _};
use std::io;
use std::path::Path;

/// What a destination looked like when the run started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// The device that holds the destination's root.
    Device(u64),
    /// A bucket. Nothing about it identifies "the same one" beyond its own address.
    Remote,
}

/// Fails fast if the source is not there, rather than reporting every file as failed.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if it cannot be read, or [`NodhError::Validation`] if it is
/// not a directory or its credentials are not set.
pub fn require_readable(src: &Location) -> Result<()> {
    match src.kind {
        LocationKind::Local => match std::fs::symlink_metadata(&src.path) {
            Ok(md) if md.is_dir() => Ok(()),
            Ok(_) => Err(not_a_directory(&src.path)),
            Err(e) => Err(NodhError::source_io(&src.path, e)),
        },
        LocationKind::S3 => backend::probe(src).map(drop).map_err(|e| match e {
            // The probe cannot know which side of the flow it was asked about.
            NodhError::Destination { path, source } => NodhError::source_io(path, source),
            other => other,
        }),
    }
}

/// Fails fast if the destination is not there — the unplugged-drive case.
///
/// A bucket is not asked anything here. Taking the run lock is the next step, and it writes
/// an object to the bucket, which tests more than a question could.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if it is missing, or [`NodhError::Validation`] if it is
/// not a directory.
pub fn require_writable(dst: &Location) -> Result<Presence> {
    match dst.kind {
        LocationKind::Local => device_of(&dst.path).map(Presence::Device),
        LocationKind::S3 => Ok(Presence::Remote),
    }
}

/// Whether `error` is the destination having gone away rather than one bad path.
///
/// Asked only about errors that already blamed the destination. An unwritable file and an
/// unmounted volume both arrive as [`NodhError::Destination`]; what separates them is whether
/// the destination is still the one the run started against.
///
/// For a drive the comparison is on the device id, not on the path existing. `hdiutil
/// detach` and pulling a cable both leave `/Volumes/<name>` behind as an empty directory
/// often enough that "is the root still there" answers yes for a drive that is emphatically
/// gone — and then every remaining entry fails one at a time. A bucket is asked again: if it
/// does not answer, the next file will not do better.
#[must_use]
pub fn is_gone(dst: &Location, at_start: Presence, error: &NodhError) -> bool {
    matches!(error, NodhError::Destination { .. })
        && match at_start {
            Presence::Device(device) => !matches!(device_of(&dst.path), Ok(now) if now == device),
            Presence::Remote => backend::probe(dst).is_err(),
        }
}

fn device_of(path: &Path) -> Result<u64> {
    match std::fs::symlink_metadata(path) {
        Ok(md) if md.is_dir() => Current::entry_stat(path, &md)
            .map(|st| st.dev)
            .map_err(|e| NodhError::destination_io(path, io::Error::other(e.to_string()))),
        Ok(_) => Err(not_a_directory(path)),
        Err(e) => Err(NodhError::destination_io(path, e)),
    }
}

fn not_a_directory(path: &Path) -> NodhError {
    NodhError::Validation {
        message: format!("{} is not a directory", path.display()),
    }
}
