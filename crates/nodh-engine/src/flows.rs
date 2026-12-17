//! Creating, listing and removing flows.

use crate::backend;
use nodh_core::flow::{
    normalize_prefix, validate_folder_free, validate_pair, validate_prefix_free,
};
use nodh_core::name::validate as validate_name;
use nodh_core::{Flow, Location, LocationKind, LocationManifest, NodhError, Result, ScanCfg, time};
use nodh_index::store::{flows, locations};
use nodh_index::{Connection, FlowRow, location_file};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What `nodh flow add` was asked for.
#[derive(Debug, Clone)]
pub struct AddRequest {
    /// Name of the location to read from.
    pub from: String,
    /// Name of the location to write to.
    pub to: String,
    /// The flow's own name; derived from the two location names when absent.
    pub name: Option<String>,
    /// Subdirectory under the destination's `data/`; defaults to the flow name.
    pub prefix: Option<PathBuf>,
    /// Glob patterns to skip on every run of this flow.
    pub excludes: Vec<String>,
}

/// A flow with both of its locations resolved, for display and for running.
#[derive(Debug, Clone)]
pub struct FlowDetail {
    /// The flow row.
    pub flow: Flow,
    /// Primary key of the flow.
    pub id: i64,
    /// Where files are read from.
    pub src: Location,
    /// Where files are written to.
    pub dst: Location,
}

impl FlowDetail {
    /// Where this flow's mirror tree lives: a directory under `data/` on a drive, or
    /// `<bucket>/<prefix>` for a bucket, which has no `data/` level.
    #[must_use]
    pub fn dest_root(&self) -> PathBuf {
        if self.dst.kind == LocationKind::S3 {
            return self.dst.path.join(&self.flow.dest_prefix);
        }
        self.dst
            .path
            .join(location_file::DATA_DIR)
            .join(&self.flow.dest_prefix)
    }

    /// [`Self::dest_root`] for a person to read. A bucket is shown as `s3://bucket/prefix`,
    /// the form every S3 tool takes.
    #[must_use]
    pub fn dest_label(&self) -> String {
        self.label(&self.dest_root(), &self.flow.dest_prefix)
    }

    /// [`Self::dest_label`] for one entry at `rel_path`.
    #[must_use]
    pub fn dest_path_label(&self, rel_path: &Path) -> String {
        self.label(
            &self.dest_path(rel_path),
            &self.flow.dest_prefix.join(rel_path),
        )
    }

    /// `path` on a drive, or the key in a bucket.
    fn label(&self, path: &Path, key: &Path) -> String {
        match &self.dst.s3 {
            Some(config) => format!(
                "s3://{}/{}",
                config.bucket,
                nodh_core::slash_path::to_slash_lossy(key)
            ),
            None => path.display().to_string(),
        }
    }

    /// Absolute path of the catalog entry `rel_path` on the destination, with its names
    /// mapped when the destination needs it
    /// ([`nodh_core::LocationCaps::needs_name_mapping`]). Use this, not
    /// `dest_root().join(..)`, to reach a backed-up file.
    #[must_use]
    pub fn dest_path(&self, rel_path: &Path) -> PathBuf {
        self.dest_root().join(self.dst.caps.to_disk(rel_path))
    }
}

/// Pairs two registered locations and prepares the destination.
///
/// This is where `.nodh/` first appears on the destination drive, and the reason it
/// is here rather than at `nodh location add`: until a location is named as a
/// destination, `nodh` has no business writing into it.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if either name is unregistered,
/// [`NodhError::Validation`] if the pair overlaps or the name is malformed,
/// [`NodhError::NameTaken`] if the flow name is in use, [`NodhError::Destination`] if the
/// destination layout cannot be created, or [`NodhError::Catalog`] if the write fails.
pub fn add(conn: &Connection, req: &AddRequest) -> Result<FlowDetail> {
    let src = locations::require_by_name(conn, &req.from)?;
    let dst = locations::require_by_name(conn, &req.to)?;
    validate_locations(&src.location, &dst.location)?;

    let name = match &req.name {
        Some(name) => name.clone(),
        None => format!("{}-to-{}", src.location.name, dst.location.name),
    };
    validate_name(&name)?;

    let dest_prefix = resolve_prefix(conn, req, &name, dst.id, &dst.location)?;

    let flow = Flow {
        uuid: uuid::Uuid::new_v4().to_string(),
        name,
        src_id: src.id,
        dst_id: dst.id,
        dest_prefix,
        excludes: req.excludes.clone(),
        created_at: time::now_rfc3339(),
    };

    // The catalog row first: a destination carrying an unreferenced `.nodh/` is
    // inert, whereas a flow row pointing at a destination that was never prepared
    // fails on the first backup with nothing to explain why.
    let id = flows::insert(conn, &flow)?;
    // A disconnected destination can still be a valid saved relationship. The next
    // backup run will prepare its layout once the destination is available.
    if dst.location.path.exists() {
        prepare_destination(&dst.location, &flow.dest_prefix)?;
    }

    Ok(FlowDetail {
        flow,
        id,
        src: src.location,
        dst: dst.location,
    })
}

