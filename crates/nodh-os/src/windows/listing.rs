//! Reads one folder's metadata with a few calls per folder instead of an open per entry.
//!
//! On Windows, the per-entry fields (`ChangeTime`, file ID, attributes) need an open
//! handle, and an open is the slow part of a no-change run: each one goes through every
//! file-system filter, antivirus included. `FileIdExtdDirectoryInfo` returns those
//! fields for a whole buffer of entries per call.
//!
//! A folder listing does not have the link count. It is read per regular file with
//! `GetFileInformationByName`, which needs no handle (Windows 11 24H2 and later), or
//! with one attribute open on older Windows.

use super::ffi::{SHARE_ALL, open_attributes, wide};
use super::meta::KEPT_ATTRS;
use crate::common::{filetime_to_unix_ns, synthetic_mode};
use crate::types::{DirEntryStat, DirListing, EntryStat, ExtraStat};
use std::ffi::{OsString, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_EXTD_DIR_INFO, FILE_LIST_DIRECTORY,
    FileIdExtdDirectoryInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

/// Bytes of entries each listing call returns, a few hundred entries.
const LIST_BUF_BYTES: usize = 64 * 1024;

/// The reparse-tag bit of a link that names another path (a symlink or a junction).
/// `std` uses the same bit to decide `is_symlink`.
const NAME_SURROGATE: u32 = 0x2000_0000;

/// Lists `dir` with the metadata of each entry, in the order the file system gives.
///
/// `Ok(None)` when the file system does not support the listing class (some network
/// and older drives): the caller then reads each entry by path.
///
/// # Errors
///
/// Returns the OS error if `dir` cannot be opened or listed.
pub fn read_dir_stats(dir: &Path) -> io::Result<Option<DirListing>> {
    let handle = open_listing(dir)?;
    let raw = handle.as_raw_handle();

    // SAFETY: plain C data, valid when zeroed, read only after the call succeeds.
    let mut folder: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `raw` stays open while `handle` lives, and `folder` is a live struct.
    if unsafe { GetFileInformationByHandle(raw, &raw mut folder) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // Every entry of a folder sits on the folder's volume.
    let dev = u64::from(folder.dwVolumeSerialNumber);

    let mut buf = vec![0u8; LIST_BUF_BYTES];
    let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    let mut out = Vec::new();
    let mut first = true;
    loop {
        // SAFETY: `raw` is open, and `buf` is a live buffer of exactly `len` bytes.
        let ok = unsafe {
            GetFileInformationByHandleEx(raw, FileIdExtdDirectoryInfo, buf.as_mut_ptr().cast(), len)
        };
        if ok == 0 {
            let err = io::Error::last_os_error();
            let code = err.raw_os_error().and_then(|c| u32::try_from(c).ok());
            match code {
                Some(ERROR_NO_MORE_FILES) => break,
                Some(ERROR_INVALID_PARAMETER | ERROR_INVALID_LEVEL | ERROR_NOT_SUPPORTED)
                    if first =>
                {
                    return Ok(None);
                }
                _ => return Err(err),
            }
        }
        first = false;
        parse_batch(dir, dev, &buf, &mut out);
    }
    Ok(Some(out))
}

/// Opens `dir` to list it. `FILE_FLAG_BACKUP_SEMANTICS` is what lets a folder open.
fn open_listing(dir: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)
}

/// Appends each record of one listing buffer to `out`, skipping `.` and `..`.
fn parse_batch(dir: &Path, dev: u64, buf: &[u8], out: &mut DirListing) {
    let header = std::mem::size_of::<FILE_ID_EXTD_DIR_INFO>();
    let name_at = std::mem::offset_of!(FILE_ID_EXTD_DIR_INFO, FileName);
    let mut offset = 0usize;
    while offset + header <= buf.len() {
        // SAFETY: the bounds check above keeps the read inside `buf`, and the call
        // wrote a record at each offset the chain of `NextEntryOffset` values gives.
        // `read_unaligned` needs no alignment from the buffer.
        let rec: FILE_ID_EXTD_DIR_INFO =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(offset).cast()) };
        let name_len = usize::try_from(rec.FileNameLength).unwrap_or(0);
        let start = offset + name_at;
        let Some(name_bytes) = buf.get(start..start + name_len) else {
            break;
        };
        let units: Vec<u16> = name_bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        if units != [u16::from(b'.')] && units != [u16::from(b'.'), u16::from(b'.')] {
            let name = OsString::from_wide(&units);
            let meta = entry_from(dir, &name, dev, &rec);
            out.push((name, meta));
        }
        if rec.NextEntryOffset == 0 {
            break;
        }
        offset += usize::try_from(rec.NextEntryOffset).unwrap_or(buf.len());
    }
}

