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
use std::path::{Component, Path, PathBuf};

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
///
/// `case_sensitive` is the filesystem's rule. On a case-insensitive one (APFS by
/// default, NTFS, exFAT) `/Volumes/HDD/Photos` and `/volumes/hdd/photos` are one folder,
/// and `canonicalize` does not fix the case, so a plain `starts_with` would let the
/// overlap through.
#[must_use]
pub fn contains(ancestor: &Path, descendant: &Path, case_sensitive: bool) -> bool {
    if case_sensitive {
        return descendant.starts_with(ancestor);
    }
    let mut rest = descendant.components();
    ancestor.components().all(|a| {
        rest.next().is_some_and(|d| {
            a.as_os_str().to_string_lossy().to_lowercase()
                == d.as_os_str().to_string_lossy().to_lowercase()
        })
    })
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
/// `case_sensitive` is true only when both filesystems compare names by case. When
/// either does not, paths that differ only by case count as the same, which can only
/// refuse a pair, never let a bad one through.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] describing which of the three it is.
pub fn validate_pair(src: &Path, dst: &Path, case_sensitive: bool) -> Result<()> {
    let invalid = |message: String| NodhError::Validation { message };

    if contains(src, dst, case_sensitive) && contains(dst, src, case_sensitive) {
        return Err(invalid(format!(
            "the source and destination are the same place ({})",
            src.display()
        )));
    }
    if contains(src, dst, case_sensitive) {
        return Err(invalid(format!(
            "the destination {} is inside the source {}: the backup would copy its own \
             output back into itself",
            dst.display(),
            src.display()
        )));
    }
    if contains(dst, src, case_sensitive) {
        return Err(invalid(format!(
            "the source {} is inside the destination {}: a later prune would treat the \
             originals as stale copies and delete them",
            src.display(),
            dst.display()
        )));
    }
    Ok(())
}

/// Brings a destination prefix to the form the overlap check compares.
///
/// The prefix is joined under the destination's `data/`, so it must stay there. An
/// absolute path replaces `data/` outright when joined, and `..` climbs out of it, so
/// either would let a flow write, and later prune, outside the folder nodh owns. `.`
/// parts are dropped, so `.` and `./a` read as the root and `a`.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] for an absolute prefix or one with `..`.
pub fn normalize_prefix(prefix: &Path) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in prefix.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(NodhError::Validation {
                    message: format!(
                        "the prefix {} must be a relative folder inside the destination, \
                         with no '..' and no leading '/'",
                        prefix.display()
                    ),
                });
            }
        }
    }
    Ok(out)
}

/// Rejects a prefix that shares a folder with another flow on the same destination.
///
/// Each flow mirrors its source into its prefix and prunes what the source no longer
/// has. Two flows in one folder, or one in a folder inside the other's, each see the
/// other's files as stale and delete them. The catalog's
/// `UNIQUE (src_id, dst_id, dest_prefix)` stops only the same pair from reusing a
/// folder, so this check compares against every flow on the destination.
///
/// The empty prefix is the whole `data/` folder, so it contains every other prefix.
/// A flow there must be the only flow on the destination.
///
/// `others` holds `(flow name, prefix)` for the flows already on the destination.
/// `case_sensitive` is the destination filesystem's rule, as in [`contains`].
///
/// # Errors
///
/// Returns [`NodhError::Validation`] that names the flow in the way.
pub fn validate_prefix_free<'a>(
    prefix: &Path,
    others: impl IntoIterator<Item = (&'a str, &'a Path)>,
    case_sensitive: bool,
) -> Result<()> {
    let prefix = normalize_prefix(prefix)?;
    for (name, other) in others {
        // A stored prefix that fails to normalize predates this check. Compare it as
        // stored: refusing every new flow on that drive helps no one.
        let other = normalize_prefix(other).unwrap_or_else(|_| other.to_path_buf());
        let message = if prefix.as_os_str().is_empty() {
            format!(
                "flow '{name}' already writes to this destination. A flow with an empty \
                 prefix uses the whole data folder, so it must be the only flow there"
            )
        } else if other.as_os_str().is_empty() {
            format!(
                "flow '{name}' uses the whole data folder on this destination, so no \
                 other flow can write there"
            )
        } else if contains(&other, &prefix, case_sensitive)
            || contains(&prefix, &other, case_sensitive)
        {
            format!(
                "the prefix {} overlaps flow '{name}', which writes to {}. Each flow \
                 prunes files it did not copy, so two flows in one folder delete each \
                 other's backups",
                prefix.display(),
                other.display()
            )
        } else {
            continue;
        };
        return Err(NodhError::Validation { message });
    }
    Ok(())
}

