//! A registered place `nodh` can read from or write to.
//!
//! A location is deliberately **role-neutral**. `/Volumes/MyHDD` is the destination of
//! one flow and the source of another; the archive drive that receives the laptop's
//! documents is itself something you might later mirror onto a second drive. Baking
//! "this one is the backup" into the record would make that second flow impossible to
//! express, which is exactly the corner the earlier repo-centric model painted into.
//!
//! What a location knows about itself is therefore only: where it is, what kind of
//! thing it is, and what its filesystem can store. Which end of a copy it sits on is a
//! property of the [`crate::flow::Flow`], not of the location.

use crate::caps::LocationCaps;
use crate::error::{NodhError, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

/// What kind of place a location is, and therefore which backend serves it.
///
/// Stored as text in the `locations.kind` column rather than as an integer so a
/// database opened by hand reads as `local` instead of `0`. An unrecognised value is a
/// hard error, not a fallback: a row written by a newer `nodh` that knows about `s3`
/// must not be silently treated as a local directory.
///
/// Deliberately *not* `#[non_exhaustive]`. Adding a variant should break every
/// `match` in `nodh-engine`'s backend registry, because each one is a decision about how
/// to serve the new kind — a catch-all arm there would compile and then fail at
/// runtime on a location the user had every reason to think was supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocationKind {
    /// A directory on a filesystem this machine has mounted.
    Local,
    /// A bucket on S3 or an S3-compatible object store.
    S3,
}

impl LocationKind {
    /// The value stored in the `kind` column.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::S3 => "s3",
        }
    }
}

impl fmt::Display for LocationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LocationKind {
    type Err = NodhError;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "local" => Ok(Self::Local),
            "s3" => Ok(Self::S3),
            other => Err(NodhError::Validation {
                message: format!(
                    "unknown location kind {other:?}: this index may have been written by a \
                     newer version of nodh"
                ),
            }),
        }
    }
}

/// Connection details for a location on S3 or an S3-compatible object store.
///
/// Holds no secret material — `credential_env` is the *name* of the environment
/// variable the access key lives in, never the key itself, per this project's
/// environment-variable convention. Persisted as one JSON blob (`s3_config_json`)
/// rather than flat columns, mirroring how [`LocationCaps`] is stored as `caps_json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Config {
    /// The bucket name.
    pub bucket: String,
    /// Custom endpoint URL. `None` means the provider's default (AWS) endpoint.
    pub endpoint: Option<String>,
    /// Region, where the provider requires one.
    pub region: Option<String>,
    /// Path-style addressing (`endpoint/bucket/key`) instead of virtual-hosted
    /// (`bucket.endpoint/key`) — required by some self-hosted S3-compatible targets.
    pub path_style: bool,
    /// Name of the environment variable holding the access key.
    pub credential_env: String,
}

impl S3Config {
    /// Cuts a trailing `/` and the bucket's own name off the end of the endpoint.
    ///
    /// Providers show the address of a bucket, such as
    /// `https://<account>.r2.cloudflarestorage.com/backups`, and a person pastes that. The
    /// client adds the bucket itself, so the name must not be there twice.
    pub fn trim_endpoint(&mut self) {
        let Some(endpoint) = &mut self.endpoint else {
            return;
        };
        let trimmed = endpoint.trim().trim_end_matches('/');
        let host = trimmed
            .strip_suffix(self.bucket.as_str())
            .and_then(|rest| rest.strip_suffix('/'))
            // `https://backups` is a host called like the bucket, not a path.
            .filter(|rest| !rest.is_empty() && !rest.ends_with('/'));
        *endpoint = host.unwrap_or(trimmed).to_owned();
    }

    /// Checks the fields that make sense before any network call: the bucket name is
    /// present, and `credential_env` is a safe prefix for the two environment variable
    /// names `nodh-fs-s3` builds from it (`{credential_env}_ACCESS_KEY_ID` /
    /// `_SECRET_ACCESS_KEY`). `endpoint`/`region` are provider-specific and left
    /// unchecked here — a bad value there surfaces from `probe()` instead.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] naming the specific rule that failed.
    pub fn validate(&self) -> Result<()> {
        let invalid = |message: String| NodhError::Validation { message };

        if self.bucket.is_empty() {
            return Err(invalid("an s3 location needs a --bucket".to_owned()));
        }
        if self.credential_env.is_empty() {
            return Err(invalid(
                "an s3 location needs a --credential-env".to_owned(),
            ));
        }

        let mut chars = self.credential_env.chars();
        let starts_ok = chars
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_');
        let rest_ok = chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !starts_ok || !rest_ok {
            return Err(invalid(format!(
                "\"{}\" is not a valid --credential-env prefix; use uppercase letters, \
                 digits and underscores, not starting with a digit",
                self.credential_env
            )));
        }

        Ok(())
    }
}

