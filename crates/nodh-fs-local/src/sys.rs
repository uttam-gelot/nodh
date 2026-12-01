//! The only module in the workspace that contains `unsafe`.
//!
//! Every other crate carries `#![forbid(unsafe_code)]`. The syscalls `nodh` needs are
//! not exposed by `std`: `statfs(2)` reports the filesystem type, `lstat(2)` reports
//! `st_flags` and `st_birthtime`, and neither has a safe wrapper in the standard
//! library. Confining them here means the audit surface for memory safety is one
//! file, not a codebase.
//!
//! Each `unsafe` block below states the invariant that makes it sound.

use nodh_core::{NodhError, Result};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Converts a path to a NUL-terminated C string for a syscall.
///
/// Fails rather than truncating if the path contains an interior NUL — a path that
/// cannot be represented is a path the syscall would silently apply to the *wrong*
/// file.
fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| NodhError::Validation {
        message: format!("path contains an interior NUL byte: {}", path.display()),
    })
}

/// Reads the filesystem type name for `path` — `"apfs"`, `"exfat"`, `"hfs"`, `"smbfs"`.
///
/// This is the first thing `nodh init` learns about a destination, and it is what makes
/// the capability report say "exFAT" rather than "some filesystem".
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `statfs` fails, typically because the path does
/// not exist or the volume was unmounted between the check and the call.
pub fn fs_type_name(path: &Path) -> Result<String> {
    let c = c_path(path)?;
    // SAFETY: `statfs` is a plain C struct of scalars and fixed-size arrays, so an
    // all-zero bit pattern is a valid (if meaningless) value; we only read it after
    // the call reports success.
    let mut buf: libc::statfs = unsafe { std::mem::zeroed() };

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, and `buf`
    // is a live, correctly-aligned `statfs` we own exclusively. `statfs` writes only
    // within it.
    let rc = unsafe { libc::statfs(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }

    // `f_fstypename` is a fixed-size, NUL-padded `[c_char; MFSTYPENAMELEN]`.
    let bytes: Vec<u8> = buf
        .f_fstypename
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| u8::try_from(c).unwrap_or(b'?'))
        .collect();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Capacity and free space for the filesystem containing `path`, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// Total size of the filesystem.
    pub capacity: u64,
    /// Space available to this (non-superuser) process — `f_bavail`, not `f_bfree`,
    /// since `f_bfree` includes space reserved for root and would overstate what a
    /// backup running as the logged-in user can actually write.
    pub free: u64,
}

/// Reads capacity and free space for the filesystem containing `path`.
///
/// `None` if `statfs` fails — typically the path does not exist or the volume was
/// unmounted between the check and the call. Best-effort, the way [`volume_uuid`] is:
/// a device listing that can't answer this for one volume should still show the rest.
#[must_use]
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    let c = c_path(path).ok()?;
    // SAFETY: as in `fs_type_name` — a scalar C struct, read only after success.
    let mut buf: libc::statfs = unsafe { std::mem::zeroed() };

    // SAFETY: `c` outlives the call, and `buf` is a live `statfs` we own exclusively.
    let rc = unsafe { libc::statfs(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return None;
    }

    let bsize = u64::from(buf.f_bsize);
    Some(DiskSpace {
        capacity: buf.f_blocks.saturating_mul(bsize),
        free: buf.f_bavail.saturating_mul(bsize),
    })
}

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

/// `lstat(2)` results that `std::fs::Metadata` does not expose.
///
/// `std` gives size, mode, uid, gid, timestamps and inode, but not the BSD flags and
/// not a reliable birthtime. Both matter: `UF_HIDDEN` and `UF_IMMUTABLE` are real
/// user-visible state, and `chflags uchg` on a restored file has to come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtraStat {
    /// `st_flags` — the BSD flags.
    pub bsd_flags: u32,
    /// `st_birthtime` in nanoseconds, when the filesystem records one.
    pub btime_ns: Option<i128>,
}

