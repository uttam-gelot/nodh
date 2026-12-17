//! S3 keys that `nodh` saves for the user: tried against the bucket first, then written.
//!
//! The catalog holds only the name the keys are saved under, in
//! [`S3Config::credential_env`]. Locations that share keys hold the same name.

use crate::locations::{self, AddRequest};
use nodh_core::{Location, LocationKind, NodhError, Result, S3Config, name};
use nodh_fs_s3::Keys;
use nodh_fs_s3::credentials::{self, FoundKeys};
use nodh_index::{Connection, LocationRow};

/// Every name `nodh` picks starts with this.
const PREFIX: &str = "NODH_S3_";

/// One set of keys and every location that uses it.
#[derive(Debug)]
pub struct KeySet {
    /// The name the keys are saved under.
    pub prefix: String,
    /// The locations, in registration order. Never empty.
    pub locations: Vec<LocationRow>,
    /// The keys, `None` when there are none, or the reason they cannot be used.
    pub keys: Result<Option<FoundKeys>>,
}

/// Every set of S3 keys that a location uses, in the order of the first location.
///
/// Keys that are missing or broken are part of the answer, not an error.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list(conn: &Connection) -> Result<Vec<KeySet>> {
    let mut sets: Vec<KeySet> = Vec::new();
    for row in locations::list(conn)? {
        let Some(config) = &row.location.s3 else {
            continue;
        };
        let prefix = config.credential_env.clone();
        if let Some(set) = sets.iter_mut().find(|set| set.prefix == prefix) {
            set.locations.push(row);
        } else {
            sets.push(KeySet {
                keys: credentials::describe(&prefix),
                prefix,
                locations: vec![row],
            });
        }
    }
    Ok(sets)
}

/// Registers an S3 location with keys of its own, saved under a free name made from
/// the location's name.
///
/// The keys are saved only after the bucket answered to them, and deleted again if the
/// location cannot be registered after that.
///
/// # Errors
///
/// As [`locations::add`], and [`NodhError::Destination`] if the keys cannot be saved.
pub fn add_location(conn: &Connection, req: &AddRequest, keys: &Keys) -> Result<LocationRow> {
    let prefix = free_prefix(conn, req)?;
    let req = with_prefix(req, &prefix);
    let mut is_saved = false;
    let added = locations::add_probed(conn, &req, |location| {
        let caps = nodh_fs_s3::probe_with(config_of(location)?, keys)?;
        credentials::save(&prefix, keys)?;
        is_saved = true;
        Ok(caps)
    });
    if added.is_err() && is_saved {
        // The reason the location was refused is the error to report, not this one.
        credentials::remove(&prefix).ok();
    }
    added
}

/// What [`add_location`] would register, without saving anything.
///
/// # Errors
///
/// As [`locations::preview`].
pub fn preview_location(req: &AddRequest, keys: &Keys) -> Result<LocationRow> {
    let req = with_prefix(req, &prefix_for(req));
    locations::preview_probed(&req, |location| {
        nodh_fs_s3::probe_with(config_of(location)?, keys)
    })
}

/// Confirms that `keys` can write to the bucket of `location`. As
/// [`crate::backend::check_writable`], for keys that are not saved.
///
/// # Errors
///
/// As [`crate::backend::check_writable`].
pub fn check_writable(location: &Location, keys: &Keys) -> Result<()> {
    nodh_fs_s3::check_writable_with(config_of(location)?, keys)
}

/// The name the keys of the location called `name` are saved under. Another location that is
/// registered with it shares those keys.
///
/// # Errors
///
/// As [`sharing`].
pub fn prefix_of(conn: &Connection, name: &str) -> Result<String> {
    let row = locations::get(conn, name)?;
    Ok(config_of(&row.location)?.credential_env.clone())
}

/// Every location that uses the same keys as the one called `name`, itself included.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the name is unknown, [`NodhError::Validation`] if it is
/// not an S3 location, or [`NodhError::Catalog`] if the lookup fails.
pub fn sharing(conn: &Connection, name: &str) -> Result<Vec<Location>> {
    users_of(conn, &prefix_of(conn, name)?)
}

/// Tries `keys` on every location that would get them, and returns those locations.
///
/// # Errors
///
/// As [`sharing`], or the first bucket's refusal.
pub fn check(conn: &Connection, name: &str, keys: &Keys) -> Result<Vec<Location>> {
    let users = sharing(conn, name)?;
    for location in &users {
        nodh_fs_s3::probe_with(config_of(location)?, keys)?;
    }
    Ok(users)
}

/// Replaces the saved keys of the location called `name`, and so of every location that
/// shares them. The old keys stay when a bucket refuses the new ones.
///
/// # Errors
///
/// As [`check`], and [`NodhError::Destination`] if the keys cannot be saved.
pub fn replace(conn: &Connection, name: &str, keys: &Keys) -> Result<Vec<Location>> {
    let users = check(conn, name, keys)?;
    if let Some(location) = users.first() {
        credentials::save(&config_of(location)?.credential_env, keys)?;
    }
    Ok(users)
}

