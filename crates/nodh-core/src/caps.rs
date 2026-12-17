//! What a location's filesystem can actually store.
//!
//! This is the type that makes cross-filesystem correctness possible. An APFS drive
//! holds every metadata field natively; an exFAT drive holds almost none of them. The
//! engine does not guess — a location is probed once when it is registered and the
//! answer is recorded, and every write path consults it.
//!
//! Named for the *location*, not for the sink, because capability is a property of the
//! place rather than of the role it plays. The same drive is a destination in one flow
//! and a source in another, and it stores exactly as much either way.

use crate::location::LocationKind;
use serde::{Deserialize, Serialize};

/// [`LocationCaps::mtime_granularity_ns`] value meaning the filesystem stores no usable
/// modification time at all, so timestamps must come from the index on restore.
pub const NO_TIMESTAMPS: u64 = u64::MAX;

/// Probed capabilities of a location, cached alongside its registration.
///
/// Defaults are deliberately the *pessimistic* ones: a `LocationCaps::default()` claims
/// the location can store nothing, so a probe that fails to run degrades into
/// "offload all metadata to the index", never into silent data loss.
// A capability struct is exactly the case where a pile of independent booleans is the
// right shape — each one is a separate probe result, and grouping them into sub-structs
// would add nesting without removing a single decision.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocationCaps {
    /// Extended attributes survive a write.
    pub xattrs: bool,
    /// POSIX permission bits survive a `chmod`.
    pub posix_mode: bool,
    /// `chown` works and the uid/gid stick.
    pub ownership: bool,
    /// Symbolic links can be created.
    pub symlinks: bool,
    /// Hard links can be created.
    pub hardlinks: bool,
    /// `Test` and `test` can coexist as separate files.
    pub case_sensitive: bool,
    /// Smallest representable mtime step, in nanoseconds.
    ///
    /// exFAT is `2_000_000_000` — two whole seconds. A tool that compares source and
    /// destination timestamps on such a filesystem re-copies the entire drive every
    /// run, which is why change detection compares against the index instead.
    pub mtime_granularity_ns: u64,
    /// Longest single path the filesystem accepts, in bytes.
    pub max_path_len: usize,
    /// Largest single file the filesystem accepts, in bytes.
    pub max_file_size: u64,
    /// Names must go through [`crate::portable_name`] before they reach this
    /// filesystem, because it refuses `: * ? " < > | \` or strips a trailing space or
    /// period. True for NTFS and for exFAT on Linux. False on macOS exFAT, where the
    /// driver applies the same table itself, so `nodh` writes the names unchanged.
    ///
    /// `false` when absent, so a location registered before this field existed keeps
    /// writing names exactly as it did.
    pub needs_name_mapping: bool,
    /// `f_fstypename` from `statfs(2)` — `"apfs"`, `"exfat"`, `"hfs"`, `"smbfs"`.
    pub fs_type: String,
}

impl Default for LocationCaps {
    fn default() -> Self {
        Self {
            xattrs: false,
            posix_mode: false,
            ownership: false,
            symlinks: false,
            hardlinks: false,
            case_sensitive: false,
            mtime_granularity_ns: 2_000_000_000,
            max_path_len: 255,
            max_file_size: u64::MAX,
            needs_name_mapping: false,
            fs_type: String::new(),
        }
    }
}

impl LocationCaps {
    /// Whether this location can hold any of a file's metadata on the file itself. `false`
    /// for an object store, where applying it would be a request that changes nothing.
    #[must_use]
    pub const fn stores_metadata(&self) -> bool {
        self.xattrs
            || self.posix_mode
            || self.ownership
            || self.mtime_granularity_ns != NO_TIMESTAMPS
    }

