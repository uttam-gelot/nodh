//! Puts the bundled `nodh` command-line tool on the user's `PATH`.
//!
//! The release build ships `nodh` next to the app binary: in `Contents/MacOS` on macOS,
//! in `/usr/bin` from the Linux `.deb`. That lets someone who installed only the app run
//! `nodh mcp` from an AI tool. Settings offers one action: make a symlink at
//! `~/.local/bin/nodh` that points at the bundled binary. A symlink, not a copy, so an
//! app update also updates the tool.
//!
//! An `AppImage` cannot offer this. It runs from a mount under `/tmp` that goes away when
//! the app quits, so a link into it would break, and Settings reports the tool as not
//! available.
//!
//! `~/.local/bin` needs no administrator password, unlike `/usr/local/bin`. This module
//! never replaces or removes a file that it did not make.
//!
//! Windows has no link. A symlink there needs Developer Mode or administrator rights,
//! and the installer already puts `nodh.exe` in the app folder, so Install adds that
//! folder to the user `PATH` and Remove takes it out. No other `PATH` entry changes.

use crate::errors::AppError;
use nodh_os::{CliInstall, Current, Platform as _};
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

/// Name of the bundled binary and of the link, without the `.exe` Windows adds.
const BIN_NAME: &str = "nodh";

/// How Install works here, for the wording in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CliMethod {
    /// A symlink at `link_path`.
    Symlink,
    /// `bin_dir` added to the user `PATH`.
    UserPath,
}

/// Where the tool is, as Settings shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CliState {
    /// This build has no bundled tool, for example a development build.
    Unavailable,
    /// No file is at the link path.
    NotInstalled,
    /// The link exists and points at this app's tool.
    Installed,
    /// Some other file is at the link path. nodh leaves it alone.
    Conflict,
}

/// The state of the command-line tool, for Settings.
#[derive(Debug, Clone, Serialize)]
pub struct CliInstallStatus {
    /// Where the tool is.
    pub state: CliState,
    /// How Install works on this OS.
    pub method: CliMethod,
    /// The link path, such as `/Users/me/.local/bin/nodh`. With
    /// [`CliMethod::UserPath`], the bundled tool itself.
    pub link_path: String,
    /// The folder that must be on `PATH` for a shell to find `nodh`.
    pub bin_dir: String,
}

/// The paths one install or removal acts on.
#[derive(Debug, Clone)]
pub(crate) struct CliPaths {
    /// The bundled binary.
    pub sidecar: PathBuf,
    /// The symlink to make or remove.
    pub link: PathBuf,
    /// False when a link to `sidecar` would not outlive the app: an `AppImage`.
    pub linkable: bool,
}

impl CliPaths {
    /// The paths for this app and this user.
    pub(crate) fn current() -> Result<Self, AppError> {
        let exe = std::env::current_exe()
            .map_err(|e| AppError::failed("nodh could not find its own app folder.", &e))?;
        let dir = exe
            .parent()
            .ok_or_else(|| AppError::Internal("the app binary has no parent folder".into()))?;
        if Current::CLI_INSTALL == CliInstall::UserPath {
            let sidecar = dir.join(format!("{BIN_NAME}{}", std::env::consts::EXE_SUFFIX));
            return Ok(Self {
                link: sidecar.clone(),
                sidecar,
                linkable: true,
            });
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| AppError::Internal("HOME is not set".into()))?;
        Ok(Self {
            sidecar: dir.join(format!("{BIN_NAME}{}", std::env::consts::EXE_SUFFIX)),
            link: home.join(".local").join("bin").join(BIN_NAME),
            // The AppImage runtime sets `APPIMAGE` to the image file's path.
            linkable: std::env::var_os("APPIMAGE").is_none(),
        })
    }

    /// Whether there is a bundled tool that a link can point at.
    pub(crate) fn has_tool(&self) -> bool {
        self.linkable && self.sidecar.is_file()
    }
}

/// True if `target` is a link that this app made: to this app's tool, or to the tool
/// inside any copy of the app. The second case covers an app that was moved or
/// replaced by an update, so its old link points at a path that changed.
fn is_ours(target: &Path, sidecar: &Path) -> bool {
    target == sidecar || target.ends_with(Path::new("Contents/MacOS").join(BIN_NAME))
}