/// Reads the metadata `std` leaves out, without following symlinks.
///
/// `lstat` rather than `stat`: a symlink is backed up as a link, so its own flags and
/// birthtime are what belong in the index, not its target's.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if `lstat` fails.
pub fn extra_stat(path: &Path) -> Result<ExtraStat> {
    let c = c_path(path)?;
    // SAFETY: as above — `stat` is a scalar C struct, read only after success.
    let mut buf: libc::stat = unsafe { std::mem::zeroed() };

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, and `buf`
    // is a live `stat` we own exclusively.
    let rc = unsafe { libc::lstat(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return Err(NodhError::source_io(path, std::io::Error::last_os_error()));
    }

    let btime_ns = birthtime_ns(&buf);
    Ok(ExtraStat {
        bsd_flags: buf.st_flags,
        btime_ns,
    })
}

/// The groups this process belongs to, from `getgroups(2)`.
///
/// Used by the capability probe: proving a filesystem *stores* ownership requires
/// changing it to something different and reading it back, and a non-root process can
/// only legally change a file's group, and only to a group it is a member of.
///
/// Returns an empty vector rather than failing — a probe with nothing to test with
/// reports "not supported", which is the safe direction to be wrong in.
#[must_use]
pub fn groups() -> Vec<u32> {
    // SAFETY: passing a null buffer with size 0 is the documented way to ask how many
    // groups there are; it writes nothing.
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };

    let Ok(capacity) = libc::c_int::try_from(count) else {
        return Vec::new();
    };

    let mut buf: Vec<libc::gid_t> = vec![0; count];
    // SAFETY: `buf` has exactly `capacity` elements and `capacity` is what the call
    // above reported, so `getgroups` writes within bounds. A racing setgroups could
    // shrink the list, which returns a smaller count and leaves the tail at its
    // initialised zero — never uninitialised memory.
    let written = unsafe { libc::getgroups(capacity, buf.as_mut_ptr()) };
    match usize::try_from(written) {
        Ok(n) => {
            buf.truncate(n);
            buf
        }
        Err(_) => Vec::new(),
    }
}

/// This machine's hostname, from `gethostname(3)`.
///
/// A syscall rather than shelling out to `hostname(1)`, which is what this replaced.
/// Spawning a child process is `fork`, and a `fork` duplicates every open descriptor —
/// including any `flock` this process is holding, which then stays held until the child
/// reaches `exec`. That window is short, but it is long enough to make a run lock
/// released by one part of the program look held to another. Not spawning is the fix.
///
/// Returns `None` rather than failing: not knowing which machine wrote a backup is not
/// a reason to refuse to write one.
#[must_use]
pub fn hostname() -> Option<String> {
    // `_POSIX_HOST_NAME_MAX` is 255; the extra byte is for the terminator.
    let mut buf = vec![0_u8; 256];

    // SAFETY: `buf` is a live allocation of exactly `buf.len()` bytes that we own
    // exclusively, and `gethostname` writes at most that many into it.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast::<libc::c_char>(), buf.len()) };
    if rc != 0 {
        return None;
    }

    // Truncation is not reported by a short name, so treat the buffer as NUL-padded and
    // stop at the first terminator, exactly as `f_fstypename` is handled above.
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let name = String::from_utf8_lossy(&buf[..end]).trim().to_owned();
    if name.is_empty() { None } else { Some(name) }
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

/// Moves a file into its volume's Trash, so `--delete-source=trash` can be recovered
/// from rather than gone for good.
///
/// macOS Trash is per-volume, not one folder: the boot volume uses `~/.Trash`, and
/// every other mounted volume has its own hidden `.Trashes/<uid>` directory. A source
/// is routinely on a volume other than the boot drive — an SD card, an external
/// drive — so a hand-rolled `rename` into `~/.Trash` would either fail with `EXDEV`
/// or, worse, silently land the wrong Trash for whichever volume the file actually
/// came from. The `trash` crate calls the real platform API, which already knows this.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if the move fails — including "already gone", which the
/// caller is expected to have ruled out before calling this, since [`NodhError::Source`]
/// is otherwise read as "could not be read", not "could not be removed".
pub fn move_to_trash(path: &Path) -> Result<()> {
    trash::delete(path).map_err(|e| NodhError::delete_source_io(path, std::io::Error::other(e)))
}

/// Takes an exclusive advisory lock on an open file, without waiting.
///
/// `Ok(false)` means another process holds it — a normal outcome, not an error, and the
/// caller turns it into [`NodhError::FlowBusy`].
///
/// There is deliberately no unlock wrapper. `flock(2)` is released when the last
/// descriptor for the open file is closed, which the kernel does whether the process
/// exits cleanly, is `SIGKILL`ed, or has the volume yanked out from under it. Tying the
/// lock's lifetime to a [`File`] therefore makes a stale lock impossible, and removes
/// any need for pid-liveness checks or a `--force-unlock` escape hatch.
///
/// Advisory, not mandatory: it constrains other `nodh` processes, not `rm`.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `flock` fails for a reason other than the lock
/// being held — a filesystem that does not implement locking, most likely. `path` is
/// carried only so that error can name the file.
pub fn try_lock_exclusive(file: &std::fs::File, path: &Path) -> Result<bool> {
    use std::os::fd::AsRawFd;

    // SAFETY: `file` is a live open file we hold a borrow of, so its descriptor is
    // valid for the duration of the call. `flock` touches no memory.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        return Ok(true);
    }

    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Ok(false);
    }
    Err(NodhError::destination_io(path, err))
}

