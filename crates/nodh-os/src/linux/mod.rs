//! The Linux adapter.
//!
//! Mount facts come from `/proc/self/mountinfo` and device facts from `/sys`, so nothing
//! here spawns a process. `FICLONE` gives copy-on-write on Btrfs and XFS,
//! `sync_file_range` and `syncfs` give durability, and the parts every Unix shares come
//! from `unix.rs`.
//!
//! Linux has no BSD flags and no settable birthtime, and its POSIX ACLs travel with the
//! extended attributes (`system.posix_acl_access`), so the flag, birthtime and ACL calls
//! report "nothing here" rather than failing.

mod dirs;
mod fs;
mod meta;
mod mountinfo;
mod schedule;
mod volumes;

use crate::types::{DiskSpace, EntryStat, ExtraStat, ScheduleJob, TimesApplied};
use crate::{Platform, unix};
use nodh_core::{NodhError, Result};
use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::path::{Path, PathBuf};

/// The Linux implementation of [`Platform`].
#[derive(Debug, Clone, Copy)]
pub struct Os;

impl Platform for Os {
    const NATIVE_FS: Option<&'static str> = Some("ext4");

    fn fs_type_name(path: &Path) -> Result<String> {
        fs::fs_type_name(path)
    }

    fn disk_space(path: &Path) -> Option<DiskSpace> {
        fs::disk_space(path)
    }

    fn extra_stat(path: &Path) -> Result<ExtraStat> {
        meta::extra_stat(path)
    }

    fn entry_stat(_path: &Path, md: &Metadata) -> Result<EntryStat> {
        Ok(unix::entry_stat(md))
    }

    fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
        unix::path_from_bytes(bytes)
    }

    fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
        unix::set_mode(path, mode)
    }

    fn open_to_others(path: &Path) -> std::io::Result<bool> {
        unix::open_to_others(path)
    }

    fn create_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
        unix::create_symlink(target, link)
    }

    fn read_xattrs(path: &Path) -> Vec<(String, Vec<u8>)> {
        unix::read_xattrs(path)
    }

    fn get_xattr(path: &Path, name: &str) -> std::io::Result<Option<Vec<u8>>> {
        unix::get_xattr(path, name)
    }

    fn set_xattr(path: &Path, name: &str, value: &[u8]) -> std::io::Result<()> {
        unix::set_xattr(path, name, value)
    }

    fn remove_xattr(path: &Path, name: &str) -> std::io::Result<()> {
        unix::remove_xattr(path, name)
    }

    fn make_socket(path: &Path) -> std::io::Result<()> {
        unix::make_socket(path)
    }

    fn groups() -> Vec<u32> {
        unix::groups()
    }

    fn hostname() -> Option<String> {
        unix::hostname()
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
        crate::common::move_to_trash(path)
    }

    fn create_private(path: &Path) -> std::io::Result<File> {
        unix::create_private(path)
    }

    fn try_lock_exclusive(file: &File, path: &Path) -> Result<bool> {
        unix::try_lock_exclusive(file, path)
    }

    fn clone_file(src: &Path, dst: &Path) -> Result<bool> {
        fs::clone_file(src, dst)
    }

    fn set_owner(path: &Path, uid: u32, gid: u32) -> Result<()> {
        unix::set_owner(path, uid, gid)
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
        meta::set_times(path, mtime_ns, atime_ns, btime_ns)
    }

    /// Always `None`: a POSIX ACL is the `system.posix_acl_access` extended attribute,
    /// and the xattr copy carries it.
    fn read_acl(_path: &Path) -> Result<Option<String>> {
        Ok(None)
    }

    /// Refused: the text is a macOS extended ACL, which Linux cannot store. The caller
    /// records the ACL as offloaded.
    fn write_acl(path: &Path, _text: &str) -> Result<()> {
        Err(NodhError::destination_io(
            path,
            std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Linux cannot store a macOS ACL",
            ),
        ))
    }

    /// Nothing to clear: no ACL here is kept outside the extended attributes.
    fn clear_acl(_path: &Path) -> Result<()> {
        Ok(())
    }

    fn barrier_sync(file: &File) -> std::io::Result<()> {
        fs::barrier_sync(file)
    }

    fn start_writeback(file: &File) -> std::io::Result<()> {
        fs::start_writeback(file)
    }

    /// Measured in Docker on 50,000 small files: 1.86 s with each copy thread waiting
    /// for its own file, 1.54 s with 2 wait threads, 1.67 s with 4.
    const BACKGROUND_WAITS: usize = 2;

    const FLUSHES_VOLUME: bool = true;

    /// `syncfs` already writes every dirty file on the filesystem, not only those that
    /// had a barrier.
    fn flush_volume(path: &Path) -> Result<()> {
        fs::full_sync(path)
    }

    fn full_sync(path: &Path) -> Result<()> {
        fs::full_sync(path)
    }

    fn data_dir(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
        dirs::data_dir(var)
    }

    fn mounted_volumes() -> Result<Vec<PathBuf>> {
        dirs::mounted_volumes()
    }

    fn is_volume_path(path: &Path) -> bool {
        dirs::is_volume_path(path)
    }

    fn volume_root(path: &Path) -> Option<PathBuf> {
        dirs::volume_root(path)
    }

    fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
        dirs::reveal_in_file_manager(path)
    }

    fn open_with_default_app(path: &Path) -> std::io::Result<()> {
        dirs::open_with_default_app(path)
    }

    fn install_schedule_job(
        job: &ScheduleJob,
        var: impl Fn(&str) -> Option<OsString>,
    ) -> std::io::Result<()> {
        schedule::install(job, var)
    }

    fn remove_schedule_job(var: impl Fn(&str) -> Option<OsString>) -> std::io::Result<()> {
        schedule::remove(var)
    }

    fn schedule_job_installed(var: impl Fn(&str) -> Option<OsString>) -> bool {
        schedule::installed(var)
    }

    fn notify(title: &str, body: &str) -> std::io::Result<()> {
        dirs::notify(title, body)
    }

    fn on_battery() -> bool {
        schedule::on_battery()
    }
}
