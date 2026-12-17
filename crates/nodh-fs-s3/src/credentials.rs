//! Resolves S3 access credentials from a per-location env-var prefix.
//!
//! [`nodh_core::S3Config::credential_env`] names a prefix, not a single variable: S3 auth
//! needs both an access-key id and a secret, and a fixed pair like `AWS_ACCESS_KEY_ID`
//! couldn't disambiguate two locations backed by different providers. `{prefix}
//! _ACCESS_KEY_ID` and `{prefix}_SECRET_ACCESS_KEY` are read instead, so each location's
//! credentials live under names the location itself chose at `nodh location add` time.
//! `{prefix}_SESSION_TOKEN` is read too when it is set, for temporary credentials.

use nodh_core::{NodhError, Result};
use s3::creds::Credentials;

/// [`resolve`] against the real process environment.
///
/// # Errors
///
/// As [`resolve`].
pub fn resolve_from_env(prefix: &str) -> Result<Credentials> {
    resolve(prefix, |key| std::env::var(key).ok())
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
}