/// Mask of the BSD flags an ordinary user is allowed to set.
///
/// `UF_SETTABLE` from `sys/stat.h`. The `SF_*` half above it needs root, so copying a
/// source file's full `st_flags` onto a destination fails with `EPERM` for anything
/// carrying one — see [`lchflags`], which retries with this mask rather than giving up
/// on the user-settable flags because a super-user one was also present.
const UF_SETTABLE: u32 = 0x0000_ffff;

// `lchflags` is in libSystem but not in the `libc` crate. It is the no-follow variant
// of `chflags`, which matters because a symlink can carry `UF_HIDDEN` of its own.
unsafe extern "C" {
    fn lchflags(path: *const libc::c_char, flags: libc::c_uint) -> libc::c_int;
}

/// `CLONE_NOFOLLOW` from `sys/clonefile.h`, which the `libc` crate does not re-export.
///
/// A symlink is backed up as a link, so cloning one must clone the link and not reach
/// through to whatever it points at — the same reason everything else here uses `lstat`
/// and the `_link_np` ACL calls.
const CLONE_NOFOLLOW: u32 = 0x0001;

/// `CLONE_NOOWNERCOPY`, likewise.
///
/// Without it a clone tries to reproduce the source's uid and gid, and a non-root process
/// cloning a file it can read but does not own gets `EPERM`. The engine applies ownership
/// itself, through [`set_owner`], only when the destination's capabilities say it sticks —
/// so having `clonefile` attempt it as well can only turn a working copy into a failure.
const CLONE_NOOWNERCOPY: u32 = 0x0002;

/// Publishes `dst` as a copy-on-write clone of `src`, or reports that it cannot.
///
/// On a single APFS volume this shares extents instead of copying bytes: the call is
/// effectively free and the destination costs no additional space until one side is
/// written to. It is the reason a backup into a folder on the same disk should not take
/// as long as one onto an external drive.
///
/// **Any** failure is `Ok(false)`, not an error. A clone is an optimisation, and the
/// caller's answer to "it did not work" is always the same: copy the bytes instead. Making
/// it an error would be worse than useless, because this call cannot tell which side is at
/// fault — `EACCES` here means the *source* could not be read, and reporting that as a
/// destination failure sends the operator to check the wrong drive. The copy path tries
/// the same two files and produces an error that names the right one.
///
/// The reasons this returns `false` in practice: a different volume (`EXDEV`), a
/// filesystem without copy-on-write (`ENOTSUP`), something that is not a regular file
/// (`EINVAL`), an unreadable source (`EACCES`), a full disk (`ENOSPC`).
///
/// `dst` must not already exist: `clonefile` refuses to replace anything, which is exactly
/// the property a staging slot already has.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] only if a path contains an interior NUL, which is a
/// path no syscall can be given safely.
pub fn clone_file(src: &Path, dst: &Path) -> Result<bool> {
    let from = c_path(src)?;
    let to = c_path(dst)?;

    // SAFETY: both are valid NUL-terminated strings that outlive the call, and
    // `clonefile` writes nothing through either pointer.
    let rc = unsafe {
        libc::clonefile(
            from.as_ptr(),
            to.as_ptr(),
            CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
        )
    };
    Ok(rc == 0)
}

/// Sets ownership without following symlinks.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the filesystem refuses the change — which is the
/// ordinary outcome on exFAT, and is handled by offloading rather than by failing the
/// file.
pub fn set_owner(path: &Path, uid: u32, gid: u32) -> Result<()> {
    let c = c_path(path)?;
    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, and `lchown`
    // writes nothing through it.
    let rc = unsafe { libc::lchown(c.as_ptr(), uid, gid) };
    if rc != 0 {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }
    Ok(())
}

/// Sets the BSD flags without following symlinks.
///
/// A source file carrying an `SF_*` flag cannot have it reproduced by a non-root
/// process, so a rejected write is retried with only the user-settable bits. Losing
/// `SF_ARCHIVED` while keeping `UF_HIDDEN` is a better outcome than losing both.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if even the user-settable bits are refused.
pub fn set_flags(path: &Path, flags: u32) -> Result<()> {
    let c = c_path(path)?;

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call.
    if unsafe { lchflags(c.as_ptr(), flags) } == 0 {
        return Ok(());
    }

    let user_only = flags & UF_SETTABLE;
    if user_only != flags {
        // SAFETY: as above.
        if unsafe { lchflags(c.as_ptr(), user_only) } == 0 {
            return Ok(());
        }
    }

    Err(NodhError::destination_io(
        path,
        std::io::Error::last_os_error(),
    ))
}

