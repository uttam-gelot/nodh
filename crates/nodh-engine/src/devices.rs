//! Discovering mounted volumes and matching them against the location catalog.
//!
//! Backs `nodh devices` and `nodh backup --auto`. Both start from the same question — "of
//! what's mounted right now, what does `nodh` recognise?" — so both go through [`list`],
//! which does every `diskutil` probe and catalog lookup once, before returning. Never
//! call it, or [`nodh_os::Platform::volume_uuid`] directly, from inside a per-flow loop
//! or while a runlock is held — see that function's own doc for why.

use nodh_core::{LocationManifest, Result};
use nodh_index::store::{flows, locations};
use nodh_index::{Connection, LocationRow, location_file};
use nodh_os::{Current, Platform as _};
use std::path::{Path, PathBuf};

/// What was found on `.nodh/location.json`, if anything, for one mounted volume.
#[derive(Debug, Clone)]
pub enum Marker {
    /// No `.nodh/location.json` — not a volume `nodh` has ever written to.
    Absent,
    /// A marker `nodh` could read.
    Present(LocationManifest),
    /// A marker exists but could not be parsed — a corrupt write, or one from a newer
    /// `nodh`. Reported rather than silently treated as [`Marker::Absent`]: a
    /// half-written drive is exactly the case discovery exists to catch.
    Unreadable(String),
}

/// One mounted volume, matched against the catalog and — when a match exists —
/// cross-checked against a freshly probed volume UUID.
#[derive(Debug, Clone)]
pub struct DeviceReport {
    /// Where it is mounted right now, e.g. `/Volumes/MyHDD`.
    pub mount_path: PathBuf,
    /// What `.nodh/location.json` said.
    pub marker: Marker,
    /// The catalog row whose uuid matches [`Marker::Present`]'s `location_uuid`, if any.
    pub registered: Option<LocationRow>,
    /// The volume UUID probed live via `diskutil`, for the cross-check below.
    pub probed_volume_id: Option<String>,
}

impl DeviceReport {
    /// Whether the catalog's recorded volume UUID disagrees with what is mounted here
    /// right now.
    ///
    /// `false`, not an error or a third state, whenever either side has no volume UUID
    /// to compare — a location registered before this feature existed, or a
    /// filesystem `diskutil` cannot answer for. There is nothing to warn *about* then,
    /// only something that cannot be checked.
    #[must_use]
    pub fn volume_id_mismatch(&self) -> bool {
        let Some(row) = &self.registered else {
            return false;
        };
        let (Some(recorded), Some(probed)) = (&row.location.volume_id, &self.probed_volume_id)
        else {
            return false;
        };
        recorded != probed
    }
}

/// Lists the mounted volumes and matches each against the catalog.
///
/// The volumes are the OS's list ([`nodh_os::Platform::mounted_volumes`]), or the subdirectories of
/// `volumes_dir` when it is given: `NODH_VOLUMES_DIR`, so a test or a sandboxed box can
/// point discovery at a fixture folder.
///
/// Every subprocess spawn (`diskutil`, for the volume-UUID probe) happens in here,
/// before this function returns. A volume that disappears *during* the scan, or a
/// corrupt marker on one volume, is reported per-entry in the result rather than
/// failing the whole scan — only the volume list itself being unreadable fails outright.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Destination`] if the volume list cannot be read at all.
pub fn list(conn: &Connection, volumes_dir: Option<&Path>) -> Result<Vec<DeviceReport>> {
    let entries = match volumes_dir {
        Some(root) => nodh_os::subdirs(root)?,
        None => Current::mounted_volumes()?,
    };

    entries
        .into_iter()
        .map(|mount_path| {
            let marker = read_marker(&mount_path);
            let registered = match &marker {
                Marker::Present(manifest) => {
                    locations::find_by_uuid(conn, &manifest.location_uuid)?
                }
                Marker::Absent | Marker::Unreadable(_) => None,
            };
            let probed_volume_id = Current::volume_uuid(&mount_path);
            Ok(DeviceReport {
                mount_path,
                marker,
                registered,
                probed_volume_id,
            })
        })
        .collect()
}

/// One flow that `nodh backup --auto` should run, resolved from a mounted, registered
/// device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoTarget {
    /// The flow's name, as `nodh backup` expects it.
    pub flow_name: String,
    /// Where its destination is mounted right now.
    pub mount_path: PathBuf,
    /// Whether the catalog's recorded volume UUID disagrees with what is mounted here —
    /// carried through from [`DeviceReport::volume_id_mismatch`] so the caller can warn
    /// once per flow before running it.
    pub volume_id_mismatch: bool,
}

