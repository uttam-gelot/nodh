//! Destination capability probing.
//!
//! `nodh` does not infer what a filesystem can store from its name. Names lie: an SMB
//! share reports `smbfs` whether the server behind it is a NAS that keeps xattrs or
//! one that discards them, and a FUSE driver can report anything. So the probe
//! *attempts* each operation on a real file and records what survived.
//!
//! Everything it creates is deleted before it returns, including on the failure path.

use nodh_core::caps::NO_TIMESTAMPS;
use nodh_core::{LocationCaps, NodhError, Result};
use nodh_os::{Current, Platform as _};
use std::fs;
use std::path::{Path, PathBuf};

/// xattr name used by the probe. Namespaced so it cannot collide with a real one.
const PROBE_XATTR: &str = "user.nodh.probe";
/// A whole second, aligned to every candidate granularity below.
const PROBE_BASE_SECS: i64 = 1_600_000_000;

/// Timestamp granularities to test for, finest first.
///
/// The probe reports the first one the filesystem can actually represent. Measuring
/// rather than assuming matters: macOS exFAT is neither nanosecond-exact nor the
/// two-second FAT classic — it stores **10 ms**, and a probe that only knew about
/// 1 ns / 1 s / 2 s reports whichever of those a lucky test value happened to match.
const GRANULARITY_LADDER: [u64; 9] = [
    1,             // nanosecond: APFS
    100,           // 100 ns: NTFS
    1_000,         // microsecond
    1_000_000,     // millisecond
    10_000_000,    // 10 ms: macOS exFAT
    100_000_000,   // 100 ms
    1_000_000_000, // second
    2_000_000_000, // two seconds: FAT
    NO_TIMESTAMPS, // nothing survived; treat timestamps as unstorable
];

/// Everything the probe creates, cleaned up by [`ProbeArea::drop`].
///
/// A `Drop` guard rather than a cleanup call at the end: the probe has many early
/// returns, and an artifact left behind in `.nodh/` would be indistinguishable from
/// a real staged write to the resume logic.
struct ProbeArea {
    dir: PathBuf,
    /// The `.nodh/` directory, when the probe is what created it.
    ///
    /// A location is probed when it is *registered*, before anything knows whether it
    /// will ever be a destination — so probing a folder that is only ever going to be
    /// a source must leave it exactly as it was found. Removing `.nodh/` blindly
    /// would instead delete the real one on a drive that already holds backups.
    created_nodh_dir: Option<PathBuf>,
}

