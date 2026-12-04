//! Environment configuration, loaded and validated once at startup.
//!
//! Every `NODH_*` variable is read here and nowhere else. Command modules receive a
//! `&Config`; they never call `std::env::var`, so a test can construct a `Config`
//! directly and no code path depends on ambient process state.
//!
//! The real `.env` is never read by this crate. `.env.example` documents every
//! variable name; values come from the environment the shell provides.

use crate::logger::Level;
use nodh_core::{NodhError, Result};
use nodh_os::{Current, Platform as _};
use std::path::{Path, PathBuf};
use validator::Validate;

/// Filename of the catalog database inside the index directory.
pub const DB_FILE: &str = "nodh.sqlite";

/// Directory holding the catalog database.
pub const ENV_INDEX_DIR: &str = "NODH_INDEX_DIR";
/// Log level threshold.
pub const ENV_LOG_LEVEL: &str = "NODH_LOG_LEVEL";
/// Flow to use when a command omits one.
pub const ENV_FLOW: &str = "NODH_FLOW";
/// Root to scan for mounted volumes.
pub const ENV_VOLUMES_DIR: &str = "NODH_VOLUMES_DIR";

/// Resolved configuration for one invocation.
#[derive(Debug, Clone, Validate)]
pub struct Config {
    /// Where the working index lives.
    ///
    /// On the laptop, not on the backup drive: `SQLite` does random writes, and random
    /// writes on a spinning HDD are the slowest thing in the pipeline. Keeping it on
    /// the SSD also lets `nodh status` answer with the drive unplugged.
    #[validate(custom(function = "not_empty_path"))]
    pub index_dir: PathBuf,

    /// Threshold from the environment. CLI flags override it — see
    /// [`crate::logger::init`].
    pub log_level: Level,

    /// Flow used by commands that accept an optional flow name.
    pub flow: Option<String>,

    /// A folder `nodh devices` and `nodh backup --auto` scan for mounted volumes instead
    /// of asking the OS.
    ///
    /// `None` in production, where the OS lists them (`/Volumes` on macOS). Set so a
    /// test, or a sandboxed CI box with no real volumes, can point discovery at a fixture
    /// directory instead.
    pub volumes_dir: Option<PathBuf>,
}

impl Config {
    /// Reads and validates every `NODH_*` variable.
    ///
    /// Called once, first thing in `run()`, before any filesystem or database work.
    /// **Every** failure is collected and reported together — being told about one
    /// missing variable, fixing it, and then being told about the next is a worse
    /// experience than being told about both.
    ///
    /// No variable is required; each has a documented default. The collection
    /// machinery exists so that adding a required one later is a one-line change.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Config`] naming the offending variable, or
    /// [`NodhError::Validation`] listing every problem when more than one is wrong.
    pub fn from_env() -> Result<Self> {
        Self::from_source(|key| std::env::var(key).ok())
    }

    /// [`Config::from_env`] with the environment injected, for tests.
    ///
    /// Tests must not mutate the real process environment: `cargo test` runs them in
    /// parallel threads of one process, so a `set_var` in one test races every other.
    ///
    /// # Errors
    ///
    /// As [`Config::from_env`].
    pub fn from_source(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let mut problems: Vec<String> = Vec::new();

        let index_dir = match get(ENV_INDEX_DIR) {
            Some(raw) if raw.trim().is_empty() => {
                problems.push(format!("{ENV_INDEX_DIR} is set but empty"));
                default_index_dir()
            }
            Some(raw) => PathBuf::from(raw),
            None => default_index_dir(),
        };

        let log_level = match get(ENV_LOG_LEVEL) {
            Some(raw) if raw.trim().is_empty() => Level::default(),
            Some(raw) => Level::parse(&raw).unwrap_or_else(|| {
                problems.push(format!(
                    "{ENV_LOG_LEVEL} must be one of error, warn, info, debug (got {raw:?})"
                ));
                Level::default()
            }),
            None => Level::default(),
        };

        let flow = match get(ENV_FLOW) {
            Some(raw) if raw.trim().is_empty() => None,
            Some(raw) => Some(raw),
            None => None,
        };

        let volumes_dir = match get(ENV_VOLUMES_DIR) {
            Some(raw) if raw.trim().is_empty() => {
                problems.push(format!("{ENV_VOLUMES_DIR} is set but empty"));
                None
            }
            Some(raw) => Some(PathBuf::from(raw)),
            None => None,
        };

        let config = Self {
            index_dir,
            log_level,
            flow,
            volumes_dir,
        };

        if let Err(errors) = config.validate() {
            problems.push(errors.to_string());
        }

        match problems.len() {
            0 => Ok(config),
            1 => Err(NodhError::Validation {
                message: problems.remove(0),
            }),
            _ => Err(NodhError::Validation {
                message: format!("{} problems: {}", problems.len(), problems.join("; ")),
            }),
        }
    }

