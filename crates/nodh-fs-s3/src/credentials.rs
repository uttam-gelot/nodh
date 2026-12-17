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
//! the variables of a shell. For them, and for anyone who does not want to set variables,
//! `nodh` saves the keys under the same names in a private file: see [`crate::key_file`].

use crate::key_file;
use nodh_core::{NodhError, Result};
use s3::creds::Credentials;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What follows the prefix in each variable name.
pub(crate) const SUFFIXES: [&str; 3] = ["ACCESS_KEY_ID", "SECRET_ACCESS_KEY", "SESSION_TOKEN"];

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Keys a person typed, checked and not yet saved.
#[derive(Clone)]
pub struct Keys {
    pub(crate) access_key_id: String,
    pub(crate) secret_access_key: String,
    pub(crate) session_token: Option<String>,
}

impl Keys {
    /// Takes the keys as typed or pasted, without the spaces and line ends around them. A
    /// blank `session_token` is the same as none.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if the id or the secret is empty, or if a value has
    /// a line break in it. The message never holds a value.
    pub fn new(
        access_key_id: &str,
        secret_access_key: &str,
        session_token: Option<&str>,
    ) -> Result<Self> {
        let checked = |name: &str, value: &str| {
            let value = value.trim();
            let problem = if value.is_empty() {
                "is empty"
            } else if value.chars().any(char::is_control) {
                // One line of the file holds one value.
                "has a line break or a control character in it"
            } else {
                return Ok(value.to_owned());
            };
            Err(NodhError::Validation {
                message: format!("the {name} {problem}"),
            })
        };
        Ok(Self {
            access_key_id: checked("access key ID", access_key_id)?,
            secret_access_key: checked("secret access key", secret_access_key)?,
            session_token: session_token
                .filter(|token| !token.trim().is_empty())
                .map(|token| checked("session token", token))
                .transpose()?,
        })
    }

    /// The same keys in the form the S3 client takes.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if the client refuses them.
    pub(crate) fn credentials(&self) -> Result<Credentials> {
        Credentials::new(
            Some(&self.access_key_id),
            Some(&self.secret_access_key),
            None,
            self.session_token.as_deref(),
            None,
        )
        .map_err(|e| NodhError::Validation {
            message: format!("could not use these S3 keys: {e}"),
        })
    }
}

/// Written by hand so that a key cannot reach a log through `{:?}`.
impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Keys(hidden)")
    }
}

/// Keys that `nodh` found, described so that a person can tell which ones they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundKeys {
    /// The ends of the access key ID. Never the secret, not even a part of it.
    pub masked_id: String,
    /// Where they are.
    pub source: KeySource,
}

/// Where `nodh` found S3 keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    /// In variables of this process, which win over the file.
    Environment,
    /// In the file that [`use_folder`] set.
    File,
}

/// Describes the keys that `nodh` uses for `prefix`, or `None` when there are none.
///
/// # Errors
///
/// As [`resolve_from_env`], except for absent keys.
pub fn describe(prefix: &str) -> Result<Option<FoundKeys>> {
    describe_from(prefix, |key| std::env::var(key).ok(), file())
}

fn describe_from(
    prefix: &str,
    env: impl Fn(&str) -> Option<String>,
    file: Option<&Path>,
) -> Result<Option<FoundKeys>> {
    let (keys, source) = if any_set(prefix, &env) {
        (resolve(prefix, env)?, KeySource::Environment)
    } else {
        let Some(file) = file else {
            return Ok(None);
        };
        let values = key_file::read(file)?;
        let saved = |key: &str| values.get(key).cloned();
        if !any_set(prefix, saved) {
            return Ok(None);
        }
        (resolve(prefix, saved)?, KeySource::File)
    };
    Ok(Some(FoundKeys {
        masked_id: mask(&keys.access_key.unwrap_or_default()),
        source,
    }))
}

/// `AKIAIOSFODNN7Q2X` becomes `AKIA…7Q2X`. A short ID shows only its start, so that most of
/// it stays hidden.
fn mask(id: &str) -> String {
    let chars: Vec<char> = id.trim().chars().collect();
    let text = |part: &[char]| part.iter().collect::<String>();
    if chars.len() < 12 {
        return format!("{}…", text(&chars[..chars.len().min(2)]));
    }
    format!("{}…{}", text(&chars[..4]), text(&chars[chars.len() - 4..]))
}

/// Sets the folder that holds [`key_file::FILE_NAME`]. A program calls this once when it
/// starts, as soon as it knows where the catalog is; a later call changes nothing.
pub fn use_folder(catalog_folder: &Path) {
    FILE.get_or_init(|| catalog_folder.join(key_file::FILE_NAME));
}

/// The file that [`use_folder`] set.
#[must_use]
pub fn file() -> Option<&'static Path> {
    FILE.get().map(PathBuf::as_path)
}

/// Saves `keys` for `prefix`, in place of the ones the file has for it.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the file cannot be used as it is, or
/// [`NodhError::Destination`] if it cannot be written.
pub fn save(prefix: &str, keys: &Keys) -> Result<()> {
    let file = file().ok_or_else(|| NodhError::Validation {
        message: "there is no folder to save the keys in".to_owned(),
    })?;
    key_file::save(file, prefix, keys)
}

/// Deletes the keys that [`save`] wrote for `prefix`. Lines a person wrote stay.
///
/// # Errors
///
/// As [`save`].
pub fn remove(prefix: &str) -> Result<()> {
    file().map_or(Ok(()), |file| key_file::remove(file, prefix))
}