/// Reads the state of `paths`.
pub(crate) fn status_at(paths: &CliPaths) -> CliInstallStatus {
    let state = if paths.has_tool() {
        match std::fs::read_link(&paths.link) {
            Ok(target) if target == paths.sidecar => CliState::Installed,
            // A link to a moved copy of the app. Install replaces it.
            Ok(target) if is_ours(&target, &paths.sidecar) => CliState::NotInstalled,
            Ok(_) => CliState::Conflict,
            Err(e) if e.kind() == io::ErrorKind::NotFound => CliState::NotInstalled,
            // Not a symlink: a real file or folder is there.
            Err(_) if paths.link.symlink_metadata().is_ok() => CliState::Conflict,
            Err(_) => CliState::NotInstalled,
        }
    } else {
        CliState::Unavailable
    };
    CliInstallStatus {
        state,
        method: CliMethod::Symlink,
        link_path: paths.link.display().to_string(),
        bin_dir: paths
            .link
            .parent()
            .map(|dir| dir.display().to_string())
            .unwrap_or_default(),
    }
}

/// Makes the link at `paths.link`. Does nothing if it is already correct. Replaces a
/// link to an older copy of the app.
///
/// # Errors
///
/// Returns [`AppError::Catalog`] if this build has no bundled tool, if some other
/// file is at the link path, or if the folder or link cannot be made.
pub(crate) fn install_at(paths: &CliPaths) -> Result<CliInstallStatus, AppError> {
    if !paths.has_tool() {
        return Err(unavailable());
    }
    match std::fs::read_link(&paths.link) {
        Ok(target) if target == paths.sidecar => return Ok(status_at(paths)),
        Ok(target) if is_ours(&target, &paths.sidecar) => std::fs::remove_file(&paths.link)
            .map_err(|e| AppError::failed("nodh could not replace its old link.", &e))?,
        Ok(_) => return Err(conflict(&paths.link)),
        Err(_) if paths.link.symlink_metadata().is_ok() => return Err(conflict(&paths.link)),
        Err(_) => {}
    }
    if let Some(dir) = paths.link.parent() {
        std::fs::create_dir_all(dir).map_err(|e| {
            AppError::failed(
                &format!("nodh could not make the folder {}.", dir.display()),
                &e,
            )
        })?;
    }
    Current::create_symlink(&paths.sidecar, &paths.link).map_err(|e| {
        AppError::failed(
            &format!("nodh could not make the link {}.", paths.link.display()),
            &e,
        )
    })?;
    Ok(status_at(paths))
}

/// Removes the link at `paths.link` if this app made it. Does nothing if no file is
/// there.
///
/// # Errors
///
/// Returns [`AppError::Catalog`] if some other file is at the link path, or if the
/// link cannot be removed.
pub(crate) fn uninstall_at(paths: &CliPaths) -> Result<CliInstallStatus, AppError> {
    match std::fs::read_link(&paths.link) {
        Ok(target) if is_ours(&target, &paths.sidecar) => std::fs::remove_file(&paths.link)
            .map_err(|e| AppError::failed("nodh could not remove the link.", &e))?,
        Ok(_) => return Err(conflict(&paths.link)),
        Err(_) if paths.link.symlink_metadata().is_ok() => return Err(conflict(&paths.link)),
        Err(_) => {}
    }
    Ok(status_at(paths))
}

fn unavailable() -> AppError {
    AppError::Catalog {
        message: "This build of nodh has no command-line tool to install. Install the \
                  released app, or install the tool on its own."
            .to_owned(),
        details: None,
    }
}

fn conflict(link: &Path) -> AppError {
    AppError::Catalog {
        message: format!(
            "A different file is at {}. nodh does not replace or remove it. Move it, then \
             try again.",
            link.display()
        ),
        details: None,
    }
}

/// The `PATH` entries of `value`, split on `;` with empty ones dropped.
fn path_entries(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').filter(|entry| !entry.trim().is_empty())
}

/// True if `entry` names `dir`. Windows paths ignore case and a trailing `\`.
fn same_dir(entry: &str, dir: &str) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches(['\\', '/']).to_lowercase();
    norm(entry) == norm(dir)
}

/// `value` with `dir` appended, or `None` if it is already there.
fn with_dir(value: &str, dir: &str) -> Option<String> {
    if path_entries(value).any(|entry| same_dir(entry, dir)) {
        return None;
    }
    Some(
        path_entries(value)
            .chain(std::iter::once(dir))
            .collect::<Vec<_>>()
            .join(";"),
    )
}