/// Deletes the saved keys of a location that was just removed, unless another one uses them.
pub(crate) fn forget_unused(conn: &Connection, removed: &Location) -> Result<()> {
    let Some(config) = &removed.s3 else {
        return Ok(());
    };
    if !users_of(conn, &config.credential_env)?.is_empty() {
        return Ok(());
    }
    credentials::remove(&config.credential_env).map_err(|e| NodhError::Validation {
        message: format!(
            "\"{}\" was removed, but its saved S3 keys were not: {e}",
            removed.name
        ),
    })
}

fn users_of(conn: &Connection, prefix: &str) -> Result<Vec<Location>> {
    Ok(locations::list(conn)?
        .into_iter()
        .map(|row| row.location)
        .filter(|location| {
            location
                .s3
                .as_ref()
                .is_some_and(|config| config.credential_env == prefix)
        })
        .collect())
}

fn config_of(location: &Location) -> Result<&S3Config> {
    match (location.kind, &location.s3) {
        (LocationKind::S3, Some(config)) => Ok(config),
        _ => Err(NodhError::Validation {
            message: format!(
                "\"{}\" is not an S3 location, so it has no keys",
                location.name
            ),
        }),
    }
}

fn with_prefix(req: &AddRequest, prefix: &str) -> AddRequest {
    let mut req = req.clone();
    if let Some(config) = &mut req.s3 {
        prefix.clone_into(&mut config.credential_env);
    }
    req
}

/// `klim packs` becomes `NODH_S3_KLIM_PACKS`.
fn prefix_for(req: &AddRequest) -> String {
    let label = req.name.clone().unwrap_or_else(|| name::slug(&req.path));
    let label: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{PREFIX}{label}")
}

/// [`prefix_for`], with a number when a location, a variable or a saved key has that name.
/// Bounded for the same reason as the search for a free location name.
fn free_prefix(conn: &Connection, req: &AddRequest) -> Result<String> {
    let base = prefix_for(req);
    for n in 1..=99 {
        let candidate = if n == 1 {
            base.clone()
        } else {
            format!("{base}_{n}")
        };
        if users_of(conn, &candidate)?.is_empty() && !credentials::is_taken(&candidate)? {
            return Ok(candidate);
        }
    }
    Err(NodhError::Validation {
        message: format!("too many S3 keys are already saved as {base}: pass another --name"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn s3_location(name: &str, prefix: &str) -> Location {
        Location {
            uuid: name.to_owned(),
            name: name.to_owned(),
            kind: LocationKind::S3,
            path: PathBuf::from(name),
            volume_id: None,
            caps: nodh_core::LocationCaps::default(),
            s3: Some(S3Config {
                bucket: name.to_owned(),
                endpoint: None,
                region: None,
                path_style: false,
                credential_env: prefix.to_owned(),
            }),
            probed_at: None,
            created_at: "2026-01-01T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn locations_that_share_keys_are_one_set() {
        let mut conn = nodh_index::connection::open_in_memory().unwrap();
        nodh_index::migrate(&mut conn).unwrap();
        for (name, prefix) in [
            ("one", "NODH_NEVER_A"),
            ("two", "NODH_NEVER_B"),
            ("three", "NODH_NEVER_A"),
        ] {
            nodh_index::store::locations::insert(&conn, &s3_location(name, prefix)).unwrap();
        }

        let sets = list(&conn).unwrap();
        let names = |set: &KeySet| -> Vec<String> {
            set.locations
                .iter()
                .map(|row| row.location.name.clone())
                .collect()
        };
        assert_eq!(sets.len(), 2);
        assert_eq!(names(&sets[0]), ["one", "three"]);
        assert_eq!(names(&sets[1]), ["two"]);
        assert!(matches!(sets[0].keys, Ok(None)));
    }

    #[test]
    fn a_prefix_is_valid_for_any_location_name() {
        for (name, want) in [
            ("klim-packs", "NODH_S3_KLIM_PACKS"),
            ("Work docs 2", "NODH_S3_WORK_DOCS_2"),
            ("été", "NODH_S3__T_"),
        ] {
            let req = AddRequest {
                path: PathBuf::from("label"),
                name: Some(name.to_owned()),
                kind: LocationKind::S3,
                s3: Some(S3Config {
                    bucket: "b".to_owned(),
                    endpoint: None,
                    region: None,
                    path_style: false,
                    credential_env: String::new(),
                }),
            };
            let prefix = prefix_for(&req);
            assert_eq!(prefix, want);
            with_prefix(&req, &prefix).s3.unwrap().validate().unwrap();
        }
    }
}