    /// `rel_path` as this filesystem stores it. See [`LocationCaps::needs_name_mapping`].
    #[must_use]
    pub fn to_disk<'a>(
        &self,
        rel_path: &'a std::path::Path,
    ) -> std::borrow::Cow<'a, std::path::Path> {
        if self.needs_name_mapping {
            crate::portable_name::encode_path(rel_path)
        } else {
            std::borrow::Cow::Borrowed(rel_path)
        }
    }

    /// The catalog path of `rel_path` as read from this filesystem. The reverse of
    /// [`LocationCaps::to_disk`].
    #[must_use]
    pub fn from_disk<'a>(
        &self,
        rel_path: &'a std::path::Path,
    ) -> std::borrow::Cow<'a, std::path::Path> {
        if self.needs_name_mapping {
            crate::portable_name::decode_path(rel_path)
        } else {
            std::borrow::Cow::Borrowed(rel_path)
        }
    }

    /// Whether metadata has to be stored in the index because the destination cannot
    /// hold it natively.
    ///
    /// When this is true, `nodh` also writes `.nodhmeta` sidecars into the destination
    /// tree. The index's primary home is the laptop, and a backup that can only be
    /// restored with the help of the machine being backed up is not a backup.
    #[must_use]
    pub fn requires_metadata_offload(&self) -> bool {
        !(self.xattrs && self.posix_mode && self.ownership)
    }

    /// Whether this destination preserves everything `nodh` wants to record.
    #[must_use]
    pub fn is_lossless(&self) -> bool {
        self.xattrs
            && self.posix_mode
            && self.ownership
            && self.symlinks
            && self.hardlinks
            && self.mtime_granularity_ns <= 1_000
    }

    /// A capability report written for the person registering a location.
    ///
    /// Returned rather than printed: `nodh-core` does not own the output channel. This
    /// is user-facing on purpose — which metadata survives is a real property of the
    /// backup, not a footnote.
    ///
    /// `native_fs` is the filesystem that keeps every field on the host OS, such as
    /// `"APFS"` on macOS. The report recommends it only for a drive that is not
    /// already that filesystem. `None` (Windows, where no filesystem holds Unix
    /// permissions) recommends nothing.
    #[must_use]
    pub fn report(&self, native_fs: Option<&str>) -> Vec<String> {
        if self.fs_type == LocationKind::S3.as_str() {
            return bucket_report();
        }
        let mut lines = Vec::new();
        let fs = if self.fs_type.is_empty() {
            "unknown"
        } else {
            &self.fs_type
        };

        if self.is_lossless() {
            lines.push(format!(
                "{fs}: full metadata fidelity. Permissions, ownership, extended \
                 attributes and timestamps are stored on the drive itself."
            ));
            lines.push(
                "Your files stay browsable in any file manager and restorable without this \
                 tool."
                    .to_owned(),
            );
            return lines;
        }

        let mut missing = Vec::new();
        if !self.posix_mode {
            missing.push("permissions");
        }
        if !self.ownership {
            missing.push("ownership");
        }
        if !self.xattrs {
            missing.push("extended attributes");
        }
        if !self.symlinks {
            missing.push("symlinks");
        }
        if !self.hardlinks {
            missing.push("hard links");
        }

        if missing.is_empty() {
            lines.push(format!("{fs}: metadata is preserved."));
        } else {
            lines.push(format!(
                "{fs}: this filesystem cannot store {}. They will be kept in the backup \
                 index and in .nodhmeta sidecars on the drive, not on the files \
                 themselves. Restoring them requires this tool.",
                join_english(&missing)
            ));
        }

        if self.mtime_granularity_ns == NO_TIMESTAMPS {
            lines.push(
                "This filesystem does not store modification times reliably. `nodh` will \
                 keep them in the index instead."
                    .to_owned(),
            );
        } else if self.mtime_granularity_ns > 1_000 {
            lines.push(format!(
                "Timestamps on this filesystem are only accurate to {}, so `nodh` compares \
                 against its own index rather than the drive.",
                humanise_duration(self.mtime_granularity_ns)
            ));
        }

        if !self.case_sensitive {
            lines.push(
                "This filesystem is case-insensitive: `Photo.jpg` and `photo.jpg` cannot \
                 both exist. Files whose names differ only by case will collide."
                    .to_owned(),
            );
        }

        if let Some(native) = native_fs
            && !fs.eq_ignore_ascii_case(native)
        {
            lines.push(format!(
                "Recommended: reformat this drive as {native}. It stores every metadata \
                 field natively, so nothing has to be offloaded."
            ));
        }
        lines
    }
}

/// The report for an S3 bucket, where there is no drive to talk about or to reformat.
fn bucket_report() -> Vec<String> {
    vec![
        "s3: a bucket stores the contents of files. Permissions, ownership, extended \
         attributes, symlinks, hard links and modification times are kept in the backup \
         index and in .nodhmeta objects next to the files. Restoring them requires this \
         tool."
            .to_owned(),
        "You can open and download the files with any S3 client.".to_owned(),
    ]
}

/// Renders a nanosecond duration in the largest unit that keeps it readable.
///
/// The interesting values in practice are 10 ms (macOS exFAT), 1 s and 2 s (FAT), so
/// the goal is "10 ms" rather than "10000000 nanoseconds".
fn humanise_duration(ns: u64) -> String {
    match ns {
        n if n >= 1_000_000_000 => {
            let secs = n / 1_000_000_000;
            format!("{secs} second{}", if secs == 1 { "" } else { "s" })
        }
        n if n >= 1_000_000 => format!("{} ms", n / 1_000_000),
        n if n >= 1_000 => format!("{} \u{b5}s", n / 1_000),
        n => format!("{n} ns"),
    }
}