/// Refuses a pair where one location holds the other.
///
/// Only like kinds can overlap: a bucket is never inside a folder. Two buckets overlap when
/// they are the same bucket at the same endpoint, since a name is unique only within one.
fn validate_locations(src: &Location, dst: &Location) -> Result<()> {
    if src.kind != dst.kind {
        return Ok(());
    }
    if let (Some(from), Some(to)) = (&src.s3, &dst.s3) {
        // Compared by config, not by path: an S3 location's path is only a label.
        if from.endpoint == to.endpoint && from.bucket == to.bucket {
            return Err(NodhError::Validation {
                message: format!(
                    "the source and destination are the same bucket ({}): the backup would copy \
                     its own output back into itself",
                    from.bucket
                ),
            });
        }
        return Ok(());
    }
    validate_pair(
        &src.path,
        &dst.path,
        src.caps.case_sensitive && dst.caps.case_sensitive,
    )
}

/// The folder under the destination's `data/` that a new flow will own.
///
/// The flow name when no prefix was given. Refuses a folder that overlaps another
/// flow's folder (see [`check_overlap`]).
fn resolve_prefix(
    conn: &Connection,
    req: &AddRequest,
    name: &str,
    dst_id: i64,
    dst: &Location,
) -> Result<PathBuf> {
    let prefix = req.prefix.clone().unwrap_or_else(|| PathBuf::from(name));
    let prefix = normalize_prefix(&prefix)?;
    check_overlap(conn, None, dst_id, dst, &prefix)
        .map_err(|err| with_hint(err, "Choose a different --prefix"))?;
    Ok(prefix)
}

/// Rejects a flow folder that shares files with another flow's folder.
///
/// Each flow mirrors its source into its folder and prunes what the source no longer
/// has, so two flows in one folder, or in nested folders, delete each other's backups.
/// This compares the prefix with every flow on the same destination
/// ([`validate_prefix_free`]), and the full folder with every flow on the other local
/// destinations ([`validate_folder_free`]). The second check finds Locations nested on
/// one disk. Flow `except` is skipped, so a flow does not conflict with itself.
///
/// `flow add` calls this before it writes. A backup run calls it too, because flows
/// added before this check existed can already overlap.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] that names the flow in the way, or
/// [`NodhError::Catalog`] if the flows cannot be read.
pub fn check_overlap(
    conn: &Connection,
    except: Option<i64>,
    dst_id: i64,
    dst: &Location,
    prefix: &Path,
) -> Result<()> {
    let others: Vec<FlowRow> = flows::list(conn)?
        .into_iter()
        .filter(|row| Some(row.id) != except)
        .collect();

    validate_prefix_free(
        prefix,
        others
            .iter()
            .filter(|row| row.flow.dst_id == dst_id)
            .map(|row| (row.flow.name.as_str(), row.flow.dest_prefix.as_path())),
        dst.caps.case_sensitive,
    )?;

    if dst.kind != LocationKind::Local {
        return Ok(());
    }
    let local_dsts: HashMap<i64, Location> = locations::list(conn)?
        .into_iter()
        .filter(|row| row.id != dst_id && row.location.kind == LocationKind::Local)
        .map(|row| (row.id, row.location))
        .collect();
    let mut case_sensitive = dst.caps.case_sensitive;
    let folders: Vec<(&str, PathBuf)> = others
        .iter()
        .filter_map(|row| {
            let other_dst = local_dsts.get(&row.flow.dst_id)?;
            case_sensitive &= other_dst.caps.case_sensitive;
            Some((
                row.flow.name.as_str(),
                data_folder(other_dst, &row.flow.dest_prefix),
            ))
        })
        .collect();
    validate_folder_free(
        &data_folder(dst, prefix),
        folders
            .iter()
            .map(|(name, folder)| (*name, folder.as_path())),
        case_sensitive,
    )
}

