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

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::Os as Current;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
compile_error!("nodh supports macOS, Linux and Windows.");

pub use common::subdirs;
pub use types::{
    CliInstall, DirEntryStat, DirListing, DiskSpace, EntryStat, ExtraStat, ScheduleJob,
    TimesApplied,
};

use nodh_core::Result;
use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::path::{Path, PathBuf};

/// The bytes a path is stored as in the catalog and the journal.
///
/// `OsStr::as_encoded_bytes` returns the raw bytes on Unix, which is exactly what those
/// stores have always held, and WTF-8 on Windows, which keeps a name that is not valid
/// UTF-16. On Windows every `\` also becomes `/`, so a catalog written there lists
/// `photos/a.jpg` and a Mac reading the same drive sees folders, not one name with
/// backslashes in it. [`Platform::path_from_bytes`] reverses both steps.
#[must_use]
pub fn path_bytes(path: &Path) -> std::borrow::Cow<'_, [u8]> {
    common::to_stored_separators(path.as_os_str().as_encoded_bytes())
}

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

    /// The per-entry fields `std::fs::Metadata` does not expose on every OS. `md` is the
    /// `symlink_metadata` of `path`, already read by the caller.
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Source`] if an OS that needs a second call to
    /// read them cannot make it.
    fn entry_stat(path: &Path, md: &Metadata) -> Result<EntryStat>;

    /// The metadata of every entry in `dir`, read per folder rather than per entry.
    ///
    /// `Ok(None)` tells the caller to list the folder and read each entry by path. That
    /// is the default, and the answer on every OS where a per-entry `lstat` costs no
    /// file open. Windows opens a handle to read most per-entry fields, so it lists
    /// them per folder, which is most of a no-change run's time on a big tree.
    ///
    /// # Errors
    ///
    /// Returns the OS error if `dir` cannot be opened or listed.
    fn read_dir_stats(_dir: &Path) -> std::io::Result<Option<DirListing>> {
        Ok(None)
    }

    /// A path back from the bytes [`path_bytes`] stored.
    ///
    /// Bytes no path on this OS can hold, such as a corrupt catalog row, decode
    /// lossily rather than failing: a row that cannot be named exactly can still be
    /// listed and reported.
    fn path_from_bytes(bytes: Vec<u8>) -> PathBuf;

    /// Sets the permission bits from a Unix `mode`. An OS without them keeps what it
    /// can, such as a read-only bit.
    ///
    /// # Errors
    ///
    /// Returns the OS error if the change is refused.
    fn set_mode(path: &Path, mode: u32) -> std::io::Result<()>;

    /// Whether other users of this computer can read the file, for one that holds secrets.
    /// `false` on an OS without Unix permission bits, where the user's own folders are
    /// closed to others by default.
    ///
    /// # Errors
    ///
    /// Returns the OS error if the file cannot be examined.
    fn open_to_others(_path: &Path) -> std::io::Result<bool> {
        Ok(false)
    }

    /// Creates a file for secrets, which only this user can read from the moment it exists.
    /// Setting the mode afterwards would leave a gap in which another user can open it.
    ///
    /// # Errors
    ///
    /// Returns the OS error, `AlreadyExists` included.
    fn create_private(path: &Path) -> std::io::Result<File> {
        File::options().write(true).create_new(true).open(path)
    }

    /// How the desktop app puts its command-line tool on `PATH` on this OS.
    const CLI_INSTALL: CliInstall = CliInstall::Symlink;

    /// Whether [`Platform::install_schedule_job`] works on this OS. False on Windows,
    /// which has no job yet.
    const SCHEDULE_JOB: bool = true;

    /// The filesystem that stores every metadata field `nodh` records on this OS, for
    /// the advice to reformat a drive that loses some. `None` where none does.
    const NATIVE_FS: Option<&'static str> = None;

    /// The user's own `PATH` setting as stored, `None` when it has none. Only for
    /// [`CliInstall::UserPath`]: environment variables such as `%USERPROFILE%` stay
    /// unexpanded, so writing the value back keeps them.
    ///
    /// # Errors
    ///
    /// `Unsupported` where the OS has no stored user `PATH`, else the OS error.
    fn user_path() -> std::io::Result<Option<String>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    /// Stores `value` as the user's `PATH` and tells running programs it changed, so a
    /// new terminal sees it. An empty `value` removes the setting.
    ///
    /// # Errors
    ///
    /// `Unsupported` where the OS has no stored user `PATH`, else the OS error.
    fn set_user_path(_value: &str) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    /// Creates a symbolic link at `link` that points to `target`.
    ///
    /// # Errors
    ///
    /// Returns the OS error, `AlreadyExists` and missing rights included.
    fn create_symlink(target: &Path, link: &Path) -> std::io::Result<()>;

    /// Every extended attribute of `path`, sorted by name, without following a symlink.
    ///
    /// Empty rather than an error when the attributes cannot be listed: a filesystem
    /// without them is a property of the volume, not a reason to fail the file. An
    /// attribute that disappears between the list and the read is skipped too. Sorted
    /// because the OS promises no order and the diff compares the lists directly.
    fn read_xattrs(path: &Path) -> Vec<(String, Vec<u8>)>;

    /// Reads one extended attribute without following a symlink. `None` if it is not
    /// set.
    ///
    /// # Errors
    ///
    /// Returns the OS error, `Unsupported` on an OS or filesystem without attributes.
    fn get_xattr(path: &Path, name: &str) -> std::io::Result<Option<Vec<u8>>>;

    /// Sets one extended attribute without following a symlink.
    ///
    /// # Errors
    ///
    /// Returns the OS error, `Unsupported` on an OS or filesystem without attributes.
    fn set_xattr(path: &Path, name: &str, value: &[u8]) -> std::io::Result<()>;

    /// Removes one extended attribute without following a symlink.
    ///
    /// # Errors
    ///
    /// Returns the OS error, `Unsupported` on an OS or filesystem without attributes.
    fn remove_xattr(path: &Path, name: &str) -> std::io::Result<()>;

    /// Leaves a socket file at `path`, for the benchmark fixture: a source tree holds
    /// sockets, and the walk has to classify them.
    ///
    /// # Errors
    ///
    /// Returns the OS error, or `Unsupported` on an OS without socket files.
    fn make_socket(path: &Path) -> std::io::Result<()>;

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

    /// Whether `md` describes a cloud placeholder, such as a `OneDrive` file that is not
    /// on this PC. Reading one downloads it, so the walker must not open it.
    #[must_use]
    fn is_cloud_placeholder(_md: &Metadata) -> bool {
        false
    }

    /// Sets the Windows attributes `nodh_core::Meta::win_attrs` carries. `Ok(false)` on an
    /// OS that has no such attributes, so the caller records them as offloaded.
    ///
    /// # Errors
    ///
    /// Returns the OS error if setting them fails.
    fn set_win_attrs(_path: &Path, _attrs: u32) -> std::io::Result<bool> {
        Ok(false)
    }

    /// `path` made absolute with every link resolved, in the form to show users and
    /// store as a root. On Windows that drops the `\?\` prefix `std` adds wherever
    /// the plain path means the same file.
    ///
    /// # Errors
    ///
    /// Returns the OS error, `NotFound` for a missing path.
    fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
        path.canonicalize()
    }

    /// Renames `from` to `to`, replacing `to` if it exists.
    ///
    /// Windows refuses the rename while another process holds either file open, and
    /// antivirus scanners and indexers open new files for a moment. The Windows adapter
    /// retries for about two seconds before it gives up; elsewhere this is
    /// `std::fs::rename`.
    ///
    /// # Errors
    ///
    /// Returns the OS error of the last attempt.
    fn rename_replace(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }

    /// Deletes the file at `path`, with the same retry as [`Platform::rename_replace`]
    /// on Windows.
    ///
    /// # Errors
    ///
    /// Returns the OS error of the last attempt.
    fn remove_file(path: &Path) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }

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

    /// Starts writing `file`'s dirty data to the drive and returns at once. A later
    /// [`Platform::barrier_sync`] then mostly finds the work done. Only a hint: the
    /// caller ignores a failure. The default does nothing.
    ///
    /// # Errors
    ///
    /// Returns the OS error if the call fails.
    fn start_writeback(_file: &File) -> std::io::Result<()> {
        Ok(())
    }

    /// How many threads should wait on [`Platform::barrier_sync`] while the copy
    /// threads go on to the next file. 0 means each copy thread waits for its own file.
    ///
    /// Only Linux gains from it: there [`Platform::start_writeback`] starts the write
    /// before the wait, so the wait is short. On macOS nothing starts the write before
    /// the barrier, and the extra threads made a 30,000-file run slower.
    const BACKGROUND_WAITS: usize = 0;

    /// Whether [`Platform::flush_volume`] works here.
    const FLUSHES_VOLUME: bool = false;

    /// Writes every file's cached data on the volume holding `path` to the drive,
    /// including files that never had a [`Platform::barrier_sync`], then empties the
    /// drive cache. A run that skips the per-file waits calls this before each index
    /// commit instead of [`Platform::full_sync`].
    ///
    /// # Errors
    ///
    /// Returns [`nodh_core::NodhError::Destination`] if the flush fails, and
    /// [`nodh_core::NodhError::Validation`] where [`Platform::FLUSHES_VOLUME`] is
    /// `false`.
    fn flush_volume(path: &Path) -> Result<()> {
        Err(nodh_core::NodhError::Validation {
            message: format!(
                "this system cannot flush the whole volume that holds {}",
                path.display()
            ),
        })
    }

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

    /// The mount point of the volume that holds `path`, judged from the path alone, so
    /// two folders on one unplugged drive still group as one drive. `None` when
    /// [`Platform::is_volume_path`] is false for `path`.
    fn volume_root(path: &Path) -> Option<PathBuf>;

    /// Shows `path` in the OS file manager.
    ///
    /// # Errors
    ///
    /// Returns an error if the file manager could not start or reported a failure.
    fn reveal_in_file_manager(path: &Path) -> std::io::Result<()>;

    /// Opens `path` in the app the OS uses for its type, as a double-click in the file
    /// manager does.
    ///
    /// # Errors
    ///
    /// Returns an error if the OS could not start an app for `path`.
    fn open_with_default_app(path: &Path) -> std::io::Result<()>;

    /// Registers `job` with the operating system, replacing the job an earlier call
    /// registered: a launchd agent on macOS, a systemd user timer on Linux.
    ///
    /// The job runs once an hour while the user is logged in, and once soon after login
    /// when a run was missed while the computer was off or asleep. `var` reads the
    /// environment (`HOME`, `XDG_CONFIG_HOME`) to find where the job's files go.
    ///
    /// # Errors
    ///
    /// Returns the error from writing the job's files or from the system tool that loads
    /// them. Returns [`std::io::ErrorKind::Unsupported`] on Windows, which has no job yet.
    fn install_schedule_job(
        job: &ScheduleJob,
        var: impl Fn(&str) -> Option<OsString>,
    ) -> std::io::Result<()>;

    /// Removes the job [`Platform::install_schedule_job`] registered. Removing a job
    /// that is not there is not an error.
    ///
    /// # Errors
    ///
    /// Returns the error from removing the job's files.
    fn remove_schedule_job(var: impl Fn(&str) -> Option<OsString>) -> std::io::Result<()>;

    /// Whether the job's files are in place.
    fn schedule_job_installed(var: impl Fn(&str) -> Option<OsString>) -> bool;

    /// Shows a desktop notification, for a scheduled backup that no window reports.
    ///
    /// Does nothing on Windows, which has no scheduled job yet.
    ///
    /// # Errors
    ///
    /// Returns an error if the notification tool could not start or reported a failure,
    /// for example on a Linux system without `notify-send`.
    fn notify(title: &str, body: &str) -> std::io::Result<()>;

    /// Whether the computer runs on battery now, for a schedule that waits for power.
    ///
    /// `false` when the answer is unknown, so a check that fails never stops a backup.
    /// Always `false` on Windows, which has no scheduled job yet.
    fn on_battery() -> bool;
}