impl ProbeArea {
    fn new(dest: &Path) -> Result<Self> {
        let nodh_dir = dest.join(".nodh");
        let created_nodh_dir = (!nodh_dir.exists()).then(|| nodh_dir.clone());

        let dir = nodh_dir.join("probe");
        fs::create_dir_all(&dir).map_err(|e| NodhError::destination_io(&dir, e))?;
        Ok(Self {
            dir,
            created_nodh_dir,
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for ProbeArea {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
        if let Some(nodh_dir) = &self.created_nodh_dir {
            // `remove_dir`, never `remove_dir_all`: it succeeds only if the directory
            // is empty, so a concurrent writer that put something real in there in the
            // meantime keeps it.
            fs::remove_dir(nodh_dir).ok();
        }
    }
}

/// Measures what `dest` can actually store.
///
/// Run once at `nodh init` and cached in `.nodh/repo.json`; re-validated on mount so
/// that reformatting a drive under an existing repo is caught rather than silently
/// changing what gets preserved.
///
/// Individual probes that fail are recorded as "unsupported", not propagated — a
/// filesystem rejecting `chown` is the answer, not an error. Only an unwritable
/// destination fails the whole call.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the probe directory or its first file cannot
/// be created at all, which means the destination is not usable as a backup target.
pub fn probe(dest: &Path) -> Result<LocationCaps> {
    let area = ProbeArea::new(dest)?;
    let file = area.path("probe.dat");
    fs::write(&file, b"nodh capability probe").map_err(|e| NodhError::destination_io(&file, e))?;

    let caps = LocationCaps {
        xattrs: probe_xattrs(&file),
        posix_mode: probe_posix_mode(&file),
        ownership: probe_ownership(&file),
        symlinks: probe_symlinks(&area),
        hardlinks: probe_hardlinks(&area, &file),
        case_sensitive: probe_case_sensitivity(&area),
        mtime_granularity_ns: probe_mtime_granularity(&file),
        max_path_len: 1024,
        max_file_size: u64::MAX,
        needs_name_mapping: probe_name_mapping(&area),
        fs_type: Current::fs_type_name(dest)?,
    };

    Ok(caps)
}

/// Can an extended attribute be set and read back?
///
/// This is the one that decides whether `com.apple.quarantine` and Finder tags
/// survive a backup, and on exFAT it is always false.
fn probe_xattrs(file: &Path) -> bool {
    if Current::set_xattr(file, PROBE_XATTR, b"1").is_err() {
        return false;
    }
    let stored = matches!(Current::get_xattr(file, PROBE_XATTR), Ok(Some(v)) if v == b"1");
    Current::remove_xattr(file, PROBE_XATTR).ok();
    stored
}

/// Do POSIX permission bits stick?
///
/// exFAT accepts `chmod` silently and reports whatever its mount options say, so the
/// value has to be read back rather than trusting the call's return code.
fn probe_posix_mode(file: &Path) -> bool {
    if Current::set_mode(file, 0o600).is_err() {
        return false;
    }
    stat(file).is_some_and(|st| st.mode & 0o777 == 0o600)
}

/// Does the filesystem actually *store* ownership?
///
/// Changing the group to a **different** group and reading it back is the only test
/// that answers this. A no-op `chown` to the current owner returns success on every
/// filesystem, including ones that store no ownership at all — macOS mounts exFAT with
/// a fixed uid/gid from mount options, so `ls -l` shows a plausible owner that is not
/// recorded anywhere and will not survive a remount elsewhere.
///
/// Getting this wrong is the expensive direction: a false "ownership is preserved"
/// means `nodh` does not offload uid/gid into the index, and the restore loses them
/// silently. So an inconclusive probe reports `false`.
///
/// A non-root process can only change a file's group, and only to a group it belongs
/// to — hence `getgroups`. If the process is in only one group there is nothing to
/// change to, and the answer is the pessimistic one.
fn probe_ownership(file: &Path) -> bool {
    let Some(before) = stat(file) else {
        return false;
    };
    let original_gid = before.gid;

    let Some(other_gid) = Current::groups().into_iter().find(|&g| g != original_gid) else {
        // Nothing to change to — cannot demonstrate that ownership is stored.
        return false;
    };

    // The owner stays as it is: a non-root process may only change the group.
    if Current::set_owner(file, before.uid, other_gid).is_err() {
        return false;
    }
    let stored = stat(file).is_some_and(|st| st.gid == other_gid);

    // Put it back, so the probe leaves no trace even in metadata.
    Current::set_owner(file, before.uid, original_gid).ok();
    stored
}

/// The probe file's own fields. `None` if it cannot be read, which every probe treats
/// as "not stored".
fn stat(file: &Path) -> Option<nodh_os::EntryStat> {
    let md = fs::symlink_metadata(file).ok()?;
    Current::entry_stat(file, &md).ok()
}

/// Can symbolic links be created?
fn probe_symlinks(area: &ProbeArea) -> bool {
    let link = area.path("probe.link");
    fs::remove_file(&link).ok();
    Current::create_symlink(Path::new("probe.dat"), &link).is_ok()
}

/// Can hard links be created?
///
/// Matters because a source tree with hardlink clusters mirrored onto a filesystem
/// without them silently multiplies its size.
fn probe_hardlinks(area: &ProbeArea, file: &Path) -> bool {
    let link = area.path("probe.hard");
    fs::remove_file(&link).ok();
    fs::hard_link(file, &link).is_ok()
}

/// Can `Test` and `test` coexist?
///
/// A case-insensitive destination collides two distinct source files into one, which
/// is silent data loss unless the user is told at `init`.
fn probe_case_sensitivity(area: &ProbeArea) -> bool {
    let lower = area.path("casetest");
    let upper = area.path("CASETEST");
    fs::remove_file(&lower).ok();
    fs::remove_file(&upper).ok();

    if fs::write(&lower, b"lower").is_err() {
        return false;
    }
    if fs::write(&upper, b"UPPER").is_err() {
        return false;
    }
    // On a case-insensitive filesystem the second write overwrote the first.
    matches!(fs::read(&lower), Ok(content) if content == b"lower")
}

/// Names the probe writes to find out whether the filesystem keeps them exactly.
///
/// The first holds every character NTFS and exFAT refuse and ends in a period. The
/// second ends in a space. Windows strips both endings without an error, so a create
/// that succeeds proves nothing on its own.
const NAME_PROBES: [&str; 2] = ["names\u{1}\"*:<>?|\\.", "names "];

/// Must names go through the SFM mapping before they reach this filesystem?
///
/// Each probe name is created, then looked for in the directory listing. A refused
/// create, or a listing that shows a different name, means yes. macOS exFAT and SMB
/// say no: their drivers apply the same mapping themselves and list the original
/// name, so `nodh` must not map it a second time.
fn probe_name_mapping(area: &ProbeArea) -> bool {
    let dir = area.path("names");
    if fs::create_dir(&dir).is_err() {
        return true;
    }
    for name in NAME_PROBES {
        if fs::write(dir.join(name), b"").is_err() {
            return true;
        }
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return true;
    };
    let listed: Vec<std::ffi::OsString> = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.file_name())
        .collect();
    !NAME_PROBES.iter().all(|name| {
        listed
            .iter()
            .any(|l| l.as_os_str() == std::ffi::OsStr::new(name))
    })
}

/// How precisely does the filesystem store an mtime?
///
/// Walks [`GRANULARITY_LADDER`] from finest to coarsest and returns the first step the
/// filesystem can represent exactly. A single test timestamp cannot answer this: a
/// value like `.500000000` is representable at 10 ms granularity *and* at 1 ns, so it
/// round-trips on both and tells you nothing. Each rung is tested against a
/// second-aligned base, so a surviving offset means that step is genuinely storable.
///
/// The answer matters because change detection compares against the index rather than
/// against the destination file. On a filesystem that rounds mtime, a source/destination
/// comparison sees every file as changed and re-copies the entire drive every run.
fn probe_mtime_granularity(file: &Path) -> u64 {
    for candidate in GRANULARITY_LADDER {
        if candidate == NO_TIMESTAMPS {
            break;
        }
        if survives(file, candidate) {
            return candidate;
        }
    }
    NO_TIMESTAMPS
}

/// Can the filesystem store a timestamp exactly `offset_ns` past a whole second?
fn survives(file: &Path, offset_ns: u64) -> bool {
    let secs = PROBE_BASE_SECS + i64::try_from(offset_ns / 1_000_000_000).unwrap_or(0);
    let Ok(nanos) = u32::try_from(offset_ns % 1_000_000_000) else {
        return false;
    };
    let wanted = filetime::FileTime::from_unix_time(secs, nanos);

    if filetime::set_file_mtime(file, wanted).is_err() {
        return false;
    }
    let Ok(meta) = fs::metadata(file) else {
        return false;
    };
    // Compared as `FileTime`s, not against `secs`: on Windows `seconds()` counts from
    // 1601, so a comparison with Unix seconds never matched and NTFS was reported as
    // unable to keep modification times.
    filetime::FileTime::from_last_modification_time(&meta) == wanted
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(test, unix))]
    use std::os::unix::fs::MetadataExt;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-caps-{tag}-{}-{:?}",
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

