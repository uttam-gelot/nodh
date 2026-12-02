//! Everything `nodh` needs from the operating system, behind one contract.
//!
//! [`Platform`] lists the calls the rest of the workspace may make. Each supported OS has
//! one adapter, `Os`, in its own module, and [`Current`] names the adapter for the OS
//! being compiled. Callers write `nodh_os::Current::disk_space(path)` and never name an
//! OS themselves.
//!
//! The adapter is picked at compile time. A binary only ever runs on one OS, so there is
//! nothing to choose at run time, and static dispatch keeps each call a direct call: no
//! trait object, no vtable, no allocation.
//!
//! Two rules keep the OS code in one place, and `scripts/check-os-isolation.sh` enforces
//! both at pre-push:
//!
//! - `#[cfg(target_os = ...)]`, `#[cfg(unix)]`, `#[cfg(windows)]` and `cfg!` on an OS
//!   appear only in this crate. Tests are the one exception, and they gate only
//!   themselves.
//! - `unsafe` appears only in this crate. The syscalls `nodh` needs (`statfs`, `lstat`
//!   flags and birthtime, `clonefile`, `FICLONE`, the ACL calls) have no safe wrapper in `std`, and
//!   confining them here keeps the memory-safety audit surface to one crate. Each
//!   `unsafe` block states the invariant that makes it sound.

mod common;
pub mod types;

#[cfg(unix)]
mod unix;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "macos")]
pub use macos::Os as Current;

#[cfg(target_os = "linux")]
pub use linux::Os as Current;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("nodh supports macOS and Linux so far. A Windows adapter is planned.");

pub use common::subdirs;
pub use types::{DiskSpace, ExtraStat, TimesApplied};

use nodh_core::Result;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

/// What `nodh` needs from an operating system.
///
/// Every function is an associated function, not a method: an adapter has no state, and
/// calling `Current::f()` compiles to the same direct call as a free function.
///
/// The contract is written for every OS. Where an OS has no such concept (BSD flags, a
/// settable birthtime), its adapter says so through the return value, the same way a
/// filesystem that cannot store a field does, and the caller records the field as
/// offloaded rather than failing the file.
pub trait Platform {
    /// The filesystem type of the volume holding `path`, such as `"apfs"` or `"exfat"`.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`] if the path cannot be inspected,
    /// typically because it does not exist or its volume was unmounted.
    fn fs_type_name(path: &Path) -> Result<String>;

    /// Capacity and free space of the volume holding `path`. `None` if it cannot be read.
    fn disk_space(path: &Path) -> Option<DiskSpace>;

    /// The metadata `std::fs::Metadata` leaves out, without following symlinks.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Source`] if the entry cannot be inspected.
    fn extra_stat(path: &Path) -> Result<ExtraStat>;

    /// The groups this process belongs to. Empty if they cannot be read.
    fn groups() -> Vec<u32>;

    /// This machine's hostname, read without spawning a process. `None` if unknown.
    fn hostname() -> Option<String>;

    /// Best-effort: whether the volume holding `path` is spinning media.
    ///
    /// Defaults to `true`, the lower-concurrency guess, when it cannot tell. May spawn a
    /// process, so call it only before the run lock is taken.
    fn is_rotational(path: &Path) -> bool;

    /// Best-effort: the OS volume UUID for the volume holding `path`.
    ///
    /// May spawn a process, so call it only before the run lock is taken.
    fn volume_uuid(path: &Path) -> Option<String>;

    /// Best-effort: whether the volume holding `path` is an internal disk. `None` when
    /// unknown, which a caller filtering a device list must treat as "keep".
    ///
    /// May spawn a process, so call it only before the run lock is taken.
    fn is_internal(path: &Path) -> Option<bool>;

    /// Moves `path` into the trash for its volume, so a deleted source can be recovered.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::DeleteSource`] if the move fails.
    fn move_to_trash(path: &Path) -> Result<()>;

    /// Takes an exclusive advisory lock on `file` without waiting. `Ok(false)` means
    /// another process holds it. The lock is released when `file` is closed.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`], naming `path`, if locking fails for
    /// a reason other than the lock being held.
    fn try_lock_exclusive(file: &File, path: &Path) -> Result<bool>;

    /// Publishes `dst` as a copy-on-write clone of `src`. `Ok(false)` when the clone
    /// cannot be made for any reason, so the caller copies the bytes instead. `dst` must
    /// not exist, and is never replaced.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Validation`] only for a path no syscall can take.
    fn clone_file(src: &Path, dst: &Path) -> Result<bool>;

    /// Sets ownership without following symlinks.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`] if the filesystem refuses it.
    fn set_owner(path: &Path, uid: u32, gid: u32) -> Result<()>;

    /// Sets BSD file flags without following symlinks. Setting `0` on an OS or a
    /// filesystem without flags succeeds.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`] if the flags cannot be stored.
    fn set_flags(path: &Path, flags: u32) -> Result<()>;

    /// Applies timestamps without following symlinks, and reports which ones stuck.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Validation`] only for a path no syscall can take.
    fn set_times(
        path: &Path,
        mtime_ns: i128,
        atime_ns: i128,
        btime_ns: Option<i128>,
    ) -> Result<TimesApplied>;

    /// Reads the entry's own ACL as text, or `None` if it has none or the OS keeps ACLs
    /// somewhere else (on Linux they travel as extended attributes).
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Validation`] only for a path no syscall can take.
    fn read_acl(path: &Path) -> Result<Option<String>>;

    /// Replaces the entry's ACL with `text`, as [`Platform::read_acl`] produced it.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Validation`] if `text` does not parse and
    /// [`nodh_core::NodhError::Destination`] if the filesystem refuses it.
    fn write_acl(path: &Path, text: &str) -> Result<()>;

    /// Removes the entry's ACL. A filesystem or OS without such ACLs accepts this.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`] if the filesystem refuses it.
    fn clear_acl(path: &Path) -> Result<()>;

    /// The per-file durability step, taken before a staged file is renamed into place.
    ///
    /// It keeps the file's bytes ordered before the rename. It does not have to empty
    /// the drive cache: [`Platform::full_sync`] does that once per index batch, before
    /// the batch commits.
    ///
    /// # Errors
    ///
    /// Returns the OS error if the call fails.
    fn barrier_sync(file: &File) -> std::io::Result<()>;

    /// Makes every earlier write to the volume holding `path` durable, drive cache
    /// included. The index commits a batch only after this returns.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`] if `path` cannot be opened or the
    /// flush fails.
    fn full_sync(path: &Path) -> Result<()>;

    /// The default folder for the catalog and other state that is not a cache.
    ///
    /// `var` reads one environment variable, so a test can pass its own. Falls back to
    /// `/tmp/nodh` when the variables it needs are unset.
    fn data_dir(var: impl Fn(&str) -> Option<OsString>) -> PathBuf;

    /// The mount points of the volumes a user plugs in or mounts, sorted.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`] if the OS list cannot be read.
    fn mounted_volumes() -> Result<Vec<PathBuf>>;

    /// Whether `path` is on a volume [`Platform::mounted_volumes`] would list, judged
    /// from the path alone, so it works while the volume is unplugged.
    fn is_volume_path(path: &Path) -> bool;

    /// Shows `path` in the OS file manager.
    ///
    /// # Errors
    ///
    /// Returns the error from starting the file manager.
    fn reveal_in_file_manager(path: &Path) -> std::io::Result<ExitStatus>;
}
