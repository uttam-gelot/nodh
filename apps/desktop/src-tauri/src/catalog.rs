//! Catalog path resolution and non-destructive state inspection for the desktop app.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use nodh_index::migrations::{latest_version, user_version};
use nodh_os::{Current, Platform as _};

use crate::{dto::CatalogState, errors::AppError};

const DB_FILE: &str = "nodh.sqlite";

/// Resolves the catalog directory without reading dotenv files or creating anything.
///
/// `env_override` (`NODH_INDEX_DIR`) wins. Otherwise the OS's data folder, found through
/// `var`, the same one the CLI uses, so both open one catalog.
#[must_use]
pub fn index_dir(
    env_override: Option<&Path>,
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> PathBuf {
    env_override.map_or_else(|| Current::data_dir(var), Path::to_path_buf)
}

/// Resolves the catalog file using the process environment only.
#[must_use]
pub fn catalog_path() -> PathBuf {
    let override_dir = std::env::var_os("NODH_INDEX_DIR").map(PathBuf::from);
    index_dir(override_dir.as_deref(), |key| std::env::var_os(key)).join(DB_FILE)
}

/// Serializes catalog upgrades. The bootstrap and the catalog query ask for the state
/// at the same time when the app starts, and both may find the catalog behind.
static UPGRADE: Mutex<()> = Mutex::new(());

/// Reads catalog state. Never creates the catalog.
///
/// A catalog an older nodh created is upgraded in place, as the CLI does on every open.
/// Otherwise the screens would query columns the file does not have yet, and the
/// dashboard would ask the user to set up a catalog that already holds their Flows.
/// Migrations only add, so the upgrade loses nothing.
pub fn state() -> CatalogState {
    state_at(&catalog_path())
}

fn state_at(path: &Path) -> CatalogState {
    if !path.exists() {
        return CatalogState::missing();
    }

    let mut connection = match nodh_index::open(path) {
        Ok(connection) => connection,
        Err(error) => return CatalogState::error(error.to_string(), Some(path.to_path_buf())),
    };

    match user_version(&connection) {
        Ok(0) => CatalogState::uninitialized(),
        Ok(version) if version < latest_version() => upgrade(&mut connection, path),
        Ok(version) if version == latest_version() => CatalogState::ready(),
        Ok(version) => CatalogState::error(
            format!(
                "This catalog uses schema version {version}, but this version of nodh supports up to {}.",
                latest_version()
            ),
            Some(path.to_path_buf()),
        ),
        Err(error) => CatalogState::error(error.to_string(), Some(path.to_path_buf())),
    }
}

/// Applies the migrations an existing catalog is missing.
fn upgrade(connection: &mut nodh_index::Connection, path: &Path) -> CatalogState {
    let _guard = UPGRADE.lock().unwrap_or_else(PoisonError::into_inner);
    // `migrate` reads the version again, so a second caller that waited here does nothing.
    match nodh_index::migrate(connection) {
        Ok(()) => CatalogState::ready(),
        Err(error) => CatalogState::error(
            format!("nodh could not upgrade the catalog: {error}"),
            Some(path.to_path_buf()),
        ),
    }
}

/// Creates or upgrades the catalog, then returns its current state.
pub fn initialize() -> Result<CatalogState, AppError> {
    let path = catalog_path();
    let parent = path.parent().ok_or_else(|| AppError::Catalog {
        message: "nodh could not determine where to create its catalog.".to_owned(),
        details: None,
    })?;

    std::fs::create_dir_all(parent).map_err(|error| {
        AppError::failed(
            &format!(
                "nodh could not create the catalog folder {}.",
                parent.display()
            ),
            &error,
        )
    })?;

    let mut connection = nodh_index::open(&path)
        .map_err(|error| AppError::failed("nodh could not open the catalog.", &error))?;

    nodh_index::migrate(&mut connection).map_err(|error| {
        AppError::failed("nodh could not initialize the catalog schema.", &error)
    })?;

    Ok(CatalogState::ready())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::CatalogStatus;

    use std::ffi::OsString;

    fn home(key: &str) -> Option<OsString> {
        (key == "HOME").then(|| OsString::from("/Users/test"))
    }

    #[test]
    fn uses_the_os_data_dir_when_no_override_exists() {
        assert_eq!(index_dir(None, home), Current::data_dir(home));
    }

    #[test]
    fn environment_override_wins_over_home() {
        assert_eq!(
            index_dir(Some(Path::new("/tmp/custom-nodh")), home),
            PathBuf::from("/tmp/custom-nodh")
        );
    }

    #[test]
    fn falls_back_to_the_os_fallback_without_home() {
        // The fallback folder is per OS (`/tmp/nodh`, or `%TEMP%\nodh` on Windows), and
        // nodh-os tests each one.
        assert_eq!(index_dir(None, |_| None), Current::data_dir(|_| None));
    }

    /// A catalog file in its own temp folder, removed on drop.
    struct TempCatalog(PathBuf);

    impl TempCatalog {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("nodh-desktop-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> PathBuf {
            self.0.join(DB_FILE)
        }
    }

    impl Drop for TempCatalog {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn a_catalog_from_an_older_nodh_is_upgraded_and_ready() {
        let dir = TempCatalog::new("upgrade");
        let path = dir.path();
        let mut conn = nodh_index::open(&path).unwrap();
        nodh_index::migrate(&mut conn).unwrap();
        // Roll the file back to the schema before the newest migration.
        conn.execute_batch(
            "ALTER TABLE locations DROP COLUMN space_total;
             ALTER TABLE locations DROP COLUMN space_free;
             ALTER TABLE locations DROP COLUMN space_seen_at;",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", latest_version() - 1)
            .unwrap();
        drop(conn);

        assert!(matches!(state_at(&path).status, CatalogStatus::Ready));

        let conn = nodh_index::open(&path).unwrap();
        assert_eq!(user_version(&conn).unwrap(), latest_version());
        conn.prepare("SELECT space_total, space_free, space_seen_at FROM locations")
            .unwrap();
    }

    #[test]
    fn an_empty_catalog_file_still_needs_setup() {
        let dir = TempCatalog::new("empty");
        let path = dir.path();
        drop(nodh_index::open(&path).unwrap());

        assert!(matches!(
            state_at(&path).status,
            CatalogStatus::Uninitialized
        ));
    }
}