/// A place registered with `nodh`, as held in the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// Stable identity, generated once at registration.
    ///
    /// The identity is this UUID and not the path: a drive that remounts at
    /// `/Volumes/MyHDD 1` because the first mount point was busy is still the same
    /// drive, and must not become a second location.
    pub uuid: String,
    /// The handle the user types, unique across locations.
    pub name: String,
    /// Which backend serves it.
    pub kind: LocationKind,
    /// Canonicalised absolute path.
    pub path: PathBuf,
    /// Volume UUID where the platform reports one, for detecting a moved drive.
    pub volume_id: Option<String>,
    /// What the filesystem was measured to support.
    pub caps: LocationCaps,
    /// S3 connection details, present only when `kind` is [`LocationKind::S3`].
    pub s3: Option<S3Config>,
    /// When the capabilities were last probed, RFC 3339 UTC.
    pub probed_at: Option<String>,
    /// When the location was registered, RFC 3339 UTC.
    pub created_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_loses_the_bucket_and_the_slash_at_its_end() {
        for (typed, want) in [
            ("https://s3.example.com", "https://s3.example.com"),
            (" https://s3.example.com/ ", "https://s3.example.com"),
            ("https://s3.example.com/backups", "https://s3.example.com"),
            ("https://s3.example.com/backups/", "https://s3.example.com"),
            (
                "https://s3.example.com/other",
                "https://s3.example.com/other",
            ),
            ("https://backups", "https://backups"),
            ("http://127.0.0.1:9000", "http://127.0.0.1:9000"),
        ] {
            let mut config = S3Config {
                bucket: "backups".to_owned(),
                endpoint: Some(typed.to_owned()),
                region: None,
                path_style: false,
                credential_env: String::new(),
            };
            config.trim_endpoint();
            assert_eq!(config.endpoint.as_deref(), Some(want));
        }
    }

    #[test]
    fn kinds_round_trip_through_the_column_value() {
        assert_eq!(
            "local".parse::<LocationKind>().unwrap(),
            LocationKind::Local
        );
        assert_eq!(LocationKind::Local.to_string(), "local");
        assert_eq!("s3".parse::<LocationKind>().unwrap(), LocationKind::S3);
        assert_eq!(LocationKind::S3.to_string(), "s3");
    }

    #[test]
    fn an_unknown_kind_is_refused_not_defaulted() {
        // A row written by a newer nodh that understands 'gcs' must not be silently
        // treated as a local directory — that would point a backup at the wrong place.
        let err = "gcs".parse::<LocationKind>().unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("newer version"), "{err}");
    }

    fn s3_config(bucket: &str, credential_env: &str) -> S3Config {
        S3Config {
            bucket: bucket.to_owned(),
            endpoint: None,
            region: None,
            path_style: false,
            credential_env: credential_env.to_owned(),
        }
    }

    #[test]
    fn a_well_formed_s3_config_validates() {
        assert!(
            s3_config("my-bucket", "NODH_S3_BACKBLAZE")
                .validate()
                .is_ok()
        );
        assert!(
            s3_config("my-bucket", "_LEADING_UNDERSCORE")
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn an_empty_bucket_is_rejected() {
        let err = s3_config("", "NODH_S3_X").validate().unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("--bucket"), "{err}");
    }

    #[test]
    fn an_empty_credential_env_is_rejected() {
        let err = s3_config("my-bucket", "").validate().unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("--credential-env"), "{err}");
    }

    #[test]
    fn a_lowercase_credential_env_is_rejected() {
        let err = s3_config("my-bucket", "nodh_s3_x").validate().unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("nodh_s3_x"), "{err}");
    }

    #[test]
    fn a_digit_leading_credential_env_is_rejected() {
        let err = s3_config("my-bucket", "1NODH_S3_X").validate().unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("1NODH_S3_X"), "{err}");
    }
}
