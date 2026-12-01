//! The location marker file, `.nodh/location.json`.
//!
//! Location identity is this file, not a device path. `/Volumes/MyHDD` is not stable
//! across mounts, and it does not generalise to the S3 and SFTP sinks the `Sink`
//! trait is shaped for.
//!
//! The type lives here; reading and writing it lives in `nodh-index`, in
//! `location_file`, which owns on-disk location state.

use crate::caps::LocationCaps;
use serde::{Deserialize, Serialize};

/// On-disk format version of the `.nodh/` layout.
///
/// Bumped when `.nodh/` gains or changes a file in a way an older `nodh` cannot
/// read. An older binary refuses a newer location rather than corrupting it.
pub const FORMAT_VERSION: u32 = 1;

/// Contents of `.nodh/location.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationManifest {
    /// Stable identity of this location, generated once when it is first written as a
    /// destination.
    ///
    /// This is what `nodh devices` and `nodh backup --auto` match against the catalog's
    /// `locations` table (`nodh_index::store::locations::find_by_uuid`) to find a
    /// half-finished drive among the mounted volumes.
    pub location_uuid: String,
    /// Layout version — see [`FORMAT_VERSION`].
    pub format_version: u32,
    /// Monotonic counter, bumped on every successful index snapshot.
    ///
    /// The mount reconcile protocol compares this against the local working index to
    /// decide which copy wins after a crash or a backup taken from another machine.
    pub generation: u64,
    /// What the destination filesystem was measured to support when this location was
    /// first written to.
    pub caps: LocationCaps,
    /// Hostname of the machine that last wrote to this location.
    pub last_writer_host: String,
    /// When the location was first written to, RFC 3339 UTC.
    pub created_at: String,
}

impl LocationManifest {
    /// Builds a manifest for a freshly initialised location at generation zero.
    #[must_use]
    pub fn new(
        location_uuid: impl Into<String>,
        caps: LocationCaps,
        host: impl Into<String>,
        created_at: impl Into<String>,
    ) -> Self {
        Self {
            location_uuid: location_uuid.into(),
            format_version: FORMAT_VERSION,
            generation: 0,
            caps,
            last_writer_host: host.into(),
            created_at: created_at.into(),
        }
    }

    /// Whether this binary understands the location's layout.
    ///
    /// A newer location read by an older `nodh` is refused, not best-effort parsed — the
    /// failure mode of guessing here is a silently incomplete backup.
    #[must_use]
    pub fn is_supported(&self) -> bool {
        self.format_version <= FORMAT_VERSION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_starts_at_generation_zero() {
        let m = LocationManifest::new(
            "uuid",
            LocationCaps::default(),
            "host",
            "2026-08-07T00:00:00Z",
        );
        assert_eq!(m.generation, 0);
        assert_eq!(m.format_version, FORMAT_VERSION);
        assert!(m.is_supported());
    }

    #[test]
    fn a_newer_repo_is_refused() {
        let mut m = LocationManifest::new("u", LocationCaps::default(), "h", "t");
        m.format_version = FORMAT_VERSION + 1;
        assert!(!m.is_supported());
    }

    #[test]
    fn manifest_round_trips_through_json() {
        let m = LocationManifest::new("u", LocationCaps::default(), "h", "2026-08-07T00:00:00Z");
        let back: LocationManifest =
            serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }
}
