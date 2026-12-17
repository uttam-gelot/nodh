//! Resolves S3 access credentials from a per-location env-var prefix.
//!
//! [`nodh_core::S3Config::credential_env`] names a prefix, not a single variable: S3 auth
//! needs both an access-key id and a secret, and a fixed pair like `AWS_ACCESS_KEY_ID`
//! couldn't disambiguate two locations backed by different providers. `{prefix}
//! _ACCESS_KEY_ID` and `{prefix}_SECRET_ACCESS_KEY` are read instead, so each location's
//! credentials live under names the location itself chose at `nodh location add` time.
//! `{prefix}_SESSION_TOKEN` is read too when it is set, for temporary credentials.
//!
//! A backup that the operating system starts, and an app opened from the Dock, do not get
//! the variables of a shell. For them the same names are read from a file of `NAME=value`
//! lines, [`FILE_NAME`] in the folder of the catalog. `nodh` only reads that file. It does
//! not write keys to it, to the catalog or to the scheduled job.

use nodh_core::{NodhError, Result};
use nodh_os::{Current, Platform as _};
use s3::creds::Credentials;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The file that holds the keys when the environment does not, in the catalog's folder.
pub const FILE_NAME: &str = "credentials.env";

/// What follows the prefix in each variable name.
const SUFFIXES: [&str; 3] = ["ACCESS_KEY_ID", "SECRET_ACCESS_KEY", "SESSION_TOKEN"];

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Sets the folder that [`FILE_NAME`] is read from. A program calls this once when it
/// starts, as soon as it knows where the catalog is; a later call changes nothing.
pub fn use_folder(catalog_folder: &Path) {
    FILE.get_or_init(|| catalog_folder.join(FILE_NAME));
}

/// Finds the keys for `prefix` in the process environment, or else in the file that
/// [`use_folder`] set.
///
/// # Errors
///
/// As [`resolve`], and [`NodhError::Validation`] if the file cannot be read, has a line that
/// is not `NAME=value`, or can be read by other users.
pub fn resolve_from_env(prefix: &str) -> Result<Credentials> {
    resolve_from(
        prefix,
        |key| std::env::var(key).ok(),
        FILE.get().map(PathBuf::as_path),
    )
}

/// Whether the file that [`use_folder`] set has the keys for `prefix`. The scheduled job
/// sees only the file, so a key that a person has in their shell is not enough for it.
///
/// # Errors
///
/// As [`resolve_from_env`].
pub fn check_file(prefix: &str) -> Result<()> {
    resolve_from(prefix, |_| None, FILE.get().map(PathBuf::as_path)).map(|_| ())
}

/// The environment wins as a whole: one variable from it and another from the file could
/// pair the id of one key with the secret of another.
fn resolve_from(
    prefix: &str,
    env: impl Fn(&str) -> Option<String>,
    file: Option<&Path>,
) -> Result<Credentials> {
    let in_env = SUFFIXES
        .iter()
        .any(|suffix| env(&format!("{prefix}_{suffix}")).is_some());
    let Some(file) = file.filter(|_| !in_env) else {
        return resolve(prefix, env);
    };
    let values = read_file(file)?;
    resolve(prefix, |key| values.get(key).cloned()).map_err(|e| match e {
        NodhError::Validation { message } => NodhError::Validation {
            message: format!(
                "{message}. Set the variables in the environment, or write them as \
                 NAME=value lines in {}",
                file.display()
            ),
        },
        other => other,
    })
}

/// Reads the file; an absent one holds nothing.
fn read_file(path: &Path) -> Result<HashMap<String, String>> {
    let unreadable = |e: &std::io::Error| NodhError::Validation {
        message: format!("could not read {}: {e}", path.display()),
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(e) => return Err(unreadable(&e)),
    };
    if Current::open_to_others(path).map_err(|e| unreadable(&e))? {
        return Err(NodhError::Validation {
            message: format!(
                "other users of this computer can read {0}, which holds secret keys. Run: \
                 chmod 600 \"{0}\"",
                path.display()
            ),
        });
    }
    parse(&text).map_err(|line| NodhError::Validation {
        // The line's number and not its text, which can hold a key.
        message: format!("line {line} of {} is not NAME=value", path.display()),
    })
}