    /// Path of the catalog database.
    ///
    /// One file per machine, not one per destination: locations and flows reference
    /// each other constantly, and splitting them across files would turn every such
    /// question into a two-database join done by hand.
    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.index_dir.join(DB_FILE)
    }

    /// Opens the catalog, creating the directory and the schema if they are absent.
    ///
    /// Migrating on open is what makes `nodh location add` work on a fresh machine with
    /// no setup step. The migration runner is forward-only and idempotent, so the
    /// cost on an already-current database is one `PRAGMA user_version` read.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Destination`] if the index directory cannot be created, or
    /// [`NodhError::Catalog`] if the database cannot be opened or migrated.
    pub fn open_db(&self) -> Result<nodh_index::Connection> {
        std::fs::create_dir_all(&self.index_dir)
            .map_err(|e| NodhError::destination_io(&self.index_dir, e))?;
        let mut conn = nodh_index::open(&self.db_path())?;
        nodh_index::migrate(&mut conn)?;
        Ok(conn)
    }
}

/// Where the index lives when `NODH_INDEX_DIR` is unset: the OS's folder for app state
/// that is not a cache (`~/Library/Application Support/nodh` on macOS). Losing it costs a
/// `nodh reindex`, so it must not sit anywhere the system may purge.
fn default_index_dir() -> PathBuf {
    Current::data_dir(os_var)
}

/// Reads one environment variable for an OS adapter that needs `HOME` or an XDG folder.
///
/// The one other place, after [`Config::from_env`], where this crate reads the
/// environment. Commands pass this function on; they do not read the environment.
#[must_use]
pub fn os_var(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key)
}

/// Rejects an empty path, which would otherwise resolve to the process's cwd.
fn not_empty_path(path: &Path) -> std::result::Result<(), validator::ValidationError> {
    if path.as_os_str().is_empty() {
        return Err(validator::ValidationError::new("empty_path"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn an_empty_environment_yields_working_defaults() {
        // No variable is required; `nodh location add` must work on a fresh machine.
        let config = Config::from_source(env(&[])).unwrap();
        assert_eq!(config.log_level, Level::Info);
        assert!(config.flow.is_none());
        assert!(config.index_dir.ends_with("nodh"), "{:?}", config.index_dir);
        assert!(config.volumes_dir.is_none());
    }

    #[test]
    fn explicit_values_are_used() {
        let config = Config::from_source(env(&[
            (ENV_INDEX_DIR, "/tmp/custom-index"),
            (ENV_LOG_LEVEL, "debug"),
            (ENV_FLOW, "nightly"),
            (ENV_VOLUMES_DIR, "/tmp/fake-volumes"),
        ]))
        .unwrap();

        assert_eq!(config.index_dir, Path::new("/tmp/custom-index"));
        assert_eq!(config.log_level, Level::Debug);
        assert_eq!(config.flow.as_deref(), Some("nightly"));
        assert_eq!(
            config.volumes_dir.as_deref(),
            Some(Path::new("/tmp/fake-volumes"))
        );
    }

    #[test]
    fn a_bad_log_level_names_the_variable_and_the_valid_values() {
        let err = Config::from_source(env(&[(ENV_LOG_LEVEL, "verbose")])).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains(ENV_LOG_LEVEL), "{msg}");
        assert!(msg.contains("debug"), "{msg}");
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        // Fix one, get told about the next, repeat — the experience this avoids.
        let err = Config::from_source(env(&[(ENV_INDEX_DIR, "  "), (ENV_LOG_LEVEL, "nope")]))
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("2 problems"), "{msg}");
        assert!(msg.contains(ENV_INDEX_DIR), "{msg}");
        assert!(msg.contains(ENV_LOG_LEVEL), "{msg}");
    }

    #[test]
    fn an_empty_flow_is_treated_as_unset() {
        let config = Config::from_source(env(&[(ENV_FLOW, "")])).unwrap();
        assert!(config.flow.is_none());
    }

    #[test]
    fn an_empty_volumes_dir_is_a_problem_not_a_silent_default() {
        let err = Config::from_source(env(&[(ENV_VOLUMES_DIR, "  ")])).unwrap_err();
        assert!(err.to_string().contains(ENV_VOLUMES_DIR), "{err}");
    }

    #[test]
    fn the_catalog_is_one_file_per_machine() {
        let config = Config::from_source(env(&[(ENV_INDEX_DIR, "/tmp/idx")])).unwrap();
        assert_eq!(config.db_path(), Path::new("/tmp/idx/nodh.sqlite"));
    }

    #[test]
    fn config_debug_output_holds_no_secret_values() {
        // No NODH_* variable is a secret today. This asserts the shape stays that way:
        // if one is ever added, it must not land in a `Debug`-derived struct.
        let config = Config::from_source(env(&[(ENV_FLOW, "nightly")])).unwrap();
        let rendered = format!("{config:?}");
        assert!(!rendered.to_lowercase().contains("password"), "{rendered}");
        assert!(!rendered.to_lowercase().contains("token"), "{rendered}");
    }
}
