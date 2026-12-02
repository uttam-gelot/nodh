//! Volume facts on macOS, read from `statfs` and `diskutil`.

use crate::unix::c_path;
use std::path::{Path, PathBuf};

/// The volume `path` sits on, as a mount point — `/` or `/Volumes/MyHDD`, never an
/// arbitrary subdirectory. `None` if `statfs` fails or the mount point is not valid
/// UTF-8 (BSD mount points are ASCII in practice; a byte-for-byte `PathBuf` is not worth
/// the complexity for a value that only ever feeds a diagnostic subprocess call).
///
/// `diskutil info` only recognises an actual mount point, not a path somewhere inside
/// one: `diskutil info /Users` fails with "Could not find disk" even though `/Users`
/// resolves to a real, mounted volume, while `diskutil info /System/Volumes/Data` — the
/// same volume's mount point — works. [`is_rotational`] is the caller this exists for.
fn mount_point(path: &Path) -> Option<PathBuf> {
    let c = c_path(path).ok()?;
    // SAFETY: as in `fs_type_name` — a scalar C struct, read only after success.
    let mut buf: libc::statfs = unsafe { std::mem::zeroed() };

    // SAFETY: `c` outlives the call, and `buf` is a live `statfs` we own exclusively.
    let rc = unsafe { libc::statfs(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return None;
    }

    // `f_mntonname` is a fixed-size, NUL-padded `[c_char; 1024]`.
    let bytes: Vec<u8> = buf
        .f_mntonname
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| u8::try_from(c).unwrap_or(b'?'))
        .collect();
    String::from_utf8(bytes).map(PathBuf::from).ok()
}

/// Best-effort: whether the volume holding `path` is spinning media.
///
/// Unlike every other function in this file, this one spawns a child process
/// (`diskutil info`) rather than making a syscall — there is no `IOKit` binding here and
/// a heuristic used only to pick a default worker count does not warrant one. [`hostname`]
/// documents the real hazard that matters for a spawn in this codebase: `fork` duplicates
/// open descriptors, so a spawn while this process holds the run lock's `flock` makes that
/// lock look held to another part of the program until the child `exec`s. This function
/// does not know whether a lock is held, so the obligation is on the caller: only call it
/// before `nodh_engine::runlock::acquire`, never after.
///
/// Defaults to `true` — the lower-concurrency, safer guess — when `diskutil` is missing,
/// the path cannot be resolved to a disk, or its output doesn't contain a `Solid State`
/// line. A wrong "rotational" guess costs some throughput; a wrong "solid state" guess on
/// a real spinning disk costs seek thrashing, which is the worse of the two to get by
/// accident.
#[must_use]
pub fn is_rotational(path: &Path) -> bool {
    // `diskutil info` only answers for an actual mount point — see `mount_point`'s doc —
    // and a real destination is almost never one itself (`/Volumes/MyHDD/backups`, not
    // `/Volumes/MyHDD`). Falling back to `path` unresolved keeps this working for the
    // rare case that *is* a mount point, at the cost of certainly answering "not found"
    // for everything else, which lands on the same safe default as `diskutil` missing.
    let target = mount_point(path).unwrap_or_else(|| path.to_path_buf());
    let Ok(output) = std::process::Command::new("diskutil")
        .arg("info")
        .arg(&target)
        .output()
    else {
        return true;
    };
    !parse_solid_state(&String::from_utf8_lossy(&output.stdout)).unwrap_or(false)
}

/// Pulls the `Solid State: Yes`/`No` line out of `diskutil info` output.
///
/// `None` when the line isn't there at all — a format `diskutil` changed, or output
/// from a build that didn't run against a real disk — which [`is_rotational`] treats the
/// same as `diskutil` being absent entirely.
fn parse_solid_state(info: &str) -> Option<bool> {
    let value = info
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("Solid State:"))?
        .trim();
    match value {
        "Yes" => Some(true),
        "No" => Some(false),
        _ => None,
    }
}

/// Best-effort: the platform volume UUID for the volume holding `path`.
///
/// Read from `diskutil info -plist`'s `VolumeUUID` key. Same spawn hazard as
/// [`is_rotational`] — call only before `nodh_engine::runlock::acquire`, never after —
/// and the same mount-point resolution, for the same reason: `diskutil` only answers
/// for an actual mount point, not an arbitrary subdirectory inside one.
///
/// `None` when `diskutil` is missing, the path cannot be resolved to a disk, the
/// `-plist` output doesn't parse, or the key is absent — some virtual and network
/// mounts have no volume UUID at all. A location this can't answer for simply cannot
/// be cross-checked against a mounted volume later; it is not a reason to fail
/// anything registering or reading it.
#[must_use]
pub fn volume_uuid(path: &Path) -> Option<String> {
    let target = mount_point(path).unwrap_or_else(|| path.to_path_buf());
    let output = std::process::Command::new("diskutil")
        .arg("info")
        .arg("-plist")
        .arg(&target)
        .output()
        .ok()?;
    parse_volume_uuid(&output.stdout)
}