/// Whether the environment has any variable of `prefix`, which makes `nodh` ignore the keys
/// saved for it.
#[must_use]
pub fn set_in_env(prefix: &str) -> bool {
    any_set(prefix, |key| std::env::var(key).ok())
}

/// Whether the environment or the file has any value for `prefix`.
///
/// # Errors
///
/// As [`resolve_from_env`], except for absent keys.
pub fn is_taken(prefix: &str) -> Result<bool> {
    if set_in_env(prefix) {
        return Ok(true);
    }
    let Some(file) = file() else {
        return Ok(false);
    };
    let values = key_file::read(file)?;
    Ok(any_set(prefix, |key| values.get(key).cloned()))
}

fn any_set(prefix: &str, get: impl Fn(&str) -> Option<String>) -> bool {
    SUFFIXES
        .iter()
        .any(|suffix| get(&format!("{prefix}_{suffix}")).is_some())
}

/// Finds the keys for `prefix` in the process environment, or else in the file that
/// [`use_folder`] set.
///
/// # Errors
///
/// As [`resolve`], and [`NodhError::Validation`] if the file cannot be read, has a line that
/// is not `NAME=value`, or can be read by other users.
pub fn resolve_from_env(prefix: &str) -> Result<Credentials> {
    resolve_from(prefix, |key| std::env::var(key).ok(), file())
}

/// Whether the file that [`use_folder`] set has the keys for `prefix`. The scheduled job
/// sees only the file, so a key that a person has in their shell is not enough for it.
///
/// # Errors
///
/// As [`resolve_from_env`].
pub fn check_file(prefix: &str) -> Result<()> {
    resolve_from(prefix, |_| None, file()).map(|_| ())
}

/// The environment wins as a whole: one variable from it and another from the file could
/// pair the id of one key with the secret of another.
fn resolve_from(
    prefix: &str,
    env: impl Fn(&str) -> Option<String>,
    file: Option<&Path>,
) -> Result<Credentials> {
    let Some(file) = file.filter(|_| !any_set(prefix, &env)) else {
        return resolve(prefix, env);
    };
    let values = key_file::read(file)?;
    resolve(prefix, |key| values.get(key).cloned()).map_err(|e| match e {
        NodhError::Validation { message } => NodhError::Validation {
            message: format!(
                "no S3 keys are saved for this location ({message}). Save them with: nodh \
                 location keys <LOCATION>"
            ),
        },
        other => other,
    })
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
    use crate::key_file::tests::key_file;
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
    fn missing_keys_are_reported_with_the_command_that_saves_them() {
        let (_dir, path) = key_file("", 0o600);
        let err = resolve_from("NODH_S3_TEST", env(&[]), Some(&path)).unwrap_err();
        assert!(err.to_string().contains("nodh location keys"), "{err}");
    }

    #[test]
    fn found_keys_say_where_they_are_and_show_only_the_ends_of_the_id() {
        let (_dir, path) = key_file(
            "T_ACCESS_KEY_ID=AKIAIOSFODNN7Q2X\nT_SECRET_ACCESS_KEY=hush\n",
            0o600,
        );
        let saved = describe_from("T", env(&[]), Some(&path)).unwrap().unwrap();
        assert_eq!(saved.masked_id, "AKIA…7Q2X");
        assert_eq!(saved.source, KeySource::File);

        let set = env(&[("T_ACCESS_KEY_ID", "minio"), ("T_SECRET_ACCESS_KEY", "x")]);
        let set = describe_from("T", set, Some(&path)).unwrap().unwrap();
        assert_eq!(set.masked_id, "mi…");
        assert_eq!(set.source, KeySource::Environment);
    }

    #[test]
    fn absent_keys_are_none_and_half_a_pair_is_an_error() {
        let (_dir, path) = key_file("T_ACCESS_KEY_ID=AKIA\n", 0o600);
        assert_eq!(describe_from("OTHER", env(&[]), Some(&path)).unwrap(), None);
        assert_eq!(describe_from("T", env(&[]), None).unwrap(), None);
        let err = describe_from("T", env(&[]), Some(&path)).unwrap_err();
        assert!(err.to_string().contains("T_SECRET_ACCESS_KEY"), "{err}");
    }

    #[test]
    fn typed_keys_are_trimmed_and_a_blank_token_is_none() {
        let keys = Keys::new(" AKIA\n", "\tsecret ", Some("  ")).unwrap();
        assert_eq!(keys.access_key_id, "AKIA");
        assert_eq!(keys.secret_access_key, "secret");
        assert_eq!(keys.session_token, None);
    }

    #[test]
    fn typed_keys_that_are_empty_or_two_lines_are_refused_without_being_quoted() {
        let message = |id, secret| Keys::new(id, secret, None).unwrap_err().to_string();
        assert!(message(" ", "secret").contains("access key ID is empty"));
        let two_lines = message("AKIA", "hush\nX=1");
        assert!(two_lines.contains("secret access key"), "{two_lines}");
        assert!(!two_lines.contains("hush"), "{two_lines}");
    }

    #[test]
    fn debug_output_hides_the_keys() {
        let keys = Keys::new("AKIA", "hush", Some("token")).unwrap();
        assert_eq!(format!("{keys:?}"), "Keys(hidden)");
    }
}