/// Builds one entry's metadata from its listing record, the same fields
/// `entry_stat` and `extra_stat` read through a handle.
fn entry_from(
    dir: &Path,
    name: &OsString,
    dev: u64,
    rec: &FILE_ID_EXTD_DIR_INFO,
) -> io::Result<DirEntryStat> {
    let attrs = rec.FileAttributes;
    // The same rule as `std`: a link is a reparse point whose tag names another path,
    // and a folder is a directory that is not such a link.
    let is_link =
        attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 && rec.ReparsePointTag & NAME_SURROGATE != 0;
    let is_dir = !is_link && attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
    let cloud_placeholder =
        attrs & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_OFFLINE) != 0;
    // Only a regular file can be one of several hard links that the backup must keep
    // together. A cloud file is refused by the caller, so its count is not read.
    let nlink = if is_dir || is_link || cloud_placeholder {
        1
    } else {
        link_count(&dir.join(name))?
    };
    let mut id = [0u8; 8];
    id.copy_from_slice(&rec.FileId.Identifier[..8]);

    Ok(DirEntryStat {
        size: if is_dir {
            0
        } else {
            u64::try_from(rec.EndOfFile).unwrap_or(0)
        },
        stat: EntryStat {
            mtime_ns: filetime_to_unix_ns(rec.LastWriteTime),
            ctime_ns: filetime_to_unix_ns(rec.ChangeTime),
            atime_ns: filetime_to_unix_ns(rec.LastAccessTime),
            mode: synthetic_mode(is_dir, is_link, attrs & FILE_ATTRIBUTE_READONLY != 0),
            uid: 0,
            gid: 0,
            dev,
            ino: u64::from_le_bytes(id),
            nlink,
        },
        extra: ExtraStat {
            bsd_flags: 0,
            btime_ns: Some(filetime_to_unix_ns(rec.CreationTime)),
            win_attrs: Some(attrs & KEPT_ATTRS),
        },
        cloud_placeholder,
    })
}

/// The hard-link count of `path`: by name where Windows can, else through a handle.
fn link_count(path: &Path) -> io::Result<u64> {
    if let Some(count) = link_count_by_name(path) {
        return Ok(count);
    }
    let file = open_attributes(path, false)?;
    // SAFETY: plain C data, valid when zeroed, read only after the call succeeds.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle stays open while `file` lives, and `info` is a live struct.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(info.nNumberOfLinks))
}

/// `FILE_STAT_INFORMATION`, which `GetFileInformationByName` fills for
/// `FileStatByNameInfo`. Not in `windows-sys`, so declared here from the Windows SDK.
/// Every field keeps the C layout; only the link count is read.
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
struct FileStatInformation {
    file_id: i64,
    creation_time: i64,
    last_access_time: i64,
    last_write_time: i64,
    change_time: i64,
    allocation_size: i64,
    end_of_file: i64,
    file_attributes: u32,
    reparse_tag: u32,
    number_of_links: u32,
    effective_access: u32,
}

/// `FILE_INFO_BY_NAME_CLASS::FileStatByNameInfo`.
const FILE_STAT_BY_NAME_INFO: i32 = 0;

type GetFileInformationByNameFn =
    unsafe extern "system" fn(*const u16, i32, *mut c_void, u32) -> i32;

/// `GetFileInformationByName`, looked up at run time because Windows before 11 24H2
/// does not have it: a link-time import would stop `nodh.exe` from starting there.
fn by_name_fn() -> Option<GetFileInformationByNameFn> {
    static FN: OnceLock<Option<GetFileInformationByNameFn>> = OnceLock::new();
    *FN.get_or_init(|| {
        ["kernelbase.dll", "kernel32.dll"]
            .iter()
            .find_map(|module| {
                let module = wide(std::ffi::OsStr::new(module));
                // SAFETY: `module` is a NUL-terminated wide string. Both modules are loaded
                // in every Windows process, so the handle stays valid for its whole life.
                let handle = unsafe { GetModuleHandleW(module.as_ptr()) };
                if handle.is_null() {
                    return None;
                }
                // SAFETY: `handle` is a loaded module and the name is NUL-terminated.
                let proc =
                    unsafe { GetProcAddress(handle, c"GetFileInformationByName".as_ptr().cast()) }?;
                // SAFETY: the export has this signature, as the Windows SDK declares it.
                Some(unsafe {
                    std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        GetFileInformationByNameFn,
                    >(proc)
                })
            })
    })
}

/// The link count from `GetFileInformationByName`, or `None` if this Windows or this
/// file system cannot answer by name.
fn link_count_by_name(path: &Path) -> Option<u64> {
    let call = by_name_fn()?;
    let name = wide(path.as_os_str());
    let mut info = FileStatInformation::default();
    let size = u32::try_from(std::mem::size_of::<FileStatInformation>()).ok()?;
    // SAFETY: `name` is NUL-terminated, and `info` is a live struct of exactly `size`
    // bytes with the layout the class fills.
    let ok = unsafe {
        call(
            name.as_ptr(),
            FILE_STAT_BY_NAME_INFO,
            (&raw mut info).cast(),
            size,
        )
    };
    (ok != 0).then(|| u64::from(info.number_of_links))
}