/// Resolves `--auto`'s target list from an already-completed [`list`] scan.
///
/// Only registered devices carry any targets — an unmarked or orphaned mount has no
/// catalog row, so no `dst_id` to look flows up by. A registered device with no flow
/// writing to it (a source-only location, or one with no flows at all) contributes
/// nothing either.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Catalog`] if a flow lookup fails.
pub fn targets_for(conn: &Connection, reports: &[DeviceReport]) -> Result<Vec<AutoTarget>> {
    let mut targets = Vec::new();
    for report in reports {
        let Some(row) = &report.registered else {
            continue;
        };
        for flow in flows::list_by_dst(conn, row.id)? {
            targets.push(AutoTarget {
                flow_name: flow.flow.name,
                mount_path: report.mount_path.clone(),
                volume_id_mismatch: report.volume_id_mismatch(),
            });
        }
    }
    Ok(targets)
}

/// Reads `.nodh/location.json` off one candidate mount path.
fn read_marker(mount_path: &Path) -> Marker {
    if !location_file::exists(mount_path) {
        return Marker::Absent;
    }
    match location_file::read(mount_path) {
        Ok(manifest) => Marker::Present(manifest),
        Err(e) => Marker::Unreadable(e.user_message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::{Flow, Location, LocationCaps, LocationKind};
    use std::fs;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-devices-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::remove_dir_all(&path).ok();
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn sub(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(&path).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn db() -> Connection {
        let mut conn = nodh_index::connection::open_in_memory().unwrap();
        nodh_index::migrate(&mut conn).unwrap();
        conn
    }

    fn seed_location(conn: &Connection, uuid: &str, name: &str) -> i64 {
        locations::insert(
            conn,
            &Location {
                uuid: uuid.to_owned(),
                name: name.to_owned(),
                kind: LocationKind::Local,
                path: PathBuf::from(format!("/placeholder/{name}")),
                volume_id: None,
                caps: LocationCaps::default(),
                s3: None,
                probed_at: None,
                created_at: "2026-08-07T00:00:00Z".to_owned(),
            },
        )
        .unwrap()
    }

    fn write_marker(mount_path: &Path, uuid: &str) {
        location_file::write(
            mount_path,
            &LocationManifest::new(
                uuid,
                LocationCaps::default(),
                "test-host",
                "2026-08-07T00:00:00Z",
            ),
        )
        .unwrap();
    }

    #[test]
    fn an_empty_scan_root_yields_no_reports() {
        let root = TempDir::new("empty");
        assert!(list(&db(), Some(&root.0)).unwrap().is_empty());
    }

    #[test]
    fn a_directory_with_no_marker_is_absent() {
        let root = TempDir::new("nomark");
        root.sub("Untouched");
        let reports = list(&db(), Some(&root.0)).unwrap();
        assert_eq!(reports.len(), 1);
        assert!(matches!(reports[0].marker, Marker::Absent));
        assert!(reports[0].registered.is_none());
    }

    #[test]
    fn a_readable_marker_matches_a_registered_location() {
        let root = TempDir::new("match");
        let conn = db();
        seed_location(&conn, "uuid-hdd", "hdd");
        let mount = root.sub("MyHDD");
        write_marker(&mount, "uuid-hdd");

        let reports = list(&conn, Some(&root.0)).unwrap();
        assert_eq!(reports.len(), 1);
        assert!(matches!(reports[0].marker, Marker::Present(_)));
        assert_eq!(
            reports[0]
                .registered
                .as_ref()
                .map(|r| r.location.name.as_str()),
            Some("hdd")
        );
    }

    #[test]
    fn a_marker_whose_uuid_is_not_in_the_catalog_is_unmatched() {
        let root = TempDir::new("orphan");
        let mount = root.sub("Stray");
        write_marker(&mount, "uuid-nobody-knows");

        let reports = list(&db(), Some(&root.0)).unwrap();
        assert_eq!(reports.len(), 1);
        assert!(matches!(reports[0].marker, Marker::Present(_)));
        assert!(reports[0].registered.is_none());
    }

    #[test]
    fn a_corrupt_marker_is_reported_not_silently_absent() {
        let root = TempDir::new("corrupt");
        let mount = root.sub("Broken");
        fs::create_dir_all(mount.join(".nodh")).unwrap();
        fs::write(mount.join(".nodh").join("location.json"), b"not json").unwrap();

        let reports = list(&db(), Some(&root.0)).unwrap();
        assert_eq!(reports.len(), 1);
        assert!(matches!(reports[0].marker, Marker::Unreadable(_)));
        assert!(reports[0].registered.is_none());
    }

    fn report_with(volume_id: Option<&str>, probed: Option<&str>) -> DeviceReport {
        let conn = db();
        let id = seed_location(&conn, "uuid-x", "x");
        if let Some(v) = volume_id {
            locations::update_volume_id(&conn, id, Some(v)).unwrap();
        }
        let registered = locations::find_by_uuid(&conn, "uuid-x").unwrap();
        DeviceReport {
            mount_path: PathBuf::from("/placeholder"),
            marker: Marker::Absent,
            registered,
            probed_volume_id: probed.map(str::to_owned),
        }
    }

    #[test]
    fn volume_id_mismatch_is_false_when_either_side_is_unknown() {
        assert!(!report_with(None, Some("live-uuid")).volume_id_mismatch());
        assert!(!report_with(Some("recorded-uuid"), None).volume_id_mismatch());
    }

    #[test]
    fn volume_id_mismatch_is_true_only_when_both_sides_disagree() {
        assert!(!report_with(Some("same"), Some("same")).volume_id_mismatch());
        assert!(report_with(Some("recorded"), Some("different")).volume_id_mismatch());
    }

    fn seed_flow(conn: &Connection, name: &str, src_id: i64, dst_id: i64) {
        flows::insert(
            conn,
            &Flow {
                uuid: format!("uuid-{name}"),
                name: name.to_owned(),
                src_id,
                dst_id,
                dest_prefix: PathBuf::from(name),
                excludes: Vec::new(),
                created_at: "2026-08-07T00:00:00Z".to_owned(),
            },
        )
        .unwrap();
    }

    #[test]
    fn targets_for_resolves_flows_whose_destination_is_registered() {
        let conn = db();
        let src = seed_location(&conn, "uuid-src", "src");
        let dst = seed_location(&conn, "uuid-dst", "dst");
        seed_flow(&conn, "nightly", src, dst);

        let registered = locations::find_by_uuid(&conn, "uuid-dst").unwrap();
        let report = DeviceReport {
            mount_path: PathBuf::from("/Volumes/Dst"),
            marker: Marker::Absent,
            registered,
            probed_volume_id: None,
        };

        let targets = targets_for(&conn, &[report]).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].flow_name, "nightly");
        assert_eq!(targets[0].mount_path, PathBuf::from("/Volumes/Dst"));
        assert!(!targets[0].volume_id_mismatch);
    }

    #[test]
    fn targets_for_skips_unregistered_devices() {
        let report = DeviceReport {
            mount_path: PathBuf::from("/Volumes/Stray"),
            marker: Marker::Absent,
            registered: None,
            probed_volume_id: None,
        };
        assert!(targets_for(&db(), &[report]).unwrap().is_empty());
    }

    #[test]
    fn targets_for_is_empty_for_a_registered_location_with_no_flows() {
        let conn = db();
        seed_location(&conn, "uuid-lonely", "lonely");
        let registered = locations::find_by_uuid(&conn, "uuid-lonely").unwrap();
        let report = DeviceReport {
            mount_path: PathBuf::from("/Volumes/Lonely"),
            marker: Marker::Absent,
            registered,
            probed_volume_id: None,
        };
        assert!(targets_for(&conn, &[report]).unwrap().is_empty());
    }

    #[test]
    fn targets_for_carries_the_mismatch_flag_through() {
        let conn = db();
        let src = seed_location(&conn, "uuid-src2", "src2");
        let dst = seed_location(&conn, "uuid-dst2", "dst2");
        locations::update_volume_id(&conn, dst, Some("recorded")).unwrap();
        seed_flow(&conn, "mirror", src, dst);

        let registered = locations::find_by_uuid(&conn, "uuid-dst2").unwrap();
        let report = DeviceReport {
            mount_path: PathBuf::from("/Volumes/Dst2"),
            marker: Marker::Absent,
            registered,
            probed_volume_id: Some("different".to_owned()),
        };

        let targets = targets_for(&conn, &[report]).unwrap();
        assert_eq!(targets.len(), 1);
        assert!(targets[0].volume_id_mismatch);
    }
}