/// The absolute folder a flow with `prefix` mirrors into on `dst`.
///
/// A stored prefix that fails to normalize predates the prefix check. It is joined as
/// stored, as [`validate_prefix_free`] compares it.
fn data_folder(dst: &Location, prefix: &Path) -> PathBuf {
    let prefix = normalize_prefix(prefix).unwrap_or_else(|_| prefix.to_path_buf());
    dst.path.join(location_file::DATA_DIR).join(prefix)
}

/// Adds a next step to a [`NodhError::Validation`] message. Other errors pass through.
pub(crate) fn with_hint(err: NodhError, hint: &str) -> NodhError {
    match err {
        NodhError::Validation { message } => NodhError::Validation {
            message: format!("{message}. {hint}"),
        },
        other => other,
    }
}

/// What [`add`] would create, without writing to the catalog or the destination.
///
/// Backs `--dry-run`. Every check `add` performs runs here too, so a dry run that
/// prints a plan is a promise the real run can keep.
///
/// # Errors
///
/// As [`add`], minus the write failures.
pub fn preview(conn: &Connection, req: &AddRequest) -> Result<FlowDetail> {
    let src = locations::require_by_name(conn, &req.from)?;
    let dst = locations::require_by_name(conn, &req.to)?;
    validate_locations(&src.location, &dst.location)?;

    let name = match &req.name {
        Some(name) => name.clone(),
        None => format!("{}-to-{}", src.location.name, dst.location.name),
    };
    validate_name(&name)?;

    let dest_prefix = resolve_prefix(conn, req, &name, dst.id, &dst.location)?;

    Ok(FlowDetail {
        flow: Flow {
            uuid: String::new(),
            name,
            src_id: src.id,
            dst_id: dst.id,
            dest_prefix,
            excludes: req.excludes.clone(),
            created_at: time::now_rfc3339(),
        },
        id: 0,
        src: src.location,
        dst: dst.location,
    })
}

/// Writes `.nodh/location.json`, `.nodh/tmp/` and `data/<dest_prefix>/`.
///
/// Does nothing for a bucket: an object's folders exist with the object.
///
/// Idempotent, and public because `nodh backup` calls it too. A drive that was
/// reformatted, or replaced, since `nodh flow add` has no `.nodh/` on it any more, and
/// a run that refused to rebuild it would strand the flow with nothing to say but that
/// a directory was missing.
///
/// A second flow into the same drive finds the layout already present and leaves the
/// existing manifest — and therefore the existing UUID — alone, because that UUID is
/// what `nodh backup --auto` matches a mounted volume against.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the layout cannot be created.
pub fn prepare_destination(dst: &Location, dest_prefix: &Path) -> Result<()> {
    if !backend::keeps_index_files(dst) {
        return Ok(());
    }
    location_file::create_layout(&dst.path)?;

    let tree = location_file::data_path(&dst.path).join(dest_prefix);
    std::fs::create_dir_all(&tree).map_err(|e| NodhError::destination_io(&tree, e))?;

    if location_file::exists(&dst.path) {
        return Ok(());
    }

    let manifest = LocationManifest::new(
        dst.uuid.clone(),
        dst.caps.clone(),
        crate::host::name(),
        time::now_rfc3339(),
    );
    location_file::write(&dst.path, &manifest)
}

/// Every flow, in creation order, with both locations resolved.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if a query fails, or [`NodhError::NotFound`] if a flow
/// references a location that is no longer in the catalog — which the foreign keys
/// should make impossible.
pub fn list(conn: &Connection) -> Result<Vec<FlowDetail>> {
    flows::list(conn)?
        .into_iter()
        .map(|row| detail(conn, row))
        .collect()
}

/// Looks a flow up by name, with both locations resolved.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if no flow has that name.
pub fn get(conn: &Connection, name: &str) -> Result<FlowDetail> {
    let row = flows::require_by_name(conn, name)?;
    detail(conn, row)
}

