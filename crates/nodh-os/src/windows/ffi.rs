//! Small helpers shared by the Windows modules: wide strings and attribute handles.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
    GetVolumePathNameW,
};

/// Every share flag, so `nodh` never blocks the user's own programs from a file.
pub const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// `s` as a NUL-terminated UTF-16 string, the form every `W` call takes.
pub fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// A UTF-16 buffer up to its first NUL.
pub fn from_wide(buf: &[u16]) -> PathBuf {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    PathBuf::from(std::ffi::OsString::from_wide(&buf[..end]))
}

/// Opens `path` to read (and with `write`, to change) its attributes and times only.
///
/// `FILE_FLAG_OPEN_REPARSE_POINT` opens a symlink or junction itself, the same
/// no-follow rule as `lstat`. `FILE_FLAG_BACKUP_SEMANTICS` is what lets a directory be
/// opened at all.
pub fn open_attributes(path: &Path, write: bool) -> std::io::Result<File> {
    let access = if write {
        FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES
    } else {
        FILE_READ_ATTRIBUTES
    };
    OpenOptions::new()
        .access_mode(access)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// The root of the volume holding `path`, such as `E:\` or a mount folder, with its
/// trailing backslash, NUL-terminated.
pub fn volume_root(path: &Path) -> std::io::Result<Vec<u16>> {
    let name = wide(path.as_os_str());
    let mut buf = vec![0u16; 1024];
    let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: `name` is NUL-terminated and `buf` is a live buffer of `len` units, which
    // is the size the call is told.
    let ok = unsafe { GetVolumePathNameW(name.as_ptr(), buf.as_mut_ptr(), len) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(buf)
}
