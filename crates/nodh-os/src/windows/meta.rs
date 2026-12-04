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
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM, FILE_BASIC_INFO,
    FILE_ID_INFO, FileBasicInfo, FileIdInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx, SetFileAttributesW, SetFileTime,
};

/// Reads what [`EntryStat`] needs that `std::fs::Metadata` does not expose on Windows:
/// the change time (which drives change detection, as `st_ctime` does on Unix), the
/// volume serial number and file ID (hard-link identity), and the link count.
///
/// One handle per entry. The walk reads a whole folder per call instead (see
/// `listing`), so this runs for single paths: a restore check, a verify, the root.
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

    let file_index = file_id(handle)
        .unwrap_or((u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow));

    let read_only = basic.FileAttributes & FILE_ATTRIBUTE_READONLY != 0;
    Ok(EntryStat {
        mtime_ns: filetime_to_unix_ns(basic.LastWriteTime),
        ctime_ns: filetime_to_unix_ns(basic.ChangeTime),
        atime_ns: filetime_to_unix_ns(basic.LastAccessTime),
        mode: synthetic_mode(md.is_dir(), md.file_type().is_symlink(), read_only),
        uid: 0,
        gid: 0,
        dev: u64::from(info.dwVolumeSerialNumber),
        ino: file_index,
        nlink: u64::from(info.nNumberOfLinks),
    })
}

/// The low 64 bits of the 128-bit file ID, the same value the folder listing gives.
/// On NTFS this equals the 64-bit file index. On `ReFS` the 64-bit index can differ,
/// and a mismatch would make every file look changed between a walk and a check.
fn file_id(handle: std::os::windows::io::RawHandle) -> Option<u64> {
    // SAFETY: plain C data, valid when zeroed, read only after the call succeeds.
    let mut id: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    let size = u32::try_from(std::mem::size_of::<FILE_ID_INFO>()).ok()?;
    // SAFETY: `handle` is open for the caller's whole call, and `id` is a live struct
    // of exactly `size` bytes.
    let ok =
        unsafe { GetFileInformationByHandleEx(handle, FileIdInfo, (&raw mut id).cast(), size) };
    if ok == 0 {
        return None;
    }
    let mut low = [0u8; 8];
    low.copy_from_slice(&id.FileId.Identifier[..8]);
    Some(u64::from_le_bytes(low))
}

/// The attributes `nodh` keeps: the ones a user sets or relies on. Others, such as
/// `COMPRESSED` or `REPARSE_POINT`, describe how the file is stored, not the file.
pub(super) const KEPT_ATTRS: u32 = FILE_ATTRIBUTE_READONLY
    | FILE_ATTRIBUTE_HIDDEN
    | FILE_ATTRIBUTE_SYSTEM
    | FILE_ATTRIBUTE_ARCHIVE;

/// The creation time and the kept attributes, and no BSD flags.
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
        win_attrs: Some(md.file_attributes() & KEPT_ATTRS),
    })
}

/// Sets the kept attributes of `path` to `attrs`, leaving the others as they are.
///
/// # Errors
///
/// Returns the OS error.
pub fn set_win_attrs(path: &Path, attrs: u32) -> std::io::Result<()> {
    let current = std::fs::symlink_metadata(path)?.file_attributes();
    let mut next = (current & !KEPT_ATTRS) | (attrs & KEPT_ATTRS);
    if next == 0 {
        next = FILE_ATTRIBUTE_NORMAL;
    }
    let name = super::ffi::wide(path.as_os_str());
    // SAFETY: `name` is a NUL-terminated wide string that lives for the call.
    if unsafe { SetFileAttributesW(name.as_ptr(), next) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// `0` clears the read-only attribute, as an unlock before a republish needs: Windows
/// refuses to replace a read-only file, the way macOS refuses an immutable one. Other
/// values are refused, as on Linux, and the caller records them as offloaded.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] for a non-zero `flags`.
pub fn set_flags(path: &Path, flags: u32) -> Result<()> {
    if flags == 0 {
        if let Ok(md) = std::fs::symlink_metadata(path)
            && md.file_attributes() & FILE_ATTRIBUTE_READONLY != 0
        {
            set_win_attrs(
                path,
                (md.file_attributes() & KEPT_ATTRS) & !FILE_ATTRIBUTE_READONLY,
            )
            .map_err(|e| NodhError::destination_io(path, e))?;
        }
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