/// Checks that `name` could be given to a flow, without writing anything.
///
/// The form-side twin of the check inside `add` and `edit`. `except` is the flow being
/// renamed, if any.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the name breaks the naming rule,
/// [`NodhError::NameTaken`] if another flow uses it (ignoring case), or
/// [`NodhError::Catalog`] if the lookup fails.
pub fn check_name(conn: &Connection, name: &str, except: Option<i64>) -> Result<()> {
    validate_name(name)?;
    flows::ensure_name_free(conn, name, except)
}

/// What `nodh flow edit` was asked to change. `None` leaves a field as it is.
///
/// Source, destination and prefix are absent on purpose. Existing backups live under
/// the prefix on that destination; changing any of the three would leave them behind
/// with no flow that knows about them. A different pairing is a new flow.
#[derive(Debug, Clone, Default)]
pub struct EditRequest {
    /// The new name.
    pub name: Option<String>,
    /// The full new exclude list, replacing the old one.
    pub excludes: Option<Vec<String>>,
}

/// Changes a flow and returns it with both locations resolved.
///
/// Everything is checked before anything is written, so a bad exclude pattern does
/// not leave a half-applied rename behind. The destination folder keeps its name:
/// see [`flows::rename`].
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if `name` is unknown, [`NodhError::Validation`] if the
/// new name or an exclude pattern is malformed, [`NodhError::NameTaken`] if another flow
/// uses the new name (ignoring case), or [`NodhError::Catalog`] if a write fails.
pub fn edit(conn: &Connection, name: &str, req: &EditRequest) -> Result<FlowDetail> {
    let mut detail = get(conn, name)?;

    if let Some(new_name) = &req.name {
        check_name(conn, new_name, Some(detail.id))?;
    }
    if let Some(excludes) = &req.excludes {
        ScanCfg::new(excludes)?;
    }

    if let Some(new_name) = &req.name {
        flows::rename(conn, detail.id, new_name)?;
        detail.flow.name.clone_from(new_name);
    }
    if let Some(excludes) = &req.excludes {
        flows::set_excludes(conn, detail.id, excludes)?;
        detail.flow.excludes.clone_from(excludes);
    }
    Ok(detail)
}

/// Removes a flow and every file and run row belonging to it.
///
/// The destination's files are left alone. Deleting a flow says "stop tracking this
/// pairing", not "throw away the backup" — and the mirror tree is browsable without
/// `nodh`, so it stays useful after the catalog forgets about it.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the name is unknown, or [`NodhError::Catalog`] if
/// the delete fails.
pub fn remove(conn: &Connection, name: &str) -> Result<FlowDetail> {
    let detail = get(conn, name)?;
    flows::remove(conn, detail.id)?;
    Ok(detail)
}