/// Rejects a flow folder that nests with a flow folder on a different destination.
///
/// [`validate_prefix_free`] compares flows on one destination only. Two local
/// destinations can still share folders: a Location registered at `/Volumes/HDD` and
/// another at `/Volumes/HDD/data/photos` put the second one's whole tree inside the
/// first one's `photos` flow. That flow then prunes the other's files, as in
/// [`validate_prefix_free`].
///
/// `folder` is the absolute folder the flow mirrors into (`<destination>/data/<prefix>`).
/// `others` holds `(flow name, folder)` for flows on the other local destinations.
/// `case_sensitive` is true only when every filesystem involved compares by case.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] that names the flow in the way.
pub fn validate_folder_free<'a>(
    folder: &Path,
    others: impl IntoIterator<Item = (&'a str, &'a Path)>,
    case_sensitive: bool,
) -> Result<()> {
    for (name, other) in others {
        if contains(other, folder, case_sensitive) || contains(folder, other, case_sensitive) {
            return Err(NodhError::Validation {
                message: format!(
                    "the folder {} overlaps flow '{name}', which writes to {} on another \
                     Location. Each flow prunes files it did not copy, so two flows in one \
                     folder delete each other's backups",
                    folder.display(),
                    other.display()
                ),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_trees_are_a_valid_pair() {
        validate_pair(
            Path::new("/Users/u/Documents"),
            Path::new("/Volumes/HDD"),
            true,
        )
        .unwrap();
    }

    #[test]
    fn a_flow_into_itself_is_refused() {
        let err =
            validate_pair(Path::new("/Volumes/HDD"), Path::new("/Volumes/HDD"), true).unwrap_err();
        assert!(err.to_string().contains("same place"), "{err}");
    }

    #[test]
    fn a_destination_inside_the_source_is_refused() {
        let err = validate_pair(
            Path::new("/Volumes/HDD"),
            Path::new("/Volumes/HDD/backups"),
            true,
        )
        .unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("its own output"), "{err}");
    }

    #[test]
    fn a_source_inside_the_destination_is_refused() {
        // The dangerous direction: nothing fails at backup time, and then a prune
        // decides the originals are orphaned copies.
        let err = validate_pair(
            Path::new("/Volumes/HDD/live"),
            Path::new("/Volumes/HDD"),
            true,
        )
        .unwrap_err();
        assert!(err.to_string().contains("delete them"), "{err}");
    }

    #[test]
    fn containment_is_component_wise_not_string_prefix() {
        // `/Volumes/a` is a string prefix of `/Volumes/ab` and must not be treated as
        // its parent — that would refuse a pair of perfectly ordinary sibling drives.
        assert!(!contains(
            Path::new("/Volumes/a"),
            Path::new("/Volumes/ab"),
            true
        ));
        assert!(contains(
            Path::new("/Volumes/a"),
            Path::new("/Volumes/a/b"),
            true
        ));
        validate_pair(Path::new("/Volumes/a"), Path::new("/Volumes/ab"), true).unwrap();
    }

    #[test]
    fn containment_includes_the_path_itself() {
        assert!(contains(Path::new("/a"), Path::new("/a"), true));
    }

    #[test]
    fn a_case_insensitive_filesystem_sees_through_a_change_of_case() {
        let (src, dst) = (
            Path::new("/Volumes/HDD/Photos"),
            Path::new("/volumes/hdd/photos/b"),
        );
        assert!(contains(src, dst, false));
        assert!(!contains(src, dst, true));
        let err = validate_pair(src, dst, false).unwrap_err();
        assert!(err.to_string().contains("its own output"), "{err}");
        let err = validate_pair(src, Path::new("/volumes/hdd/photos"), false).unwrap_err();
        assert!(err.to_string().contains("same place"), "{err}");
    }

    #[test]
    fn ignoring_case_still_compares_whole_components() {
        assert!(!contains(
            Path::new("/Volumes/A"),
            Path::new("/volumes/ab"),
            false
        ));
    }

    #[test]
    fn a_prefix_stays_inside_the_data_folder() {
        assert_eq!(
            normalize_prefix(Path::new("./a/./b")).unwrap(),
            Path::new("a/b")
        );
        assert_eq!(normalize_prefix(Path::new(".")).unwrap(), Path::new(""));
        for bad in ["/etc", "../escape", "a/../../b"] {
            let err = normalize_prefix(Path::new(bad)).unwrap_err();
            assert!(err.to_string().contains("relative folder"), "{bad}: {err}");
        }
    }

    #[test]
    fn sibling_prefixes_on_one_destination_are_allowed() {
        let others = [("photos", Path::new("photos")), ("ab", Path::new("ab"))];
        validate_prefix_free(Path::new("a"), others, true).unwrap();
    }

    #[test]
    fn the_same_prefix_from_another_source_is_refused() {
        let err = validate_prefix_free(Path::new("./photos"), [("p", Path::new("photos"))], true)
            .unwrap_err();
        assert!(err.to_string().contains("overlaps flow 'p'"), "{err}");
    }

    #[test]
    fn nested_prefixes_are_refused_both_ways() {
        let parent = [("outer", Path::new("a"))];
        assert!(validate_prefix_free(Path::new("a/b"), parent, true).is_err());
        let child = [("inner", Path::new("a/b"))];
        assert!(validate_prefix_free(Path::new("a"), child, true).is_err());
    }

    #[test]
    fn nesting_ignores_case_on_a_case_insensitive_destination() {
        let others = [("outer", Path::new("Photos"))];
        assert!(validate_prefix_free(Path::new("photos/2024"), others, false).is_err());
        validate_prefix_free(Path::new("photos/2024"), others, true).unwrap();
    }

    #[test]
    fn the_root_prefix_must_be_alone_on_its_destination() {
        let err = validate_prefix_free(Path::new(""), [("x", Path::new("x"))], true).unwrap_err();
        assert!(err.to_string().contains("only flow"), "{err}");
        let err =
            validate_prefix_free(Path::new("y"), [("root", Path::new("."))], true).unwrap_err();
        assert!(err.to_string().contains("whole data folder"), "{err}");
        validate_prefix_free(Path::new(""), [], true).unwrap();
    }

    #[test]
    fn folders_on_nested_destinations_are_compared() {
        let others = [("outer", Path::new("/Volumes/HDD/data/photos"))];
        let inner = Path::new("/Volumes/HDD/data/photos/data/phone");
        let err = validate_folder_free(inner, others, true).unwrap_err();
        assert!(err.to_string().contains("overlaps flow 'outer'"), "{err}");
        let outer = [("inner", inner)];
        assert!(validate_folder_free(Path::new("/Volumes/HDD/data/photos"), outer, true).is_err());
        validate_folder_free(Path::new("/Volumes/HDD/data/music"), outer, true).unwrap();
        assert!(
            validate_folder_free(Path::new("/volumes/hdd/DATA/photos/x"), others, false).is_err()
        );
    }
}