/// Which timestamps a [`set_times`] call managed to store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimesApplied {
    /// The modification and access times were stored.
    pub modified: bool,
    /// The birthtime was stored, or there was none to store.
    pub created: bool,
}

impl TimesApplied {
    /// Whether every requested timestamp went in.
    #[must_use]
    pub fn is_complete(self) -> bool {
        self.modified && self.created
    }
}

/// Applies an entry's timestamps without following symlinks.
///
/// Two calls rather than one, because no single syscall does both: `utimensat` sets
/// mtime and atime with nanosecond precision but has no concept of a birthtime, and
/// `setattrlist` with `ATTR_CMN_CRTIME` is the only way to set one. The birthtime goes
/// first — it is the one an already-set mtime does not disturb.
///
/// Neither failure is an error. exFAT stores no birthtime at all and rounds mtime to
/// 10 ms; that is a property of the volume, reported back for the caller to record as
/// an offload, not a reason to fail the file.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the path contains an interior NUL.
pub fn set_times(
    path: &Path,
    mtime_ns: i128,
    atime_ns: i128,
    btime_ns: Option<i128>,
) -> Result<TimesApplied> {
    let c = c_path(path)?;

    let created = match btime_ns {
        None => true,
        Some(ns) => {
            let mut list: libc::attrlist = libc::attrlist {
                bitmapcount: libc::ATTR_BIT_MAP_COUNT,
                reserved: 0,
                commonattr: libc::ATTR_CMN_CRTIME,
                volattr: 0,
                dirattr: 0,
                fileattr: 0,
                forkattr: 0,
            };
            let mut ts = to_timespec(ns);

            // SAFETY: `c` outlives the call; `list` describes exactly one attribute and
            // `ts` is a live `timespec` of exactly the size passed, which is the buffer
            // contract `setattrlist` documents for `ATTR_CMN_CRTIME`.
            let rc = unsafe {
                libc::setattrlist(
                    c.as_ptr(),
                    std::ptr::from_mut(&mut list).cast(),
                    std::ptr::from_mut(&mut ts).cast(),
                    std::mem::size_of::<libc::timespec>(),
                    libc::FSOPT_NOFOLLOW,
                )
            };
            rc == 0
        }
    };

    // Order is [atime, mtime], as `utimensat` specifies.
    let times = [to_timespec(atime_ns), to_timespec(mtime_ns)];
    // SAFETY: `c` outlives the call and `times` is a live two-element array, which is
    // what `utimensat` reads.
    let rc = unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            c.as_ptr(),
            times.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };

    Ok(TimesApplied {
        modified: rc == 0,
        created,
    })
}

/// Splits nanoseconds since the epoch into a `timespec`.
///
/// Saturates rather than failing: one file with an absurd timestamp should not abort a
/// backup of a million others. `div_euclid`/`rem_euclid` rather than `/` and `%` so a
/// pre-epoch timestamp yields a non-negative nanosecond part, which is what `timespec`
/// requires.
fn to_timespec(ns: i128) -> libc::timespec {
    let secs = i64::try_from(ns.div_euclid(1_000_000_000)).unwrap_or(if ns.is_negative() {
        i64::MIN
    } else {
        i64::MAX
    });
    let nanos = i64::try_from(ns.rem_euclid(1_000_000_000)).unwrap_or(0);
    libc::timespec {
        tv_sec: secs,
        tv_nsec: nanos,
    }
}

/// `acl_type_t` for the ACLs macOS actually implements.
///
/// There are no POSIX draft ACLs on macOS — the model is NFSv4-style and this is the
/// only type worth asking a file for.
const ACL_TYPE_EXTENDED: libc::c_uint = 0x0000_0100;

// The macOS ACL API lives in libSystem and has no bindings in the `libc` crate, so the
// four calls `nodh` needs are declared here.
//
// The `_link_np` variants act on a symlink itself rather than on its target, for the
// same reason `extra_stat` uses `lstat`: a symlink is backed up as a link, so its own
// ACL is the one that belongs in the index.
unsafe extern "C" {
    fn acl_get_link_np(path: *const libc::c_char, acl_type: libc::c_uint) -> *mut libc::c_void;
    fn acl_set_link_np(
        path: *const libc::c_char,
        acl_type: libc::c_uint,
        acl: *mut libc::c_void,
    ) -> libc::c_int;
    fn acl_init(count: libc::c_int) -> *mut libc::c_void;
    fn acl_from_text(text: *const libc::c_char) -> *mut libc::c_void;
    fn acl_to_text(acl: *mut libc::c_void, len: *mut libc::ssize_t) -> *mut libc::c_char;
    fn acl_free(obj: *mut libc::c_void) -> libc::c_int;
}