/// `value` without `dir`, or `None` if it was not there. Every other entry is kept as
/// written.
fn without_dir(value: &str, dir: &str) -> Option<String> {
    if !path_entries(value).any(|entry| same_dir(entry, dir)) {
        return None;
    }
    Some(
        path_entries(value)
            .filter(|entry| !same_dir(entry, dir))
            .collect::<Vec<_>>()
            .join(";"),
    )
}

/// The folder Windows Install adds to `PATH`: the one holding the bundled tool.
fn app_dir(paths: &CliPaths) -> String {
    paths
        .sidecar
        .parent()
        .map(|dir| dir.display().to_string())
        .unwrap_or_default()
}

fn read_user_path() -> Result<String, AppError> {
    Current::user_path()
        .map(Option::unwrap_or_default)
        .map_err(|e| AppError::failed("nodh could not read your PATH setting.", &e))
}

fn write_user_path(value: &str) -> Result<(), AppError> {
    Current::set_user_path(value)
        .map_err(|e| AppError::failed("nodh could not change your PATH setting.", &e))
}

/// The state with [`CliMethod::UserPath`], given the stored user `PATH`.
fn user_path_status(paths: &CliPaths, user_path: &str) -> CliInstallStatus {
    let dir = app_dir(paths);
    let state = if !paths.has_tool() {
        CliState::Unavailable
    } else if path_entries(user_path).any(|entry| same_dir(entry, &dir)) {
        CliState::Installed
    } else {
        CliState::NotInstalled
    };
    CliInstallStatus {
        state,
        method: CliMethod::UserPath,
        link_path: paths.sidecar.display().to_string(),
        bin_dir: dir,
    }
}

/// Reads the state of the command-line tool.
#[tauri::command]
pub fn get_cli_install_status() -> Result<CliInstallStatus, AppError> {
    let paths = CliPaths::current()?;
    match Current::CLI_INSTALL {
        CliInstall::Symlink => Ok(status_at(&paths)),
        CliInstall::UserPath => Ok(user_path_status(&paths, &read_user_path()?)),
    }
}

/// Puts the bundled command-line tool on `PATH`: a link in `~/.local/bin`, or on
/// Windows the app folder in the user `PATH`.
#[tauri::command]
pub fn install_cli() -> Result<CliInstallStatus, AppError> {
    let paths = CliPaths::current()?;
    match Current::CLI_INSTALL {
        CliInstall::Symlink => install_at(&paths),
        CliInstall::UserPath => {
            if !paths.has_tool() {
                return Err(unavailable());
            }
            let mut value = read_user_path()?;
            if let Some(next) = with_dir(&value, &app_dir(&paths)) {
                write_user_path(&next)?;
                value = next;
            }
            Ok(user_path_status(&paths, &value))
        }
    }
}