/// Resolves a flow row's two location ids into full locations.
fn detail(conn: &Connection, row: FlowRow) -> Result<FlowDetail> {
    let src = locations::require_by_id(conn, row.flow.src_id)?;
    let dst = locations::require_by_id(conn, row.flow.dst_id)?;
    Ok(FlowDetail {
        flow: row.flow,
        id: row.id,
        src: src.location,
        dst: dst.location,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::tests::{TempDir, db, request};
    use std::fs;

    /// A catalog with `docs` and `hdd` registered as separate temp directories.
    fn seeded(tag: &str) -> (Connection, TempDir) {
        let dir = TempDir::new(tag);
        let conn = db();
        let src = dir.sub("docs");
        let dst = dir.sub("hdd");
        crate::locations::add(&conn, &request(&src, Some("docs"))).unwrap();
        crate::locations::add(&conn, &request(&dst, Some("hdd"))).unwrap();
        (conn, dir)
    }

    fn req(from: &str, to: &str, name: Option<&str>) -> AddRequest {
        AddRequest {
            from: from.to_owned(),
            to: to.to_owned(),
            name: name.map(ToOwned::to_owned),
            prefix: None,
            excludes: Vec::new(),
        }
    }

    #[test]
    fn a_flow_pairs_two_registered_locations() {
        let (conn, _dir) = seeded("pair");
        let detail = add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();

        assert_eq!(detail.flow.name, "nightly");
        assert_eq!(detail.src.name, "docs");
        assert_eq!(detail.dst.name, "hdd");
        assert_eq!(detail.flow.dest_prefix, PathBuf::from("nightly"));
    }

    #[test]
    fn adding_a_flow_prepares_the_destination_and_only_the_destination() {
        let (conn, dir) = seeded("prepare");
        let detail = add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();

        assert!(location_file::exists(&detail.dst.path), "no location.json");
        assert!(location_file::tmp_path(&detail.dst.path).is_dir());
        assert!(
            !dir.0.join("docs").join(".nodh").exists(),
            "the source must be left untouched"
        );
    }

    #[test]
    fn the_destination_marker_carries_the_locations_own_uuid() {
        // `nodh backup --auto` matches this against the catalog to find a drive among
        // the mounted volumes, so a fresh UUID here would orphan the drive.
        let (conn, _dir) = seeded("uuid");
        let detail = add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();

        let manifest = location_file::read(&detail.dst.path).unwrap();
        assert_eq!(manifest.location_uuid, detail.dst.uuid);
    }

    #[test]
    fn a_second_flow_into_one_drive_keeps_the_first_manifest() {
        let (conn, _dir) = seeded("second");
        let first = add(&conn, &req("docs", "hdd", Some("photos"))).unwrap();
        let before = location_file::read(&first.dst.path).unwrap();

        add(&conn, &req("docs", "hdd", Some("videos"))).unwrap();
        assert_eq!(location_file::read(&first.dst.path).unwrap(), before);
    }

    #[test]
    fn two_flows_into_one_drive_get_separate_trees() {
        let (conn, _dir) = seeded("trees");
        let photos = add(&conn, &req("docs", "hdd", Some("photos"))).unwrap();
        let videos = add(&conn, &req("docs", "hdd", Some("videos"))).unwrap();
        assert_ne!(photos.dest_root(), videos.dest_root());
        assert!(photos.dest_root().ends_with("data/photos"));
    }

    #[test]
    fn a_flow_name_is_derived_when_none_is_given() {
        let (conn, _dir) = seeded("derived");
        let detail = add(&conn, &req("docs", "hdd", None)).unwrap();
        assert_eq!(detail.flow.name, "docs-to-hdd");
    }

    #[test]
    fn a_flow_into_a_subdirectory_of_the_source_is_refused() {
        // The unbounded-walk case. Nothing in the schema catches it, because these
        // are two distinct locations.
        let dir = TempDir::new("nested");
        let conn = db();
        let outer = dir.sub("tree");
        let inner = dir.sub("tree/backups");
        crate::locations::add(&conn, &request(&outer, Some("outer"))).unwrap();
        crate::locations::add(&conn, &request(&inner, Some("inner"))).unwrap();

        let err = add(&conn, &req("outer", "inner", Some("bad"))).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("its own output"), "{err}");
        assert!(
            !inner.join(".nodh").exists(),
            "a refused flow must not have prepared the destination"
        );
    }

    #[test]
    fn a_flow_naming_an_unregistered_location_is_not_found() {
        let (conn, _dir) = seeded("unknown");
        assert_eq!(
            add(&conn, &req("docs", "nope", Some("x")))
                .unwrap_err()
                .exit_code(),
            5
        );
    }

    #[test]
    fn removing_a_flow_leaves_the_backed_up_files_alone() {
        // "Stop tracking this pairing" is not "throw away the backup". The mirror tree
        // is browsable without nodh and stays useful after the catalog forgets it.
        let (conn, _dir) = seeded("rmflow");
        let detail = add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();
        fs::create_dir_all(detail.dest_root()).unwrap();
        fs::write(detail.dest_root().join("a.txt"), b"x").unwrap();

        remove(&conn, "nightly").unwrap();
        assert!(list(&conn).unwrap().is_empty());
        assert!(detail.dest_root().join("a.txt").is_file());
    }

    #[test]
    fn a_location_used_by_a_flow_cannot_be_removed() {
        let (conn, _dir) = seeded("inuse");
        add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();

        let err = crate::locations::remove(&conn, "docs").unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.user_message().contains("nodh flow rm nightly"), "{err}");
    }

    #[test]
    fn removing_the_flow_unblocks_removing_its_locations() {
        let (conn, _dir) = seeded("unblock");
        add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();
        remove(&conn, "nightly").unwrap();
        crate::locations::remove(&conn, "docs").unwrap();
        crate::locations::remove(&conn, "hdd").unwrap();
    }

    #[test]
    fn preview_plans_without_creating_anything() {
        let (conn, dir) = seeded("preview");
        let planned = preview(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();

        assert_eq!(planned.flow.name, "nightly");
        assert!(planned.dest_root().ends_with("data/nightly"));
        assert!(list(&conn).unwrap().is_empty(), "preview wrote a flow row");
        assert!(
            !dir.0.join("hdd").join(".nodh").exists(),
            "preview prepared the destination"
        );
    }

    #[test]
    fn preview_refuses_everything_add_would() {
        // A dry run that prints a plan the real run then rejects is worse than no dry
        // run at all.
        let (conn, _dir) = seeded("previewbad");
        assert!(preview(&conn, &req("docs", "nope", Some("x"))).is_err());
        assert!(preview(&conn, &req("docs", "hdd", Some("bad/name"))).is_err());
    }

    #[test]
    fn excludes_are_stored_with_the_flow() {
        // So a scheduled run does not depend on whoever typed the last command
        // remembering to pass them again.
        let (conn, _dir) = seeded("excludes");
        let mut request = req("docs", "hdd", Some("nightly"));
        request.excludes = vec!["*.tmp".to_owned()];
        add(&conn, &request).unwrap();

        assert_eq!(get(&conn, "nightly").unwrap().flow.excludes, ["*.tmp"]);
    }

    #[test]
    fn edit_renames_and_replaces_excludes_together() {
        let (conn, _dir) = seeded("edit");
        add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();

        let edited = edit(
            &conn,
            "nightly",
            &EditRequest {
                name: Some("Nightly docs".to_owned()),
                excludes: Some(vec!["*.tmp".to_owned()]),
            },
        )
        .unwrap();

        assert_eq!(edited.flow.name, "Nightly docs");
        let stored = get(&conn, "Nightly docs").unwrap();
        assert_eq!(stored.flow.excludes, ["*.tmp"]);
        assert_eq!(stored.flow.dest_prefix, PathBuf::from("nightly"));
    }

    #[test]
    fn a_bad_exclude_pattern_leaves_the_name_unchanged() {
        let (conn, _dir) = seeded("edit-bad-glob");
        add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();

        let err = edit(
            &conn,
            "nightly",
            &EditRequest {
                name: Some("renamed".to_owned()),
                excludes: Some(vec!["[".to_owned()]),
            },
        )
        .unwrap_err();

        assert!(matches!(err, NodhError::Validation { .. }), "{err:?}");
        assert!(
            get(&conn, "nightly").is_ok(),
            "the rename must not be applied"
        );
    }

    #[test]
    fn edit_refuses_a_malformed_name() {
        let (conn, _dir) = seeded("edit-bad-name");
        add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();
        let err = edit(
            &conn,
            "nightly",
            &EditRequest {
                name: Some("a:b".to_owned()),
                excludes: None,
            },
        )
        .unwrap_err();
        assert!(matches!(err, NodhError::Validation { .. }), "{err:?}");
    }

    fn with_prefix(from: &str, to: &str, name: &str, prefix: &str) -> AddRequest {
        AddRequest {
            prefix: Some(PathBuf::from(prefix)),
            ..req(from, to, Some(name))
        }
    }

    #[test]
    fn two_sources_cannot_share_one_destination_folder() {
        let (conn, dir) = seeded("shared");
        crate::locations::add(&conn, &request(&dir.sub("music"), Some("music"))).unwrap();
        add(&conn, &with_prefix("docs", "hdd", "a", "shared")).unwrap();

        let err = add(&conn, &with_prefix("music", "hdd", "b", "shared")).unwrap_err();
        assert!(err.to_string().contains("overlaps flow 'a'"), "{err}");
        let err = preview(&conn, &with_prefix("music", "hdd", "b", "shared")).unwrap_err();
        assert!(err.to_string().contains("overlaps flow 'a'"), "{err}");
    }

    #[test]
    fn a_folder_inside_another_flows_folder_is_refused() {
        let (conn, _dir) = seeded("nested");
        add(&conn, &with_prefix("docs", "hdd", "outer", "a")).unwrap();
        let err = add(&conn, &with_prefix("docs", "hdd", "inner", "a/b")).unwrap_err();
        assert!(err.to_string().contains("overlaps flow 'outer'"), "{err}");
    }

    #[test]
    fn the_whole_data_folder_needs_the_destination_to_itself() {
        let (conn, _dir) = seeded("root");
        add(&conn, &with_prefix("docs", "hdd", "root", "")).unwrap();
        let err = add(&conn, &req("docs", "hdd", Some("other"))).unwrap_err();
        assert!(err.to_string().contains("whole data folder"), "{err}");
    }

    #[test]
    fn a_prefix_that_leaves_the_data_folder_is_refused() {
        let (conn, _dir) = seeded("escape");
        let err = add(&conn, &with_prefix("docs", "hdd", "up", "../up")).unwrap_err();
        assert!(err.to_string().contains("relative folder"), "{err}");
        assert!(flows::list(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_flow_folder_inside_another_locations_flow_folder_is_refused() {
        let (conn, dir) = seeded("nested-loc");
        add(&conn, &with_prefix("docs", "hdd", "outer", "photos")).unwrap();
        // A second Location registered inside the first flow's folder on the same disk.
        let inner = dir.sub("hdd/data/photos/phone");
        crate::locations::add(&conn, &request(&inner, Some("phone"))).unwrap();

        let err = add(&conn, &req("docs", "phone", Some("inner"))).unwrap_err();
        assert!(err.to_string().contains("overlaps flow 'outer'"), "{err}");
        assert!(
            err.to_string().contains("Choose a different --prefix"),
            "{err}"
        );
    }

    #[test]
    fn flows_on_separate_locations_of_one_disk_are_allowed() {
        let (conn, dir) = seeded("sibling-loc");
        add(&conn, &req("docs", "hdd", Some("one"))).unwrap();
        let next = dir.sub("hdd2");
        crate::locations::add(&conn, &request(&next, Some("hdd2"))).unwrap();
        add(&conn, &req("docs", "hdd2", Some("two"))).unwrap();
    }

    #[test]
    fn an_existing_overlap_is_found_for_a_stored_flow() {
        let (conn, dir) = seeded("stored");
        crate::locations::add(&conn, &request(&dir.sub("music"), Some("music"))).unwrap();
        let first = add(&conn, &with_prefix("docs", "hdd", "a", "shared")).unwrap();
        let mut legacy = first.flow.clone();
        legacy.uuid = "legacy".to_owned();
        legacy.name = "b".to_owned();
        legacy.src_id = locations::require_by_name(&conn, "music").unwrap().id;
        flows::insert(&conn, &legacy).unwrap();

        let err = check_overlap(
            &conn,
            Some(first.id),
            first.flow.dst_id,
            &first.dst,
            &first.flow.dest_prefix,
        )
        .unwrap_err();
        assert!(err.to_string().contains("overlaps flow 'b'"), "{err}");
    }

    fn bucket(name: &str, endpoint: &str) -> Location {
        Location {
            uuid: String::new(),
            name: name.to_owned(),
            kind: LocationKind::S3,
            path: PathBuf::from("label"),
            volume_id: None,
            caps: nodh_core::LocationCaps::default(),
            s3: Some(nodh_core::S3Config {
                bucket: name.to_owned(),
                endpoint: Some(endpoint.to_owned()),
                region: None,
                path_style: false,
                credential_env: "NODH_S3_TEST".to_owned(),
            }),
            probed_at: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn a_bucket_destination_is_named_by_bucket_and_prefix_without_a_data_level() {
        let (conn, _dir) = seeded("s3label");
        let mut detail = add(&conn, &req("docs", "hdd", Some("nightly"))).unwrap();
        assert_eq!(
            detail.dest_label(),
            detail.dest_root().display().to_string()
        );

        detail.dst = bucket("backups", "https://one.example");

        assert_eq!(detail.dest_label(), "s3://backups/nightly");
        assert_eq!(
            detail.dest_path_label(&Path::new("a").join("b.txt")),
            "s3://backups/nightly/a/b.txt"
        );
        assert_eq!(detail.dest_root(), PathBuf::from("label").join("nightly"));
    }

    #[test]
    fn two_buckets_overlap_only_when_they_are_one_bucket() {
        let one = bucket("backups", "https://one.example");
        let other_provider = bucket("backups", "https://two.example");
        assert!(validate_locations(&one, &other_provider).is_ok());
        assert!(validate_locations(&one, &one).is_err());
    }
}
