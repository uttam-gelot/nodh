//! The Windows adapter.
//!
//! Built on `windows-sys` calls that need no administrator rights. Windows has no POSIX
//! mode, owner, BSD flags or extended attributes, so those calls build a mode from the
//! file type and the read-only bit, and report the rest as unsupported. The caller then
//! records those fields as offloaded, as it does for an exFAT drive on macOS.
//!
//! Security descriptors, alternate data streams and EFS are not backed up in this
//! version.

mod dirs;
mod env;
mod ffi;
mod fs;
mod listing;
mod meta;
mod volumes;

use crate::types::{
    CliInstall, DirListing, DiskSpace, EntryStat, ExtraStat, ScheduleJob, TimesApplied,
};
use crate::{Platform, common};
use nodh_core::{NodhError, Result};
use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};

/// The Windows implementation of [`Platform`].
#[derive(Debug, Clone, Copy)]
pub struct Os;

fn unsupported(what: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("Windows does not support {what}"),
    )
}

impl Platform for Os {
    fn fs_type_name(path: &Path) -> Result<String> {
        fs::fs_type_name(path)
    }

    fn disk_space(path: &Path) -> Option<DiskSpace> {
        fs::disk_space(path)
    }

    fn extra_stat(path: &Path) -> Result<ExtraStat> {
        meta::extra_stat(path)
    }

    fn entry_stat(path: &Path, md: &Metadata) -> Result<EntryStat> {
        meta::entry_stat(path, md)
    }

    fn read_dir_stats(dir: &Path) -> std::io::Result<Option<DirListing>> {
        listing::read_dir_stats(dir)
    }