/// Parses `NAME=value` lines. Blank lines, `#` comments, a leading `export` and quotes
/// around a value are accepted, so a block from a shell profile can be pasted in.
///
/// # Errors
///
/// Returns the number of the first line that is none of these.
fn parse(text: &str) -> std::result::Result<HashMap<String, String>, usize> {
    let mut values = HashMap::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (name, value) = line.split_once('=').ok_or(index + 1)?;
        values.insert(name.trim().to_owned(), unquoted(value.trim()).to_owned());
    }
    Ok(values)
}

fn unquoted(value: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(value)
}

/// Reads `{prefix}_ACCESS_KEY_ID` and `{prefix}_SECRET_ACCESS_KEY` via `get`.
///
/// `{prefix}_SESSION_TOKEN` is optional: temporary credentials (AWS SSO, an assumed role)
/// are refused without it, and permanent ones have none.
///
/// Both variables are checked before failing, so a caller missing both is told about
/// both at once rather than fixing one and re-running to learn about the other — same
/// shape as `nodh-cli`'s `Config::from_source`.
///
/// `get` is injected rather than calling [`std::env::var`] directly so tests never touch
/// the real process environment: `cargo test` runs threads of one process in parallel,
/// and a `set_var` in one test would race every other.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] naming whichever variable(s) are missing or empty.
/// Not [`NodhError::Config`] — that variant's `var` field is `&'static str`, and these
/// names are built at runtime from `prefix`.
pub fn resolve(prefix: &str, get: impl Fn(&str) -> Option<String>) -> Result<Credentials> {
    let access_key_var = format!("{prefix}_ACCESS_KEY_ID");
    let secret_key_var = format!("{prefix}_SECRET_ACCESS_KEY");

    let mut problems = Vec::new();
    let access_key = non_empty(&get, &access_key_var, &mut problems);
    let secret_key = non_empty(&get, &secret_key_var, &mut problems);

    if !problems.is_empty() {
        return Err(NodhError::Validation {
            message: problems.join("; "),
        });
    }

    let access_key = access_key.unwrap_or_default();
    let secret_key = secret_key.unwrap_or_default();

    let token = get(&format!("{prefix}_SESSION_TOKEN")).filter(|raw| !raw.trim().is_empty());

    Credentials::new(
        Some(&access_key),
        Some(&secret_key),
        None,
        token.as_deref(),
        None,
    )
    .map_err(|e| NodhError::Validation {
        message: format!(
            "could not build S3 credentials from {access_key_var}/{secret_key_var}: {e}"
        ),
    })
}