/// Pulls `VolumeUUID` out of `diskutil info -plist` output.
///
/// `None` on anything that isn't a well-formed plist dictionary containing a string
/// `VolumeUUID` — a hand-rolled line match, the way [`parse_solid_state`] gets away
/// with one for `Solid State: Yes/No`, doesn't generalise to a real plist document.
fn parse_volume_uuid(plist_bytes: &[u8]) -> Option<String> {
    let value: plist::Value = plist::from_bytes(plist_bytes).ok()?;
    value
        .as_dictionary()?
        .get("VolumeUUID")?
        .as_string()
        .map(str::to_owned)
}

/// Best-effort: whether the volume holding `path` is an internal disk rather than a
/// removable or externally-attached one.
///
/// Read from `diskutil info -plist`'s `Internal` key. Same spawn hazard and mount-point
/// resolution as [`volume_uuid`] — call only before `nodh_engine::runlock::acquire`, never
/// after.
///
/// `None` when `diskutil` is missing, the path cannot be resolved to a disk, the
/// `-plist` output doesn't parse, or the key is absent. Distinct from `Some(false)`: a
/// caller filtering a device list to "not the internal boot disk" should keep, not
/// drop, an entry this can't answer for — the alternative is a device silently
/// vanishing from the list because `diskutil` had a bad day.
#[must_use]
pub fn is_internal(path: &Path) -> Option<bool> {
    let target = mount_point(path).unwrap_or_else(|| path.to_path_buf());
    let output = std::process::Command::new("diskutil")
        .arg("info")
        .arg("-plist")
        .arg(&target)
        .output()
        .ok()?;
    parse_internal(&output.stdout)
}

/// Pulls the `Internal` boolean out of `diskutil info -plist` output.
fn parse_internal(plist_bytes: &[u8]) -> Option<bool> {
    let value: plist::Value = plist::from_bytes(plist_bytes).ok()?;
    value.as_dictionary()?.get("Internal")?.as_boolean()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_root_volumes_mount_point_is_itself() {
        // `/` is its own mount point on every macOS install, and the one path this can
        // assert about without depending on how the test machine's other volumes are
        // laid out.
        assert_eq!(mount_point(Path::new("/")), Some(PathBuf::from("/")));
    }

    #[test]
    fn a_subdirectory_resolves_to_the_same_device_as_the_mount_point_it_names() {
        // The bug `is_rotational` exists to route around: `diskutil info` only answers
        // for a real mount point, and almost no real destination path is one. What has
        // to hold is that the mount point this returns names the same volume the
        // original path is on — checked by device id rather than path nesting, because
        // macOS's synthetic firmlinks (`/private/var/...` onto `/System/Volumes/Data`)
        // do not make the mount point a textual ancestor of every path it serves.
        use std::os::unix::fs::MetadataExt;
        let dir = std::env::temp_dir();
        let resolved = mount_point(&dir).expect("statfs should answer for an existing dir");
        assert_eq!(
            fs::metadata(&dir).unwrap().dev(),
            fs::metadata(&resolved).unwrap().dev(),
            "{resolved:?} is not on the same device as {dir:?}"
        );
    }

    #[test]
    fn solid_state_yes_parses_as_not_rotational() {
        let sample = "   Device Node:               /dev/disk3s1\n   Solid State:              Yes\n   Volume Name:              Macintosh HD\n";
        assert_eq!(parse_solid_state(sample), Some(true));
    }

    #[test]
    fn solid_state_no_parses_as_rotational() {
        let sample =
            "   Device Node:               /dev/disk4s2\n   Solid State:              No\n";
        assert_eq!(parse_solid_state(sample), Some(false));
    }

    #[test]
    fn a_missing_solid_state_line_parses_as_unknown() {
        let sample =
            "   Device Node:               /dev/disk4s2\n   Volume Name:              MyHDD\n";
        assert_eq!(parse_solid_state(sample), None);
    }

    #[test]
    fn is_rotational_defaults_true_when_diskutil_cannot_answer_for_a_bogus_path() {
        // Not a real disk path; diskutil either errors or prints nothing useful. Either
        // way the safer, lower-concurrency default must win.
        assert!(is_rotational(Path::new("/definitely/not/a/disk")));
    }

    #[test]
    fn volume_uuid_on_a_bogus_path_is_none() {
        // Same reasoning as the rotational default above: diskutil has nothing to say
        // about a path that isn't a disk, and there is no lower-concurrency-style
        // fallback for an identity — either it's known, or the cross-check is skipped.
        assert!(volume_uuid(Path::new("/definitely/not/a/disk")).is_none());
    }

    #[test]
    fn parse_volume_uuid_reads_a_real_plist() {
        let sample = br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>DeviceIdentifier</key>
	<string>disk4s2</string>
	<key>VolumeName</key>
	<string>MyHDD</string>
	<key>VolumeUUID</key>
	<string>1A2B3C4D-5E6F-7890-ABCD-EF1234567890</string>
</dict>
</plist>
"#;
        assert_eq!(
            parse_volume_uuid(sample),
            Some("1A2B3C4D-5E6F-7890-ABCD-EF1234567890".to_owned())
        );
    }

    #[test]
    fn parse_volume_uuid_on_garbage_bytes_is_none() {
        assert_eq!(parse_volume_uuid(b"not a plist at all"), None);
    }

    #[test]
    fn parse_volume_uuid_missing_key_is_none() {
        let sample = br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>VolumeName</key>
	<string>MyHDD</string>
</dict>
</plist>
"#;
        assert_eq!(parse_volume_uuid(sample), None);
    }
}
