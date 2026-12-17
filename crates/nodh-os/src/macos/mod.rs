//! The macOS adapter.
//!
//! The code here is what `nodh-fs-local/src/sys.rs` held before the move, unchanged:
//! `statfs` for the filesystem type, `lstat` for BSD flags and the birthtime,
//! `clonefile` for copy-on-write, the extended-ACL calls, `F_BARRIERFSYNC` and
//! `F_FULLFSYNC` for durability, and `diskutil` for volume facts.

mod acl;
mod dirs;
mod fs;
mod meta;
mod schedule;
mod volumes;

use crate::types::{DiskSpace, EntryStat, ExtraStat, ScheduleJob, TimesApplied};
use crate::{Platform, unix};
use nodh_core::Result;
use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::path::{Path, PathBuf};

/// The macOS implementation of [`Platform`].
#[derive(Debug, Clone, Copy)]
pub struct Os;

impl Platform for Os {
    const NATIVE_FS: Option<&'static str> = Some("APFS");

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

    fn read_acl(path: &Path) -> Result<Option<String>> {
        acl::read_acl(path)
    }

    fn write_acl(path: &Path, text: &str) -> Result<()> {
        acl::write_acl(path, text)
    }

    fn clear_acl(path: &Path) -> Result<()> {
        acl::clear_acl(path)
    }

    fn barrier_sync(file: &File) -> std::io::Result<()> {
        fs::barrier_sync(file)
    }

    const FLUSHES_VOLUME: bool = true;

    fn flush_volume(path: &Path) -> Result<()> {
        fs::flush_volume(path)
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
