//! Filesystem identity, space, locking and durability on Windows.

use super::ffi::{volume_root, wide};
use crate::types::DiskSpace;
use nodh_core::{NodhError, Result};
use std::fs::{File, OpenOptions};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Wdk::Storage::FileSystem::NtFlushBuffersFileEx;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetVolumeInformationByHandleW, GetVolumeInformationW,
    LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
};
use windows_sys::Win32::System::IO::{IO_STATUS_BLOCK, OVERLAPPED};
use windows_sys::Win32::System::SystemServices::FLUSH_FLAGS_FILE_DATA_ONLY;

/// The filesystem name of the volume holding `path`, lowercased to match the caps
/// tables: `"ntfs"`, `"exfat"`, `"fat32"`, `"refs"`.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the volume cannot be found or read.
pub fn fs_type_name(path: &Path) -> Result<String> {
    let root = volume_root(path).map_err(|e| NodhError::destination_io(path, e))?;
    let mut name = [0u16; 64];
    let len = u32::try_from(name.len()).unwrap_or(u32::MAX);
    // SAFETY: `root` is NUL-terminated; every out-pointer is null (not wanted) except
    // `name`, a live buffer of `len` units.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            len,
        )
    };
    if ok == 0 {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }
    Ok(super::ffi::from_wide(&name)
        .to_string_lossy()
        .to_lowercase())
}

/// Capacity and the space this user may still use. `None` if the call fails.
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    let name = wide(path.as_os_str());
    let (mut available, mut total) = (0u64, 0u64);
    // SAFETY: `name` is NUL-terminated and both out-pointers are live `u64`s; the third
    // is optional and passed as null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &raw mut available,
            &raw mut total,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(DiskSpace {
        capacity: total,
        free: available,
    })
}

/// Takes an exclusive lock on the file, without waiting. `Ok(false)` when another
/// process holds it.
///
/// The lock covers one byte at the far end of the 64-bit range, not the file's
/// contents. Windows locks are mandatory: a lock over the contents would stop a person
/// from reading the holder note in the lock file while a run is going.
///
/// Like `flock`, the lock ends when the handle closes, which Windows does when the
/// process exits for any reason, so a stale lock cannot outlive its owner.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] for any failure other than the lock being held.
pub fn try_lock_exclusive(file: &File, path: &Path) -> Result<bool> {
    // SAFETY: plain C struct, valid zeroed.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    // Byte `i64::MAX - 1`: the kernel reads the offset as signed.
    overlapped.Anonymous.Anonymous.Offset = u32::MAX - 1;
    overlapped.Anonymous.Anonymous.OffsetHigh = 0x7FFF_FFFF;
    // SAFETY: the handle is open while `file` lives, and `overlapped` outlives the call,
    // which completes before returning for a synchronous handle.
    let ok = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &raw mut overlapped,
        )
    };
    if ok != 0 {
        return Ok(true);
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == i32::try_from(ERROR_LOCK_VIOLATION).ok() {
        return Ok(false);
    }
    Err(NodhError::destination_io(path, err))
}

/// Whether the volume holding `file` journals its metadata (NTFS, `ReFS`), which is
/// what makes a data-only flush plus one cache flush per batch safe. Git for Windows
/// makes that claim for those two only.
fn is_journaled(file: &File) -> bool {
    let mut name = [0u16; 64];
    let len = u32::try_from(name.len()).unwrap_or(u32::MAX);
    // SAFETY: the handle is open while `file` lives; every out-pointer is null (not
    // wanted) except `name`, a live buffer of `len` units.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            len,
        )
    };
    if ok == 0 {
        return false;
    }
    let name = super::ffi::from_wide(&name)
        .to_string_lossy()
        .to_lowercase();
    name == "ntfs" || name == "refs"
}

/// Writes `file`'s data to the drive without a drive-cache flush:
/// `NtFlushBuffersFileEx(FLUSH_FLAGS_FILE_DATA_ONLY)`, Git for Windows' `batch` mode.
///
/// [`full_sync`] then flushes the cache once per index batch, the same split as
/// `F_BARRIERFSYNC` and `F_FULLFSYNC` on macOS. On exFAT, FAT32 or a volume that cannot
/// be read, each file gets a full `FlushFileBuffers` instead, since Git makes no safety
/// claim for the batch mode there. Falls back to `FlushFileBuffers` if the data-only
/// call fails, as Git does.
///
/// # Errors
///
/// Returns the OS error if the full flush fails.
pub fn barrier_sync(file: &File) -> std::io::Result<()> {
    if !is_journaled(file) {
        return file.sync_all();
    }
    // SAFETY: plain C struct, valid zeroed.
    let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open while `file` lives; no parameter block is passed, and
    // `status` is a live struct the call fills.
    let rc = unsafe {
        NtFlushBuffersFileEx(
            file.as_raw_handle(),
            FLUSH_FLAGS_FILE_DATA_ONLY,
            std::ptr::null(),
            0,
            &raw mut status,
        )
    };
    if rc >= 0 {
        return Ok(());
    }
    file.sync_all()
}

/// Flushes the drive cache of the volume holding `path` once: `FlushFileBuffers` on a
/// marker file in `.nodh/`. On exFAT and FAT32 [`barrier_sync`] already flushed each
/// file in full, so this adds one more cheap flush.
///
/// Flushing the volume handle would do the same, but needs administrator rights, and
/// `nodh` runs as a normal user. Git's manual calls this "as safe as `fsync`" on NTFS
/// and `ReFS`. It makes no such claim for exFAT and FAT32.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the marker cannot be written or flushed.
pub fn full_sync(path: &Path) -> Result<()> {
    let marker = path.join(".nodh").join("flush");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&marker)
        .map_err(|e| NodhError::destination_io(&marker, e))?;
    file.sync_all()
        .map_err(|e| NodhError::destination_io(path, e))
}

/// The first wait between attempts; each later wait doubles.
const FIRST_RETRY: std::time::Duration = std::time::Duration::from_millis(10);
/// The total wait after which a busy file counts as failed.
const RETRY_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether `err` is Windows refusing because another process holds the file open.
fn is_busy(err: &std::io::Error) -> bool {
    let code = err.raw_os_error();
    code == i32::try_from(ERROR_ACCESS_DENIED).ok()
        || code == i32::try_from(ERROR_SHARING_VIOLATION).ok()
}

/// Runs `op` until it succeeds, fails for a reason other than a busy file, or about two
/// seconds of waits (10, 20, 40 ms and so on) have passed.
///
/// `ERROR_ACCESS_DENIED` is retried too, because that is what a rename over a file
/// pending deletion returns. A file the user truly cannot change costs the full wait
/// once, then fails with the real error.
///
/// # Errors
///
/// Returns the error of the last attempt.
pub fn retry_while_busy<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut delay = FIRST_RETRY;
    let mut waited = std::time::Duration::ZERO;
    loop {
        match op() {
            Err(err) if is_busy(&err) && waited < RETRY_BUDGET => {
                std::thread::sleep(delay);
                waited += delay;
                delay = delay.saturating_mul(2);
            }
            other => return other,
        }
    }
}