/// Joins `["a", "b", "c"]` into `"a, b and c"` for a human-readable sentence.
fn join_english(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apfs() -> LocationCaps {
        LocationCaps {
            xattrs: true,
            posix_mode: true,
            ownership: true,
            symlinks: true,
            hardlinks: true,
            case_sensitive: false,
            mtime_granularity_ns: 1,
            max_path_len: 1024,
            max_file_size: u64::MAX,
            needs_name_mapping: false,
            fs_type: "apfs".to_owned(),
        }
    }

    fn exfat() -> LocationCaps {
        LocationCaps {
            fs_type: "exfat".to_owned(),
            ..LocationCaps::default()
        }
    }

    #[test]
    fn default_is_pessimistic() {
        // A probe that fails must degrade into "offload everything", never into
        // "assume the drive can hold it".
        let caps = LocationCaps::default();
        assert!(caps.requires_metadata_offload());
        assert!(!caps.is_lossless());
    }

    #[test]
    fn apfs_needs_no_offload() {
        assert!(apfs().is_lossless());
        assert!(!apfs().requires_metadata_offload());
    }

    #[test]
    fn exfat_report_warns_about_restore() {
        let lines = exfat().report(Some("APFS")).join(" ");
        assert!(lines.contains("permissions"), "{lines}");
        assert!(lines.contains("ownership"), "{lines}");
        assert!(lines.contains("requires this tool"), "{lines}");
        assert!(lines.contains("APFS"), "{lines}");
        assert!(lines.contains("2 seconds"), "{lines}");
    }

    #[test]
    fn a_bucket_is_not_described_as_a_drive_to_reformat() {
        let bucket = LocationCaps {
            fs_type: "s3".to_owned(),
            mtime_granularity_ns: NO_TIMESTAMPS,
            ..LocationCaps::default()
        };
        assert!(!bucket.stores_metadata());
        let lines = bucket.report(Some("APFS")).join(" ");
        assert!(
            lines.contains("Restoring them requires this tool"),
            "{lines}"
        );
        assert!(
            !lines.contains("drive") && !lines.contains("APFS"),
            "{lines}"
        );
        assert!(exfat().stores_metadata());
    }

    #[test]
    fn the_reformat_advice_names_the_host_filesystem_or_nothing() {
        let ext4 = exfat().report(Some("ext4")).join(" ");
        assert!(ext4.contains("reformat this drive as ext4"), "{ext4}");
        assert!(!ext4.contains("APFS"), "{ext4}");

        let none = exfat().report(None).join(" ");
        assert!(!none.contains("Recommended"), "{none}");

        let already = LocationCaps {
            fs_type: "ext4".to_owned(),
            ..exfat()
        };
        let lines = already.report(Some("ext4")).join(" ");
        assert!(!lines.contains("Recommended"), "{lines}");
    }

    #[test]
    fn granularities_read_in_sensible_units() {
        // "10 ms", not "10000000 nanoseconds". macOS exFAT is the value that matters.
        assert_eq!(humanise_duration(10_000_000), "10 ms");
        assert_eq!(humanise_duration(1_000_000_000), "1 second");
        assert_eq!(humanise_duration(2_000_000_000), "2 seconds");
        assert_eq!(humanise_duration(1_500), "1 \u{b5}s");
        assert_eq!(humanise_duration(1), "1 ns");
    }

    #[test]
    fn a_ten_millisecond_filesystem_is_still_warned_about() {
        // The real macOS exFAT case. An earlier version only warned at >= 1 s, so a
        // 10 ms drive silently looked fine.
        let caps = LocationCaps {
            mtime_granularity_ns: 10_000_000,
            ..exfat()
        };
        let lines = caps.report(Some("APFS")).join(" ");
        assert!(lines.contains("10 ms"), "{lines}");
        assert!(!caps.is_lossless());
    }

    #[test]
    fn a_filesystem_without_timestamps_says_so() {
        let caps = LocationCaps {
            mtime_granularity_ns: NO_TIMESTAMPS,
            ..exfat()
        };
        let lines = caps.report(Some("APFS")).join(" ");
        assert!(
            lines.contains("does not store modification times"),
            "{lines}"
        );
    }

    #[test]
    fn caps_round_trip_through_repo_json() {
        // These are persisted in .nodh/repo.json and re-read on every mount.
        let json = serde_json::to_string(&apfs()).unwrap();
        let back: LocationCaps = serde_json::from_str(&json).unwrap();
        assert_eq!(back, apfs());
    }

    #[test]
    fn missing_fields_fall_back_to_the_pessimistic_default() {
        // Forward compatibility: a repo.json written by an older nodh must still load.
        let back: LocationCaps = serde_json::from_str(r#"{"fs_type":"exfat"}"#).unwrap();
        assert_eq!(back, exfat());
    }

    #[test]
    fn english_lists_read_naturally() {
        assert_eq!(join_english(&[]), "");
        assert_eq!(join_english(&["a"]), "a");
        assert_eq!(join_english(&["a", "b"]), "a and b");
        assert_eq!(join_english(&["a", "b", "c"]), "a, b and c");
    }
}
