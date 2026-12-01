//! A directed pairing of two registered locations.
//!
//! A flow is the unit everything else is addressed by. `nodh backup nightly` names a
//! flow, not a pair of paths, because the pair is a decision the user made once and
//! should not have to retype — and because the index has to key its per-file state on
//! *something* stable, which a pair of command-line arguments is not.
//!
//! Flows are directed: `docs -> hdd` and `hdd -> docs` are different flows with
//! different file state, and creating both is a legitimate (if unusual) thing to do.

use crate::error::{NodhError, Result};
use std::path::{Path, PathBuf};

/// A source-to-destination pairing, as held in the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    /// Stable identity, generated once at creation.
    pub uuid: String,
    /// The handle the user types, unique across flows.
    pub name: String,
    /// Catalog id of the location read from.
    pub src_id: i64,
    /// Catalog id of the location written to.
    pub dst_id: i64,
    /// Subdirectory under the destination's `data/` that this flow owns.
    ///
    /// Two flows pointing at one drive would otherwise interleave their trees, and
    /// neither `nodh prune` nor `nodh restore` could tell whose file was whose.
    pub dest_prefix: PathBuf,
    /// Glob patterns to skip, stored with the flow so a scheduled run does not depend
    /// on whoever typed the last command remembering them.
    pub excludes: Vec<String>,
    /// When the flow was created, RFC 3339 UTC.
    pub created_at: String,
}

/// Whether `ancestor` contains `descendant`, or they are the same path.
///
/// Component-wise, never string-prefix: `/Volumes/a` is not an ancestor of
/// `/Volumes/ab`, though `starts_with` on the string forms says it is. Both arguments
/// are expected to be canonicalised already — this is a question about the shape of
/// two paths, not about what is currently on disk.
#[must_use]
pub fn contains(ancestor: &Path, descendant: &Path) -> bool {
    descendant.starts_with(ancestor)
}

/// Rejects a source/destination pair that would make the run eat itself.
///
/// Three cases, all of which look reasonable when typed and none of which terminate:
///
/// - **same path** — every file is its own backup;
/// - **destination inside source** — the walk finds the copies it just wrote and
///   copies them again, forever, until the drive fills;
/// - **source inside destination** — a later `nodh prune` sees the source tree sitting
///   inside the destination with no source of its own and deletes it.
///
/// The last one is the reason this is a hard error rather than a warning. A database
/// `CHECK (src_id != dst_id)` catches only the first case; the other two are distinct
/// locations with overlapping paths.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] describing which of the three it is.
pub fn validate_pair(src: &Path, dst: &Path) -> Result<()> {
    let invalid = |message: String| NodhError::Validation { message };

    if src == dst {
        return Err(invalid(format!(
            "the source and destination are the same place ({})",
            src.display()
        )));
    }
    if contains(src, dst) {
        return Err(invalid(format!(
            "the destination {} is inside the source {}: the backup would copy its own \
             output back into itself",
            dst.display(),
            src.display()
        )));
    }
    if contains(dst, src) {
        return Err(invalid(format!(
            "the source {} is inside the destination {}: a later prune would treat the \
             originals as stale copies and delete them",
            src.display(),
            dst.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_trees_are_a_valid_pair() {
        validate_pair(Path::new("/Users/u/Documents"), Path::new("/Volumes/HDD")).unwrap();
    }

    #[test]
    fn a_flow_into_itself_is_refused() {
        let err = validate_pair(Path::new("/Volumes/HDD"), Path::new("/Volumes/HDD")).unwrap_err();
        assert!(err.to_string().contains("same place"), "{err}");
    }

    #[test]
    fn a_destination_inside_the_source_is_refused() {
        let err = validate_pair(Path::new("/Volumes/HDD"), Path::new("/Volumes/HDD/backups"))
            .unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("its own output"), "{err}");
    }

    #[test]
    fn a_source_inside_the_destination_is_refused() {
        // The dangerous direction: nothing fails at backup time, and then a prune
        // decides the originals are orphaned copies.
        let err =
            validate_pair(Path::new("/Volumes/HDD/live"), Path::new("/Volumes/HDD")).unwrap_err();
        assert!(err.to_string().contains("delete them"), "{err}");
    }

    #[test]
    fn containment_is_component_wise_not_string_prefix() {
        // `/Volumes/a` is a string prefix of `/Volumes/ab` and must not be treated as
        // its parent — that would refuse a pair of perfectly ordinary sibling drives.
        assert!(!contains(Path::new("/Volumes/a"), Path::new("/Volumes/ab")));
        assert!(contains(Path::new("/Volumes/a"), Path::new("/Volumes/a/b")));
        validate_pair(Path::new("/Volumes/a"), Path::new("/Volumes/ab")).unwrap();
    }

    #[test]
    fn containment_includes_the_path_itself() {
        assert!(contains(Path::new("/a"), Path::new("/a")));
    }
}
