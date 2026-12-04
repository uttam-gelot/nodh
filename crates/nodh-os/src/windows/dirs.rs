//! Where `nodh` keeps its state on Windows, which drives count as volumes, and how it
//! opens Explorer.

use super::ffi::{from_wide, volume_root, wide};
use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitStatus};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// `%LOCALAPPDATA%\nodh`. Local, not roaming: the catalog describes this machine's
/// drives and can grow large.
pub fn data_dir(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(local) = var("LOCALAPPDATA").map(PathBuf::from)
        && local.is_absolute()
    {
        return local.join("nodh");
    }
    var("USERPROFILE").map_or_else(
        || std::env::temp_dir().join("nodh"),
        |home| {
            PathBuf::from(home)
                .join("AppData")
                .join("Local")
                .join("nodh")
        },
    )
}

/// The system drive, such as `C:`, which is never offered as a backup volume.
fn system_drive() -> Option<String> {
    std::env::var("SystemDrive").ok().map(|d| d.to_uppercase())
}

/// The fixed and removable drive roots, without the system drive, in letter order.
pub fn mounted_volumes() -> Vec<PathBuf> {
    let system = system_drive();
    // SAFETY: takes no arguments and returns a bit mask.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for (bit, letter) in (b'A'..=b'Z').enumerate() {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let drive = format!("{}:", char::from(letter));
        if system.as_deref() == Some(drive.as_str()) {
            continue;
        }
        let root: Vec<u16> = format!("{drive}\\").encode_utf16().chain([0]).collect();
        // SAFETY: `root` is NUL-terminated.
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        if kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE {
            out.push(PathBuf::from(format!("{drive}\\")));
        }
    }
    out
}

/// Whether `path` is the root of a volume other than the system drive: `E:\`, or a
/// folder a volume is mounted on.
pub fn is_volume_path(path: &Path) -> bool {
    let Ok(root) = volume_root(path) else {
        return false;
    };
    let root = from_wide(&root);
    let same = |a: &Path, b: &Path| {
        let norm = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
        norm(a) == norm(b)
    };
    if !same(&root, path) {
        return false;
    }
    let is_system = matches!(path.components().next(), Some(Component::Prefix(prefix))
        if system_drive().is_some_and(|d| prefix.as_os_str().to_string_lossy().eq_ignore_ascii_case(&d)));
    !is_system
}

/// Opens Explorer with `path` selected.
///
/// `raw_arg`, because Explorer parses `/select,"<path>"` itself and the standard
/// quoting would break a path with spaces. Explorer exits with 1 even on success, so
/// callers must not treat the status as an error report.
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<ExitStatus> {
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .status()
}

/// `ShellExecuteW` with the `open` verb: Windows starts the app registered for the
/// file's type. Unlike `cmd /c start`, no shell parses the path, so `&` or `^` in a
/// file name is safe.
pub fn open_with_default_app(path: &Path) -> std::io::Result<()> {
    let verb = wide(std::ffi::OsStr::new("open"));
    let file = wide(path.as_os_str());
    // SAFETY: `verb` and `file` are NUL-terminated UTF-16 buffers that outlive the
    // call. The null window, parameters and directory are documented as optional.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value above 32 on success, and an error code otherwise.
    if result as isize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "Windows could not open {} (ShellExecute error {})",
            path.display(),
            result as isize
        )))
    }
}