    /// Decodes the WTF-8 the catalog stores, with `/` turned back into `\\`. Bytes
    /// that are not WTF-8 (a corrupt or foreign catalog) decode lossily rather than
    /// through an unchecked conversion.
    fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
        let bytes = common::from_stored_separators(bytes);
        match common::wtf8_to_wide(&bytes) {
            Some(units) => PathBuf::from(OsString::from_wide(&units)),
            None => PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()),
        }
    }

    fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
        meta::set_mode(path, mode)
    }

    /// A directory link for a target that is a directory, a file link otherwise. Needs
    /// Developer Mode or administrator rights; without them the caps probe reports
    /// `symlinks: false` and links go to the sidecar.
    const CLI_INSTALL: CliInstall = CliInstall::UserPath;

    // `nodh.exe` is a console program: a Task Scheduler job that starts it every hour
    // would open a console window every hour.
    const SCHEDULE_JOB: bool = false;

    fn user_path() -> std::io::Result<Option<String>> {
        env::user_path()
    }

    fn set_user_path(value: &str) -> std::io::Result<()> {
        env::set_user_path(value)
    }

    fn create_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
        let resolved = link
            .parent()
            .map_or_else(|| target.to_path_buf(), |parent| parent.join(target));
        if resolved.is_dir() {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        }
    }

    fn read_xattrs(_path: &Path) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }

    fn get_xattr(_path: &Path, _name: &str) -> std::io::Result<Option<Vec<u8>>> {
        Err(unsupported("extended attributes"))
    }

    fn set_xattr(_path: &Path, _name: &str, _value: &[u8]) -> std::io::Result<()> {
        Err(unsupported("extended attributes"))
    }

    fn remove_xattr(_path: &Path, _name: &str) -> std::io::Result<()> {
        Err(unsupported("extended attributes"))
    }

    fn make_socket(_path: &Path) -> std::io::Result<()> {
        Err(unsupported("socket files"))
    }

    fn groups() -> Vec<u32> {
        Vec::new()
    }

    fn hostname() -> Option<String> {
        let mut len = 0u32;
        // SAFETY: a null buffer with length 0 asks for the size, which the call writes
        // to `len`.
        unsafe { GetComputerNameExW(ComputerNameDnsHostname, std::ptr::null_mut(), &raw mut len) };
        let mut buf = vec![0u16; usize::try_from(len).ok()?];
        // SAFETY: `buf` is a live buffer of `len` units, the size the call asked for.
        let ok =
            unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &raw mut len) };
        (ok != 0).then(|| ffi::from_wide(&buf).to_string_lossy().into_owned())
    }

    fn is_rotational(path: &Path) -> bool {
        volumes::is_rotational(path)
    }

    fn volume_uuid(path: &Path) -> Option<String> {
        volumes::volume_uuid(path)
    }

    fn is_internal(path: &Path) -> Option<bool> {
        volumes::is_internal(path)
    }

    fn move_to_trash(path: &Path) -> Result<()> {
        common::move_to_trash(path)
    }

    /// `RECALL_ON_DATA_ACCESS` (`OneDrive` "files on demand") or `OFFLINE`.
    fn is_cloud_placeholder(md: &Metadata) -> bool {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        };
        md.file_attributes() & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_OFFLINE) != 0
    }

    fn set_win_attrs(path: &Path, attrs: u32) -> std::io::Result<bool> {
        meta::set_win_attrs(path, attrs).map(|()| true)
    }

    fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
        let full = path.canonicalize()?;
        Ok(full
            .to_str()
            .and_then(common::strip_verbatim)
            .map_or(full, PathBuf::from))
    }

    fn rename_replace(from: &Path, to: &Path) -> std::io::Result<()> {
        fs::retry_while_busy(|| std::fs::rename(from, to))
    }

    fn remove_file(path: &Path) -> std::io::Result<()> {
        fs::retry_while_busy(|| std::fs::remove_file(path))
    }

    fn try_lock_exclusive(file: &File, path: &Path) -> Result<bool> {
        fs::try_lock_exclusive(file, path)
    }

    /// Always `false` in this version: the caller copies the bytes. `ReFS` and Dev
    /// Drive can clone blocks (`FSCTL_DUPLICATE_EXTENTS_TO_FILE`); add it if the
    /// benchmark shows a gain.
    fn clone_file(_src: &Path, _dst: &Path) -> Result<bool> {
        Ok(false)
    }

    /// Refused: Windows owners are SIDs, not numbers. The caller records the owner as
    /// offloaded.
    fn set_owner(path: &Path, _uid: u32, _gid: u32) -> Result<()> {
        Err(NodhError::destination_io(path, unsupported("POSIX owners")))
    }

    fn set_flags(path: &Path, flags: u32) -> Result<()> {
        meta::set_flags(path, flags)
    }

    fn set_times(
        path: &Path,
        mtime_ns: i128,
        atime_ns: i128,
        btime_ns: Option<i128>,
    ) -> Result<TimesApplied> {
        Ok(meta::set_times(path, mtime_ns, atime_ns, btime_ns))
    }

    /// Always `None`: security descriptors are not backed up in this version.
    fn read_acl(_path: &Path) -> Result<Option<String>> {
        Ok(None)
    }

    /// Refused: the text is a macOS ACL. The caller records it as offloaded.
    fn write_acl(path: &Path, _text: &str) -> Result<()> {
        Err(NodhError::destination_io(path, unsupported("macOS ACLs")))
    }

    fn clear_acl(_path: &Path) -> Result<()> {
        Ok(())
    }

    fn barrier_sync(file: &File) -> std::io::Result<()> {
        fs::barrier_sync(file)
    }

    fn full_sync(path: &Path) -> Result<()> {
        fs::full_sync(path)
    }

    fn data_dir(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
        dirs::data_dir(var)
    }

    fn mounted_volumes() -> Result<Vec<PathBuf>> {
        Ok(dirs::mounted_volumes())
    }

    fn is_volume_path(path: &Path) -> bool {
        dirs::is_volume_path(path)
    }

    fn volume_root(path: &Path) -> Option<PathBuf> {
        dirs::drive_root(path)
    }

    fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
        dirs::reveal_in_file_manager(path)
    }

    fn open_with_default_app(path: &Path) -> std::io::Result<()> {
        dirs::open_with_default_app(path)
    }

    // Not built yet. `nodh.exe` is a console program, so a Task Scheduler job that
    // starts it every hour would open a console window on the desktop every hour.
    fn install_schedule_job(
        _job: &ScheduleJob,
        _var: impl Fn(&str) -> Option<OsString>,
    ) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "scheduled backups are not available on Windows yet",
        ))
    }

    fn remove_schedule_job(_var: impl Fn(&str) -> Option<OsString>) -> std::io::Result<()> {
        Ok(())
    }

    fn schedule_job_installed(_var: impl Fn(&str) -> Option<OsString>) -> bool {
        false
    }

    fn notify(_title: &str, _body: &str) -> std::io::Result<()> {
        Ok(())
    }

    fn on_battery() -> bool {
        false
    }
}
