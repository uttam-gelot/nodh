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

use crate::errors::AppError;
use nodh_os::{Current, Platform as _};
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

/// Name of the bundled binary and of the link.
const BIN_NAME: &str = "nodh";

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
    /// The link path, such as `/Users/me/.local/bin/nodh`.
    pub link_path: String,
    /// The folder of the link. It must be on `PATH` for a shell to find `nodh`.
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
    fn current() -> Result<Self, AppError> {
        let exe = std::env::current_exe()
            .map_err(|e| AppError::failed("nodh could not find its own app folder.", &e))?;
        let dir = exe
            .parent()
            .ok_or_else(|| AppError::Internal("the app binary has no parent folder".into()))?;
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| AppError::Internal("HOME is not set".into()))?;
        Ok(Self {
            sidecar: dir.join(BIN_NAME),
            link: home.join(".local").join("bin").join(BIN_NAME),
            // The AppImage runtime sets `APPIMAGE` to the image file's path.
            linkable: std::env::var_os("APPIMAGE").is_none(),
        })
    }

    /// Whether there is a bundled tool that a link can point at.
    fn has_tool(&self) -> bool {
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
        message: "This build of nodh cannot link the command-line tool. Install the macOS \
                  app or the Linux .deb package, or install the tool on its own."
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

/// Reads the state of the command-line tool.
#[tauri::command]
pub fn get_cli_install_status() -> Result<CliInstallStatus, AppError> {
    Ok(status_at(&CliPaths::current()?))
}

/// Links the bundled command-line tool into `~/.local/bin`.
#[tauri::command]
pub fn install_cli() -> Result<CliInstallStatus, AppError> {
    install_at(&CliPaths::current()?)
}

/// Removes the link that [`install_cli`] made.
#[tauri::command]
pub fn uninstall_cli() -> Result<CliInstallStatus, AppError> {
    uninstall_at(&CliPaths::current()?)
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
}
