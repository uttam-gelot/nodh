//! Metadata on Windows: FILETIME timestamps, the file ID, and a synthetic mode.

use super::ffi::open_attributes;
use crate::common::{filetime_to_unix_ns, synthetic_mode, unix_ns_to_filetime};
use crate::types::{EntryStat, ExtraStat, TimesApplied};
use nodh_core::{NodhError, Result};
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_READONLY, FILE_BASIC_INFO, FileBasicInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx, SetFileTime,
};

/// Reads what [`EntryStat`] needs that `std::fs::Metadata` does not expose on Windows:
/// the change time (which drives change detection, as `st_ctime` does on Unix), the
/// volume serial number and file ID (hard-link identity), and the link count.
///
/// One handle per entry. Reading a whole folder per call
/// (`FileIdExtdDirectoryInfo`) is the follow-up if the benchmark shows the open costs.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if the entry cannot be opened or read.
pub fn entry_stat(path: &Path, md: &Metadata) -> Result<EntryStat> {
    let file = open_attributes(path, false).map_err(|e| NodhError::source_io(path, e))?;
    let handle = file.as_raw_handle();

    // SAFETY: both structs are plain C data, valid when zeroed, and read only after the
    // calls report success.
    let mut basic: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let size = u32::try_from(std::mem::size_of::<FILE_BASIC_INFO>()).unwrap_or(u32::MAX);
    // SAFETY: `handle` stays open while `file` lives, and `basic` is a live struct of
    // exactly `size` bytes.
    let ok = unsafe {
        GetFileInformationByHandleEx(handle, FileBasicInfo, (&raw mut basic).cast(), size)
    };
    if ok == 0 {
        return Err(NodhError::source_io(path, std::io::Error::last_os_error()));
    }
    // SAFETY: as above; `info` is a live struct the call fills.
    if unsafe { GetFileInformationByHandle(handle, &raw mut info) } == 0 {
        return Err(NodhError::source_io(path, std::io::Error::last_os_error()));
    }

    let read_only = basic.FileAttributes & FILE_ATTRIBUTE_READONLY != 0;
    Ok(EntryStat {
        mtime_ns: filetime_to_unix_ns(basic.LastWriteTime),
        ctime_ns: filetime_to_unix_ns(basic.ChangeTime),
        atime_ns: filetime_to_unix_ns(basic.LastAccessTime),
        mode: synthetic_mode(md.is_dir(), md.file_type().is_symlink(), read_only),
        uid: 0,
        gid: 0,
        dev: u64::from(info.dwVolumeSerialNumber),
        ino: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        nlink: u64::from(info.nNumberOfLinks),
    })
}

/// The creation time, and no BSD flags.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if the entry cannot be inspected.
pub fn extra_stat(path: &Path) -> Result<ExtraStat> {
    let md = std::fs::symlink_metadata(path).map_err(|e| NodhError::source_io(path, e))?;
    let created = i64::try_from(md.creation_time()).ok();
    Ok(ExtraStat {
        bsd_flags: 0,
        btime_ns: created.map(filetime_to_unix_ns),
    })
}

/// Accepts `0` only, as on Linux. The caller records other flags as offloaded.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] for a non-zero `flags`.
pub fn set_flags(path: &Path, flags: u32) -> Result<()> {
    if flags == 0 {
        return Ok(());
    }
    Err(NodhError::destination_io(
        path,
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Windows does not store BSD file flags",
        ),
    ))
}

fn to_filetime(ns: i128) -> FILETIME {
    let ticks = u64::try_from(unix_ns_to_filetime(ns)).unwrap_or(0);
    FILETIME {
        dwLowDateTime: u32::try_from(ticks & 0xFFFF_FFFF).unwrap_or(0),
        dwHighDateTime: u32::try_from(ticks >> 32).unwrap_or(0),
    }
}

/// Applies the times with `SetFileTime`, without following a link. Windows can set a
/// creation time, so a birthtime is applied too. A failure is reported back, not
/// raised, as on the other OSes.
pub fn set_times(
    path: &Path,
    mtime_ns: i128,
    atime_ns: i128,
    btime_ns: Option<i128>,
) -> TimesApplied {
    let Ok(file) = open_attributes(path, true) else {
        return TimesApplied {
            modified: false,
            created: btime_ns.is_none(),
        };
    };
    let created = btime_ns.map(to_filetime);
    let accessed = to_filetime(atime_ns);
    let modified = to_filetime(mtime_ns);
    let created_ptr = created
        .as_ref()
        .map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: the handle is open for the call, and each pointer is null or points at a
    // live FILETIME on this stack frame.
    let ok = unsafe {
        SetFileTime(
            file.as_raw_handle(),
            created_ptr,
            &raw const accessed,
            &raw const modified,
        )
    } != 0;
    TimesApplied {
        modified: ok,
        created: btime_ns.is_none() || ok,
    }
}

/// Sets or clears the read-only attribute from the owner write bit of `mode`, the only
/// part of a mode Windows can store.
///
/// # Errors
///
/// Returns the OS error.
pub fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    let mut perms = std::fs::symlink_metadata(path)?.permissions();
    perms.set_readonly(mode & 0o200 == 0);
    std::fs::set_permissions(path, perms)
}