fn non_empty(
    get: &impl Fn(&str) -> Option<String>,
    var: &str,
    problems: &mut Vec<String>,
) -> Option<String> {
    match get(var) {
        Some(raw) if raw.trim().is_empty() => {
            problems.push(format!("{var} is set but empty"));
            None
        }
        Some(raw) => Some(raw),
        None => {
            problems.push(format!("{var} is not set"));
            None
        }
    }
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
    fn both_variables_present_resolves() {
        let creds = resolve(
            "NODH_S3_TEST",
            env(&[
                ("NODH_S3_TEST_ACCESS_KEY_ID", "AKIAEXAMPLE"),
                ("NODH_S3_TEST_SECRET_ACCESS_KEY", "secret"),
            ]),
        )
        .unwrap();
        assert_eq!(creds.access_key.as_deref(), Some("AKIAEXAMPLE"));
        assert_eq!(creds.secret_key.as_deref(), Some("secret"));
    }

    #[test]
    fn a_session_token_is_used_when_set_and_ignored_when_blank() {
        let with_token = |token| {
            let creds = resolve(
                "NODH_S3_TEST",
                env(&[
                    ("NODH_S3_TEST_ACCESS_KEY_ID", "ASIAEXAMPLE"),
                    ("NODH_S3_TEST_SECRET_ACCESS_KEY", "secret"),
                    ("NODH_S3_TEST_SESSION_TOKEN", token),
                ]),
            );
            creds.unwrap().session_token
        };
        assert_eq!(with_token("temporary").as_deref(), Some("temporary"));
        assert_eq!(with_token(" "), None);
    }

    #[test]
    fn a_missing_access_key_names_the_variable() {
        let err = resolve(
            "NODH_S3_TEST",
            env(&[("NODH_S3_TEST_SECRET_ACCESS_KEY", "secret")]),
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("NODH_S3_TEST_ACCESS_KEY_ID"), "{msg}");
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn both_missing_are_reported_together() {
        let err = resolve("NODH_S3_TEST", env(&[])).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("NODH_S3_TEST_ACCESS_KEY_ID"), "{msg}");
        assert!(msg.contains("NODH_S3_TEST_SECRET_ACCESS_KEY"), "{msg}");
    }

    #[test]
    fn an_empty_value_is_treated_as_missing_not_a_blank_credential() {
        let err = resolve(
            "NODH_S3_TEST",
            env(&[
                ("NODH_S3_TEST_ACCESS_KEY_ID", "  "),
                ("NODH_S3_TEST_SECRET_ACCESS_KEY", "secret"),
            ]),
        )
        .unwrap_err();
        assert!(err.to_string().contains("NODH_S3_TEST_ACCESS_KEY_ID"));
    }

    #[test]
    fn different_locations_use_different_prefixes() {
        // Two S3 locations with different credential_env prefixes must not collide.
        let lookup = env(&[
            ("NODH_S3_B2_ACCESS_KEY_ID", "b2-key"),
            ("NODH_S3_B2_SECRET_ACCESS_KEY", "b2-secret"),
            ("NODH_S3_R2_ACCESS_KEY_ID", "r2-key"),
            ("NODH_S3_R2_SECRET_ACCESS_KEY", "r2-secret"),
        ]);
        let b2 = resolve("NODH_S3_B2", &lookup).unwrap();
        let r2 = resolve("NODH_S3_R2", &lookup).unwrap();
        assert_eq!(b2.access_key.as_deref(), Some("b2-key"));
        assert_eq!(r2.access_key.as_deref(), Some("r2-key"));
    }

    const FILE_TEXT: &str = "# Backblaze\n\nexport NODH_S3_TEST_ACCESS_KEY_ID=\"from-file\"\n\
                             NODH_S3_TEST_SECRET_ACCESS_KEY='s=cret'\n";

    /// A folder of one test's own, deleted when it ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("nodh-keys-{}", crate::lock::unique_token()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn key_file(text: &str, mode: u32) -> (Folder, PathBuf) {
        let dir = Folder::new();
        let path = dir.0.join(FILE_NAME);
        std::fs::write(&path, text).unwrap();
        Current::set_mode(&path, mode).unwrap();
        (dir, path)
    }

    #[test]
    fn keys_come_from_the_file_when_the_environment_has_none() {
        let (_dir, path) = key_file(FILE_TEXT, 0o600);
        let creds = resolve_from("NODH_S3_TEST", env(&[]), Some(&path)).unwrap();
        assert_eq!(creds.access_key.as_deref(), Some("from-file"));
        assert_eq!(creds.secret_key.as_deref(), Some("s=cret"));
    }

    #[test]
    fn the_environment_and_the_file_are_never_mixed() {
        let (_dir, path) = key_file(FILE_TEXT, 0o600);
        let half = env(&[("NODH_S3_TEST_ACCESS_KEY_ID", "from-env")]);
        let err = resolve_from("NODH_S3_TEST", half, Some(&path)).unwrap_err();
        assert!(
            err.to_string()
                .contains("NODH_S3_TEST_SECRET_ACCESS_KEY is not set"),
            "{err}"
        );
    }

    #[test]
    fn missing_keys_are_reported_with_the_place_to_put_them() {
        let dir = Folder::new();
        let path = dir.0.join(FILE_NAME);
        let err = resolve_from("NODH_S3_TEST", env(&[]), Some(&path)).unwrap_err();
        assert!(err.to_string().contains(FILE_NAME), "{err}");
    }

    #[test]
    fn a_bad_line_is_named_by_number_and_not_quoted() {
        let (_dir, path) = key_file("A=b\nsupersecret\n", 0o600);
        let message = resolve_from("NODH_S3_TEST", env(&[]), Some(&path))
            .unwrap_err()
            .to_string();
        assert!(message.contains("line 2"), "{message}");
        assert!(!message.contains("supersecret"), "{message}");
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_file_that_others_can_read_is_refused() {
        let (_dir, path) = key_file(FILE_TEXT, 0o644);
        let err = resolve_from("NODH_S3_TEST", env(&[]), Some(&path)).unwrap_err();
        assert!(err.to_string().contains("chmod 600"), "{err}");
    }
}