    #[test]
    #[cfg(all(test, target_os = "macos"))]
    fn probing_apfs_reports_full_fidelity() {
        // The developer's temp dir is APFS on any modern Mac. If this ever runs on a
        // machine where it is not, the assertions below are the ones to revisit.
        let dir = TempDir::new("apfs");
        let caps = probe(&dir.0).unwrap();

        assert!(caps.xattrs, "APFS stores extended attributes");
        assert!(caps.posix_mode, "APFS stores permission bits");
        assert!(
            caps.ownership,
            "APFS stores a group that survives a read-back"
        );
        assert!(caps.symlinks);
        assert!(caps.hardlinks);
        assert_eq!(caps.mtime_granularity_ns, 1, "APFS keeps nanoseconds");
        assert_eq!(caps.fs_type, "apfs");
        assert!(!caps.requires_metadata_offload());
    }

    #[cfg(all(test, unix))]
    #[test]
    fn the_ownership_probe_actually_changes_the_group() {
        // Regression guard. The first version of this probe chown'd the file to its
        // *current* owner, which succeeds on every filesystem including ones that
        // store no ownership at all — macOS exFAT synthesises uid/gid from mount
        // options and reported `ownership: true`. A false positive here means uid/gid
        // are never offloaded to the index and the restore loses them silently.
        let groups = Current::groups();
        if groups.len() < 2 {
            // Nothing to change to; the probe correctly reports the pessimistic answer.
            return;
        }

        let dir = TempDir::new("ownership");
        let file = dir.0.join("owned.txt");
        fs::write(&file, b"x").unwrap();
        assert!(probe_ownership(&file));

        // And it leaves the group as it found it.
        let before = fs::metadata(&file).unwrap().gid();
        probe_ownership(&file);
        assert_eq!(fs::metadata(&file).unwrap().gid(), before);
    }

