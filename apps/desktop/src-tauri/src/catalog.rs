//! Catalog path resolution and non-destructive state inspection for the desktop app.

use std::path::{Path, PathBuf};

use nodh_index::migrations::{latest_version, user_version};

use crate::{dto::CatalogState, errors::AppError};

const DB_FILE: &str = "nodh.sqlite";

/// Resolves the catalog directory without reading dotenv files or creating anything.
#[must_use]
pub fn index_dir(env_override: Option<&Path>, home: Option<&Path>) -> PathBuf {
    env_override.map_or_else(
        || {
            home.map_or_else(
                || PathBuf::from("/tmp/nodh"),
                |home| {
                    home.join("Library")
                        .join("Application Support")
                        .join("nodh")
                },
            )
        },
        Path::to_path_buf,
    )
}

/// Resolves the catalog file using the process environment only.
#[must_use]
pub fn catalog_path() -> PathBuf {
    let override_dir = std::env::var_os("NODH_INDEX_DIR").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    index_dir(override_dir.as_deref(), home.as_deref()).join(DB_FILE)
}

/// Reads catalog state without creating the catalog or applying migrations.
pub fn state() -> CatalogState {
    let path = catalog_path();
    if !path.exists() {
        return CatalogState::missing();
    }

    let connection = match nodh_index::open(&path) {
        Ok(connection) => connection,
        Err(error) => return CatalogState::error(error.to_string(), Some(path)),
    };

    match user_version(&connection) {
        Ok(0) => CatalogState::uninitialized(),
        Ok(version) if version < latest_version() => CatalogState::uninitialized(),
        Ok(version) if version == latest_version() => CatalogState::ready(),
        Ok(version) => CatalogState::error(
            format!(
                "This catalog uses schema version {version}, but this version of nodh supports up to {}.",
                latest_version()
            ),
            Some(path),
        ),
        Err(error) => CatalogState::error(error.to_string(), Some(path)),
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

    #[test]
    fn uses_macos_default_when_no_override_exists() {
        assert_eq!(
            index_dir(None, Some(Path::new("/Users/test"))),
            PathBuf::from("/Users/test/Library/Application Support/nodh")
        );
    }

    #[test]
    fn environment_override_wins_over_home() {
        assert_eq!(
            index_dir(
                Some(Path::new("/tmp/custom-nodh")),
                Some(Path::new("/Users/test"))
            ),
            PathBuf::from("/tmp/custom-nodh")
        );
    }

    #[test]
    fn falls_back_to_tmp_without_home() {
        assert_eq!(index_dir(None, None), PathBuf::from("/tmp/nodh"));
    }
}