/// Reads an entry's own ACL in textual form, or `None` if it has none.
///
/// A filesystem that cannot store ACLs, and a file that simply has none, both come back
/// as `None`: `acl_get_link_np` returns NULL for both, and the difference is not one a
/// backup can act on. Failing here instead would make every file on exFAT unbackable.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the path contains an interior NUL. Reading itself
/// does not fail.
pub fn read_acl(path: &Path) -> Result<Option<String>> {
    let c = c_path(path)?;

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call. The returned
    // `acl_t` is either NULL or an allocation this function owns and frees below.
    let acl = unsafe { acl_get_link_np(c.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        return Ok(None);
    }

    // SAFETY: `acl` is the live, non-NULL handle from the call above. `acl_to_text`
    // reads it and returns either NULL or a NUL-terminated string this function owns.
    let text_ptr = unsafe { acl_to_text(acl, std::ptr::null_mut()) };

    let text = if text_ptr.is_null() {
        None
    } else {
        // SAFETY: a non-NULL `acl_to_text` result is a NUL-terminated C string that
        // stays valid until it is freed, which happens on the next line.
        let owned = unsafe { std::ffi::CStr::from_ptr(text_ptr) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: `acl(3)` specifies `acl_free` as the deallocator for an `acl_to_text`
        // result, and this is the only free of this pointer.
        unsafe { acl_free(text_ptr.cast()) };
        Some(owned)
    };

    // SAFETY: `acl` is still live and exclusively owned here; this is its only free.
    unsafe { acl_free(acl) };

    // An ACL that renders as nothing is no ACL, and storing `Some("")` would make
    // `meta_differs_from` report a change on every run.
    Ok(text.filter(|t| !t.trim().is_empty()))
}

/// Applies a textual ACL, replacing whatever the entry currently has.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `text` is not a parseable ACL, and
/// [`NodhError::Destination`] if the filesystem refuses to store it — which is the
/// ordinary outcome on exFAT and is handled by offloading, not by failing the file.
pub fn write_acl(path: &Path, text: &str) -> Result<()> {
    let c = c_path(path)?;
    let c_text = CString::new(text).map_err(|_| NodhError::Validation {
        message: "ACL text contains an interior NUL byte".to_owned(),
    })?;

    // SAFETY: `c_text` is a valid NUL-terminated string that outlives the call. The
    // result is either NULL or an allocation this function owns and frees below.
    let acl = unsafe { acl_from_text(c_text.as_ptr()) };
    if acl.is_null() {
        return Err(NodhError::Validation {
            message: format!("could not parse the stored ACL for {}", path.display()),
        });
    }

    // SAFETY: `c` and `acl` are both live and valid for the duration of the call.
    let rc = unsafe { acl_set_link_np(c.as_ptr(), ACL_TYPE_EXTENDED, acl) };
    // Captured before `acl_free`, which may itself set errno.
    let err = std::io::Error::last_os_error();

    // SAFETY: `acl` is the live handle from `acl_from_text`; this is its only free.
    unsafe { acl_free(acl) };

    if rc != 0 {
        return Err(NodhError::destination_io(path, err));
    }
    Ok(())
}

/// Removes an entry's ACL by setting an empty one.
///
/// Needed because reapplying metadata has to be able to take an ACL *away*: a
/// destination file that carries an ACL its source no longer has is not a mirror.
///
/// There is no `acl_delete_link_np` on macOS — `sys/acl.h` declares
/// `acl_delete_def_file` and marks it "not supported", and nothing else deletes an
/// extended ACL. Setting a zero-entry ACL is how it is actually done.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the path contains an interior NUL, and
/// [`NodhError::Destination`] if the filesystem refuses the write. A filesystem with no
/// ACLs at all accepts this as a no-op.
pub fn clear_acl(path: &Path) -> Result<()> {
    let c = c_path(path)?;

    // SAFETY: `acl_init` allocates a zero-entry ACL this function owns and frees below,
    // or returns NULL if it cannot.
    let empty = unsafe { acl_init(0) };
    if empty.is_null() {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }

    // SAFETY: `c` and `empty` are both live and valid for the duration of the call.
    let rc = unsafe { acl_set_link_np(c.as_ptr(), ACL_TYPE_EXTENDED, empty) };
    // Captured before `acl_free`, which may itself set errno.
    let err = std::io::Error::last_os_error();

    // SAFETY: `empty` is the live handle from `acl_init`; this is its only free.
    unsafe { acl_free(empty) };

    if rc != 0 {
        return Err(NodhError::destination_io(path, err));
    }
    Ok(())
}

/// Extracts `st_birthtime` as nanoseconds, or `None` where the filesystem has none.
///
/// exFAT reports zero here rather than an error, which is indistinguishable from "the
/// epoch" — so zero is treated as absent. A file genuinely created at midnight on
/// 1 January 1970 is not a case worth preserving over the exFAT one.
fn birthtime_ns(st: &libc::stat) -> Option<i128> {
    let secs = i128::from(st.st_birthtime);
    let nsecs = i128::from(st.st_birthtime_nsec);
    if secs <= 0 && nsecs == 0 {
        None
    } else {
        Some(secs * 1_000_000_000 + nsecs)
    }
}

/// Makes `file`'s data and metadata reach the drive, in order, without waiting for the
/// drive to flush its cache: `fcntl(F_BARRIERFSYNC)` on macOS.
///
/// On macOS `File::sync_all` is `F_FULLFSYNC`, which empties the whole drive cache and
/// costs about 7 ms on an internal SSD (more on a USB disk). Paid per file, that was
/// most of a small-file backup. A barrier keeps the write order instead, and
/// [`full_sync`] runs once per index batch, before the batch commits, so the index never
/// records a copy that a full flush has not covered.
///
/// # Errors
///
/// Returns the OS error if the call fails.
#[cfg(target_os = "macos")]
pub fn barrier_sync(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: `fcntl` with `F_BARRIERFSYNC` takes no pointer argument and only reads
    // the descriptor, which `file` keeps open for the duration of the call.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Elsewhere `fsync` already flushes the drive, so it is the per-file call.
///
/// # Errors
///
/// Returns the OS error if the call fails.
#[cfg(not(target_os = "macos"))]
pub fn barrier_sync(file: &std::fs::File) -> std::io::Result<()> {
    file.sync_all()
}

/// Empties the drive cache of the volume that holds `path`: `fcntl(F_FULLFSYNC)` on an
/// open descriptor for `path`.
///
/// The flush is per device, not per file, so one call covers every earlier
/// [`barrier_sync`] on the same volume.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `path` cannot be opened or the flush fails.
#[cfg(target_os = "macos")]
pub fn full_sync(path: &Path) -> Result<()> {
    use std::os::fd::AsRawFd;
    let dir = std::fs::File::open(path).map_err(|e| NodhError::destination_io(path, e))?;
    // SAFETY: as in `barrier_sync`.
    if unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_FULLFSYNC) } == -1 {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }
    Ok(())
}

/// Elsewhere each file was already `fsync`ed, so there is nothing left to flush.
///
/// # Errors
///
/// Never fails.
#[cfg(not(target_os = "macos"))]
pub fn full_sync(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_temp_dir_reports_a_filesystem_type() {
        let fs_type = fs_type_name(&std::env::temp_dir()).unwrap();
        assert!(!fs_type.is_empty(), "statfs returned an empty type name");
        // On a modern Mac /tmp is APFS; on CI it may differ, so only assert shape.
        assert!(
            fs_type.chars().all(|c| c.is_ascii_alphanumeric()),
            "got {fs_type:?}"
        );
    }

    #[test]
    fn statfs_on_a_missing_path_is_a_destination_error() {
        let err = fs_type_name(Path::new("/definitely/not/here")).unwrap_err();
        assert_eq!(err.exit_code(), 4, "{err}");
    }

    #[test]
    fn the_hostname_comes_back_without_a_subprocess() {
        let name = hostname().expect("gethostname should answer");
        assert!(!name.is_empty());
        assert!(!name.contains('\0'), "the NUL padding leaked into {name:?}");
        assert_eq!(
            name.trim(),
            name,
            "trailing whitespace leaked into {name:?}"
        );
    }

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

    /// Retries a lock briefly, the way `nodh_engine::runlock` does.
    ///
    /// `fork` duplicates every open descriptor, and a `flock` lives on the description
    /// rather than the descriptor — so a child spawned by *another* test in this process
    /// keeps this test's lock held until it `exec`s, no matter that the parent closed its
    /// copy. The window is under a millisecond; five attempts over 100ms clears it while
    /// still failing loudly if the lock is genuinely stuck.
    fn relocks_within(file: &fs::File, path: &std::path::Path) -> bool {
        for attempt in 0..5 {
            if try_lock_exclusive(file, path).unwrap() {
                return true;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        false
    }

    #[test]
    fn a_second_lock_on_one_file_is_refused_and_released_on_close() {
        // Two descriptors, one file — the same thing two `nodh` processes see. The second
        // must be told no, and closing the first must let it through, because that is
        // the whole reason there is no stale-lock handling anywhere in the codebase.
        let path = std::env::temp_dir().join(format!("nodh-sys-lock-{}", std::process::id()));
        fs::write(&path, b"").unwrap();

        let first = fs::File::open(&path).unwrap();
        assert!(try_lock_exclusive(&first, &path).unwrap());

        let second = fs::File::open(&path).unwrap();
        assert!(
            !try_lock_exclusive(&second, &path).unwrap(),
            "a held lock must be reported as held, not taken twice"
        );

        drop(first);
        assert!(
            relocks_within(&second, &path),
            "closing the holder must release the lock"
        );

        drop(second);
        fs::remove_file(&path).ok();
    }

    #[test]
    fn extra_stat_reads_flags_and_birthtime() {
        let path = std::env::temp_dir().join(format!("nodh-sys-{}.txt", std::process::id()));
        fs::write(&path, b"x").unwrap();
        let extra = extra_stat(&path).unwrap();
        assert_eq!(
            extra.bsd_flags, 0,
            "a freshly written file has no BSD flags set"
        );
        assert!(extra.btime_ns.is_some(), "APFS records a birthtime");
        fs::remove_file(&path).ok();
    }

    #[test]
    fn extra_stat_does_not_follow_symlinks() {
        let dir = std::env::temp_dir().join(format!("nodh-sys-link-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let link = dir.join("dangling");
        fs::remove_file(&link).ok();
        std::os::unix::fs::symlink("/nonexistent/target", &link).unwrap();

        // `stat` would fail here because the target is missing; `lstat` succeeds.
        assert!(extra_stat(&link).is_ok(), "extra_stat must lstat, not stat");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn timestamps_convert_without_panicking_at_the_extremes() {
        assert_eq!(to_timespec(0).tv_sec, 0);
        assert_eq!(to_timespec(1_500_000_000).tv_nsec, 500_000_000);
        // Euclidean, so a pre-epoch value still yields a non-negative nanosecond part,
        // which is what `timespec` requires.
        assert_eq!(to_timespec(-1).tv_sec, -1);
        assert_eq!(to_timespec(-1).tv_nsec, 999_999_999);
        // Absurd values saturate rather than aborting a million-file run.
        let _ = to_timespec(i128::MAX);
        let _ = to_timespec(i128::MIN);
    }

    #[test]
    fn setting_times_preserves_nanoseconds_and_the_birthtime() {
        use std::os::unix::fs::MetadataExt;
        let dir = std::env::temp_dir().join(format!("nodh-sys-times-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        fs::write(&path, b"x").unwrap();

        let mtime = 1_786_106_096_123_456_789_i128;
        let btime = 1_600_000_000_987_654_321_i128;
        let applied = set_times(&path, mtime, mtime, Some(btime)).unwrap();
        assert!(applied.modified, "utimensat refused the modification time");

        let md = fs::symlink_metadata(&path).unwrap();
        assert_eq!(md.mtime(), 1_786_106_096);
        assert_eq!(
            md.mtime_nsec(),
            123_456_789,
            "nanoseconds were lost; APFS stores them"
        );
        if applied.created {
            assert_eq!(extra_stat(&path).unwrap().btime_ns, Some(btime));
        }

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_super_user_flag_does_not_cost_the_user_settable_ones() {
        // A source file carrying SF_ARCHIVED cannot have it reproduced without root.
        // Giving up entirely would also drop UF_HIDDEN, which is reproducible.
        const UF_HIDDEN: u32 = 0x0000_8000;
        const SF_ARCHIVED: u32 = 0x0001_0000;

        let dir = std::env::temp_dir().join(format!("nodh-sys-flags-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        fs::write(&path, b"x").unwrap();

        set_flags(&path, UF_HIDDEN | SF_ARCHIVED).unwrap();

        let stored = extra_stat(&path).unwrap().bsd_flags;
        assert_eq!(stored & UF_HIDDEN, UF_HIDDEN, "got {stored:#x}");

        // Clear it again so the temp dir can be removed.
        set_flags(&path, 0).ok();
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_acl_round_trips_through_text() {
        // The ACL is set with `chmod +a` rather than a hand-written string because the
        // text `acl_from_text` accepts is not the text `ls -le` prints: it carries the
        // principal's GUID, as in
        // `group:ABCDEFAB-CDEF-ABCD-EFAB-CDEF0000000C:everyone:12:deny:delete`.
        // What matters for a backup is that whatever `acl_to_text` produces can be fed
        // straight back to `acl_from_text`, which is what this asserts.
        let dir = std::env::temp_dir().join(format!("nodh-sys-acl-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        fs::write(&path, b"x").unwrap();

        assert_eq!(read_acl(&path).unwrap(), None, "a fresh file has no ACL");

        let ok = std::process::Command::new("chmod")
            .arg("+a")
            .arg("everyone deny delete")
            .arg(&path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "chmod +a failed, so there is nothing to round-trip");

        let text = read_acl(&path).unwrap().expect("ACL was not read back");
        assert!(text.contains("everyone"), "{text}");
        assert!(text.contains("deny"), "{text}");

        clear_acl(&path).unwrap();
        assert_eq!(
            read_acl(&path).unwrap(),
            None,
            "clear_acl left an ACL behind"
        );

        // Reapplying exactly what was read is the restore path, and it must be accepted.
        write_acl(&path, &text).unwrap();
        assert_eq!(read_acl(&path).unwrap().as_deref(), Some(text.as_str()));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unparseable_acl_is_a_validation_error_not_a_crash() {
        let path = std::env::temp_dir().join(format!("nodh-sys-badacl-{}.txt", std::process::id()));
        fs::write(&path, b"x").unwrap();
        let err = write_acl(&path, "this is not an ACL").unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
        fs::remove_file(&path).ok();
    }

    #[test]
    fn reading_an_acl_from_a_missing_path_is_none_not_an_error() {
        // A filesystem with no ACL support and a file that has none are both NULL from
        // `acl_get_link_np`, and neither is a reason to fail a backup.
        assert_eq!(read_acl(Path::new("/definitely/not/here")).unwrap(), None);
    }

    #[test]
    fn an_interior_nul_is_rejected_not_truncated() {
        use std::ffi::OsStr;
        let path = Path::new(OsStr::from_bytes(b"/tmp/a\0b"));
        let err = fs_type_name(path).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
    }

    #[test]
    fn a_clone_holds_the_same_bytes_without_writing_them() {
        let dir = std::env::temp_dir().join(format!("nodh-sys-clone-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.bin");
        let dst = dir.join("dst.bin");
        let body: Vec<u8> = (0..100_000)
            .map(|i| u8::try_from(i % 251).unwrap())
            .collect();
        fs::write(&src, &body).unwrap();

        assert!(clone_file(&src, &dst).unwrap(), "APFS should clone");
        assert_eq!(fs::read(&dst).unwrap(), body);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cloning_over_something_that_exists_never_replaces_it() {
        // The property a staging slot relies on. `clonefile` will not replace a file, so
        // a name collision can never silently destroy a previous run's partial.
        let dir = std::env::temp_dir().join(format!("nodh-sys-clonedup-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.bin");
        let dst = dir.join("dst.bin");
        fs::write(&src, b"one").unwrap();
        fs::write(&dst, b"two").unwrap();

        assert!(!clone_file(&src, &dst).unwrap());
        assert_eq!(
            fs::read(&dst).unwrap(),
            b"two",
            "the target was overwritten"
        );

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unreadable_source_is_not_cloned_and_is_not_a_destination_error() {
        // The classification that matters. `clonefile` returns `EACCES` when the *source*
        // cannot be read, and calling that a destination failure would send the operator
        // to check the wrong drive. Handing back to the copy path is what produces an
        // error naming the file that actually could not be read.
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("nodh-sys-clonenoread-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("locked.bin");
        fs::write(&src, b"secret").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o000)).unwrap();

        let out = clone_file(&src, &dir.join("clone.bin"));

        fs::set_permissions(&src, fs::Permissions::from_mode(0o644)).ok();
        assert!(matches!(out, Ok(false)), "{out:?}");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cloning_a_directory_is_not_supported_rather_than_an_error() {
        // `clonefile` can clone a directory tree, but a staging slot is a file and the
        // engine only ever asks about regular files. What matters is that whatever this
        // answers, it is not a hard error that would fail the entry.
        let dir = std::env::temp_dir().join(format!("nodh-sys-clonedir-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        let out = clone_file(&dir.join("sub"), &dir.join("copy"));
        assert!(out.is_ok(), "{out:?}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cloning_across_volumes_reports_not_supported() {
        // `/dev` is a devfs mount, so a clone from it can only ever be cross-device. The
        // answer has to be `Ok(false)` and not an error, because that is the answer the
        // engine turns into "copy the bytes instead".
        let dst = std::env::temp_dir().join(format!("nodh-sys-clonexdev-{}", std::process::id()));
        fs::remove_file(&dst).ok();
        assert!(!clone_file(Path::new("/dev/null"), &dst).unwrap());
        fs::remove_file(&dst).ok();
    }

    #[test]
    fn full_sync_accepts_a_directory_and_barrier_sync_a_file() {
        // `LocalSink::flush_durable` passes the destination root, a directory.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        full_sync(dir).unwrap();
        let file = std::fs::File::open(dir.join("Cargo.toml")).unwrap();
        barrier_sync(&file).unwrap();
    }

    #[test]
    fn full_sync_reports_a_missing_destination() {
        let err = full_sync(Path::new("/nonexistent-nodh-test-dir")).unwrap_err();
        assert!(matches!(err, NodhError::Destination { .. }));
    }
}