/// Undoes [`install_cli`].
#[tauri::command]
pub fn uninstall_cli() -> Result<CliInstallStatus, AppError> {
    let paths = CliPaths::current()?;
    match Current::CLI_INSTALL {
        CliInstall::Symlink => uninstall_at(&paths),
        CliInstall::UserPath => {
            let mut value = read_user_path()?;
            if let Some(next) = without_dir(&value, &app_dir(&paths)) {
                write_user_path(&next)?;
                value = next;
            }
            Ok(user_path_status(&paths, &value))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A temp folder with a fake app and a fake home. Nothing outside it is touched.
    struct Fixture {
        root: PathBuf,
        paths: CliPaths,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("nodh-cli-install-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let macos = root.join("Nodh.app/Contents/MacOS");
            fs::create_dir_all(&macos).unwrap();
            let sidecar = macos.join(BIN_NAME);
            fs::write(&sidecar, b"binary").unwrap();
            let link = root.join("home/.local/bin").join(BIN_NAME);
            Self {
                root,
                paths: CliPaths {
                    sidecar,
                    link,
                    linkable: true,
                },
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn install_links_the_bundled_tool_and_makes_the_folder() {
        let f = Fixture::new("install");
        assert_eq!(status_at(&f.paths).state, CliState::NotInstalled);
        let status = install_at(&f.paths).unwrap();
        assert_eq!(status.state, CliState::Installed);
        assert_eq!(fs::read_link(&f.paths.link).unwrap(), f.paths.sidecar);
        assert_eq!(install_at(&f.paths).unwrap().state, CliState::Installed);
    }

    #[test]
    fn install_without_a_bundled_tool_is_refused() {
        let f = Fixture::new("unavailable");
        fs::remove_file(&f.paths.sidecar).unwrap();
        assert_eq!(status_at(&f.paths).state, CliState::Unavailable);
        assert!(install_at(&f.paths).is_err());
        assert!(f.paths.link.symlink_metadata().is_err());
    }

    #[test]
    fn an_appimage_tool_is_not_linked() {
        // The tool sits in the AppImage's mount, which goes away when the app quits.
        let mut f = Fixture::new("appimage");
        f.paths.linkable = false;
        assert_eq!(status_at(&f.paths).state, CliState::Unavailable);
        assert!(install_at(&f.paths).is_err());
        assert!(f.paths.link.symlink_metadata().is_err());
    }

    #[test]
    fn a_file_that_nodh_did_not_make_is_never_replaced_or_removed() {
        let f = Fixture::new("conflict");
        fs::create_dir_all(f.paths.link.parent().unwrap()).unwrap();
        fs::write(&f.paths.link, b"someone else's nodh").unwrap();
        assert_eq!(status_at(&f.paths).state, CliState::Conflict);
        assert!(install_at(&f.paths).is_err());
        assert!(uninstall_at(&f.paths).is_err());
        assert_eq!(fs::read(&f.paths.link).unwrap(), b"someone else's nodh");
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_link_to_some_other_program_is_left_alone() {
        let f = Fixture::new("foreign-link");
        fs::create_dir_all(f.paths.link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("/usr/bin/true", &f.paths.link).unwrap();
        assert!(install_at(&f.paths).is_err());
        assert!(uninstall_at(&f.paths).is_err());
        assert_eq!(
            fs::read_link(&f.paths.link).unwrap(),
            Path::new("/usr/bin/true")
        );
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_link_to_a_moved_copy_of_the_app_is_replaced() {
        let f = Fixture::new("moved");
        fs::create_dir_all(f.paths.link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("/Old/Nodh.app/Contents/MacOS/nodh", &f.paths.link).unwrap();
        assert_eq!(install_at(&f.paths).unwrap().state, CliState::Installed);
        assert_eq!(fs::read_link(&f.paths.link).unwrap(), f.paths.sidecar);
    }

    #[test]
    fn uninstall_removes_only_the_link() {
        let f = Fixture::new("uninstall");
        install_at(&f.paths).unwrap();
        assert_eq!(
            uninstall_at(&f.paths).unwrap().state,
            CliState::NotInstalled
        );
        assert!(f.paths.sidecar.is_file(), "the bundled tool was removed");
        assert_eq!(
            uninstall_at(&f.paths).unwrap().state,
            CliState::NotInstalled
        );
    }

    #[test]
    fn the_app_folder_is_added_to_path_once() {
        let dir = r"C:\Users\me\AppData\Local\Nodh";
        let start = r"%USERPROFILE%\bin;C:\Tools";
        let added = with_dir(start, dir).unwrap();
        assert_eq!(added, format!(r"%USERPROFILE%\bin;C:\Tools;{dir}"));
        assert_eq!(with_dir(&added, dir), None);
        assert_eq!(with_dir(&added.to_uppercase(), &format!(r"{dir}\")), None);
        assert_eq!(with_dir("", dir).as_deref(), Some(dir));
    }

    #[test]
    fn remove_takes_out_only_the_app_folder() {
        let dir = r"C:\Users\me\AppData\Local\Nodh";
        let value = format!(r"C:\Tools;;{}\;%USERPROFILE%\bin", dir.to_lowercase());
        assert_eq!(
            without_dir(&value, dir).as_deref(),
            Some(r"C:\Tools;%USERPROFILE%\bin")
        );
        assert_eq!(without_dir(r"C:\Tools", dir), None);
    }

    #[test]
    fn the_path_status_reads_installed_from_the_entries() {
        let f = Fixture::new("user-path");
        let dir = app_dir(&f.paths);
        assert_eq!(
            user_path_status(&f.paths, "C:\\Tools").state,
            CliState::NotInstalled
        );
        let status = user_path_status(&f.paths, &format!("C:\\Tools;{dir}"));
        assert_eq!(status.state, CliState::Installed);
        assert_eq!(status.method, CliMethod::UserPath);
        assert_eq!(status.bin_dir, dir);
    }
}