    #[test]
    fn the_granularity_ladder_is_ordered_and_terminated() {
        // `probe_mtime_granularity` returns the first rung that survives, so a
        // mis-ordered ladder would report a coarser granularity than the truth.
        for pair in GRANULARITY_LADDER.windows(2) {
            assert!(pair[0] < pair[1], "ladder must ascend: {pair:?}");
        }
        assert_eq!(*GRANULARITY_LADDER.last().unwrap(), NO_TIMESTAMPS);
    }

    #[test]
    fn granularity_is_measured_not_assumed() {
        // A single test value cannot answer this: .5s is representable at 10ms *and*
        // at 1ns, so it round-trips on both. The ladder tests each step against a
        // second-aligned base, which is what distinguishes them.
        let dir = TempDir::new("granularity");
        let file = dir.0.join("t.txt");
        fs::write(&file, b"x").unwrap();

        assert!(
            survives(&file, 10_000_000),
            "every local filesystem keeps 10 ms"
        );
        // 1 ns on APFS and ext4, 100 ns on NTFS.
        let granularity = probe_mtime_granularity(&file);
        assert!(matches!(granularity, 1 | 100), "{granularity}");
    }

    #[test]
    fn the_probe_leaves_nothing_behind() {
        // Two reasons this is a correctness test, not a tidiness one. An artifact left
        // in `.nodh/` is indistinguishable from a real staged write to the resume
        // logic. And a location is probed when it is *registered*, before anything
        // knows whether it will ever be a destination — so probing a folder that is
        // only ever a source must leave it byte-for-byte as it was found.
        let dir = TempDir::new("cleanup");
        probe(&dir.0).unwrap();

        let leftovers: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(std::result::Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert!(leftovers.is_empty(), "probe left {leftovers:?}");
    }

    #[test]
    fn probing_a_drive_that_already_holds_backups_keeps_its_nodh_dir() {
        // The other half of the same rule. `nodh location probe` on a live destination
        // must not take the repository's own directory with it on the way out.
        let dir = TempDir::new("existing");
        let nodh_dir = dir.0.join(".nodh");
        fs::create_dir_all(nodh_dir.join("tmp")).unwrap();
        fs::write(nodh_dir.join("location.json"), b"{}").unwrap();

        probe(&dir.0).unwrap();

        assert!(nodh_dir.join("location.json").is_file(), "manifest deleted");
        assert!(nodh_dir.join("tmp").is_dir(), "staging area deleted");
        assert!(!nodh_dir.join("probe").exists(), "probe area left behind");
    }

    #[test]
    fn probing_is_repeatable() {
        let dir = TempDir::new("repeat");
        let first = probe(&dir.0).unwrap();
        let second = probe(&dir.0).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn probing_an_unwritable_destination_fails_loudly() {
        // A file stands in for the volume root. A made-up absolute path is not safe: on
        // Windows it names a folder on the current drive, which can be created.
        let dir = TempDir::new("unwritable");
        let root = dir.0.join("not-a-folder");
        fs::write(&root, b"").unwrap();
        let err = probe(&root).unwrap_err();
        assert_eq!(err.exit_code(), 4, "{err}");
    }
}
