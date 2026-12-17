//! Registering, listing and removing locations.

use nodh_core::name::{slug, validate as validate_name};
use nodh_core::{Location, LocationCaps, LocationKind, NodhError, Result, S3Config, time};
use nodh_index::store::{flows, locations};
use nodh_index::{Connection, LocationRow};
use nodh_os::{Current, Platform as _};
use std::path::{Path, PathBuf};

/// What `nodh location add` was asked for.
#[derive(Debug, Clone)]
pub struct AddRequest {
    /// The path as typed. Canonicalised before anything is written.
    pub path: PathBuf,
    /// The name to register it under; derived from the path when absent.
    pub name: Option<String>,
    /// Which backend should serve it.
    pub kind: LocationKind,
    /// Connection details, required when `kind` is [`LocationKind::S3`] and
    /// disallowed otherwise.
    pub s3: Option<S3Config>,
}

/// Registers a place and records what its filesystem can store.
///
/// Order matters. The path is canonicalised and checked, then probed, and only then
/// inserted — a place that turns out to be unusable leaves nothing behind, in the
/// catalog or on the disk. Nothing is written *into* the location itself: the
/// `.nodh/` directory appears only when a flow first names it as a destination.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the path is not a usable directory or the name
/// is malformed, [`NodhError::LocationExists`] if the path is already registered,
/// [`NodhError::NameTaken`] if the name is, or [`NodhError::Catalog`] if the write fails.
pub fn add(conn: &Connection, req: &AddRequest) -> Result<LocationRow> {
    add_probed(conn, req, crate::backend::probe)
}

/// [`add`] with the caller's own way to measure the place. `probe` is the last step before
/// the insert, so it can also do what must only happen for a place that answers.
pub(crate) fn add_probed(
    conn: &Connection,
    req: &AddRequest,
    probe: impl FnOnce(&Location) -> Result<LocationCaps>,
) -> Result<LocationRow> {
    validate_kind_config(req.kind, req.s3.as_ref())?;
    let (path, volume_id) = resolve_path(req)?;

    // Checked before probing so a duplicate registration does not write probe files
    // into a place the user is about to be told is already known.
    if let Some(existing) = locations::find_by_path(conn, &path)? {
        return Err(NodhError::LocationExists {
            path,
            name: existing.location.name,
        });
    }

    let name = match &req.name {
        Some(name) => {
            validate_name(name)?;
            name.clone()
        }
        None => unique_slug(conn, &path)?,
    };

    let now = time::now_rfc3339();
    let mut location = Location {
        uuid: uuid::Uuid::new_v4().to_string(),
        name,
        kind: req.kind,
        path,
        volume_id,
        caps: LocationCaps::default(),
        s3: req.s3.clone(),
        probed_at: None,
        created_at: now.clone(),
    };
    location.caps = probe(&location)?;
    location.probed_at = Some(now);

    let id = locations::insert(conn, &location)?;
    Ok(LocationRow {
        id,
        location,
        generation: 0,
        snapshot_id: None,
    })
}

/// What [`add`] would register, without touching the catalog.
///
/// Backs `--dry-run`. It still *probes*, because the capability report is the answer
/// the user ran the command to get and the probe cleans up after itself — a dry run
/// that reported "unknown filesystem" would be worse than useless. The name is the
/// raw slug with no collision suffix, since resolving one needs the catalog.
///
/// # Errors
///
/// As [`add`], minus the catalog failures.
pub fn preview(req: &AddRequest) -> Result<LocationRow> {
    preview_probed(req, crate::backend::probe)
}

/// [`preview`] with the caller's own way to measure the place.
pub(crate) fn preview_probed(
    req: &AddRequest,
    probe: impl FnOnce(&Location) -> Result<LocationCaps>,
) -> Result<LocationRow> {
    validate_kind_config(req.kind, req.s3.as_ref())?;
    let (path, volume_id) = resolve_path(req)?;

    let name = match &req.name {
        Some(name) => {
            validate_name(name)?;
            name.clone()
        }
        None => slug(&path),
    };

    let now = time::now_rfc3339();
    let mut location = Location {
        uuid: String::new(),
        name,
        kind: req.kind,
        path,
        volume_id,
        caps: LocationCaps::default(),
        s3: req.s3.clone(),
        probed_at: None,
        created_at: now.clone(),
    };
    location.caps = probe(&location)?;
    location.probed_at = Some(now);

    Ok(LocationRow {
        id: 0,
        location,
        generation: 0,
        snapshot_id: None,
    })
}

/// Every registered location, in registration order.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list(conn: &Connection) -> Result<Vec<LocationRow>> {
    locations::list(conn)
}

/// Looks a location up by name, failing if it is not registered.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if no location has that name.
pub fn get(conn: &Connection, name: &str) -> Result<LocationRow> {
    locations::require_by_name(conn, name)
}

/// What `nodh location edit` was asked to change. `None` leaves a field as it is.
///
/// A struct rather than a bare new name, so S3 connection details can join it later
/// without a second entry point. The path is not here on purpose: a location's path
/// is what it *is*, and a drive that mounts somewhere new is already followed by its
/// volume id.
#[derive(Debug, Clone, Default)]
pub struct EditRequest {
    /// The new name.
    pub name: Option<String>,
}

/// Changes a registered location and returns the updated row.
///
/// A rename touches only the catalog. Nothing on the drive records the name, so a
/// drive that is unplugged right now is renamed just the same.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if `name` is unknown, [`NodhError::Validation`] if the
/// new name breaks the naming rule, [`NodhError::NameTaken`] if another location uses
/// it (ignoring case), or [`NodhError::Catalog`] if the write fails.
pub fn edit(conn: &Connection, name: &str, req: &EditRequest) -> Result<LocationRow> {
    let mut row = locations::require_by_name(conn, name)?;
    if let Some(new_name) = &req.name {
        check_name(conn, new_name, Some(row.id))?;
        locations::rename(conn, row.id, new_name)?;
        row.location.name.clone_from(new_name);
    }
    Ok(row)
}

/// Checks that `name` could be given to a location, without writing anything.
///
/// Lets a form report a bad or taken name next to the name field while the user
/// types, using the same rule `add` and `edit` enforce. `except` is the location
/// being renamed, if any.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the name breaks the naming rule,
/// [`NodhError::NameTaken`] if another location uses it (ignoring case), or
/// [`NodhError::Catalog`] if the lookup fails.
pub fn check_name(conn: &Connection, name: &str, except: Option<i64>) -> Result<()> {
    validate_name(name)?;
    locations::ensure_name_free(conn, name, except)
}

/// Re-measures a location's capabilities and stores the result.
///
/// Worth running after a drive is reformatted, which changes every answer without
/// changing the path.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the name is unknown, [`NodhError::Destination`] if
/// the probe cannot be written, or [`NodhError::Catalog`] if the update fails.
pub fn reprobe(conn: &Connection, name: &str) -> Result<LocationRow> {
    let mut row = locations::require_by_name(conn, name)?;
    if row.location.kind == LocationKind::Local {
        check_usable(&row.location.path)?;
    }

    let caps = crate::backend::probe(&row.location)?;
    let now = time::now_rfc3339();
    locations::update_caps(conn, row.id, &caps, &now)?;

    row.location.caps = caps;
    row.location.probed_at = Some(now);
    Ok(row)
}

/// Removes a location, refusing while any flow still refers to it.
///
/// The database enforces this with `ON DELETE RESTRICT`; the check here exists to name
/// the flow that is in the way, because "FOREIGN KEY constraint failed" tells the user
/// nothing they can act on.
///
/// The S3 keys `nodh` saved for the location are deleted too, unless another one uses them.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the name is unknown, [`NodhError::LocationInUse`] if
/// a flow references it, [`NodhError::Catalog`] if the delete fails, or
/// [`NodhError::Validation`] if only the keys could not be deleted.
pub fn remove(conn: &Connection, name: &str) -> Result<Location> {
    let row = locations::require_by_name(conn, name)?;

    if let Some(flow) = flows::first_using(conn, row.id)? {
        return Err(NodhError::LocationInUse {
            name: row.location.name,
            flow,
        });
    }

    locations::remove(conn, row.id)?;
    crate::s3_keys::forget_unused(conn, &row.location)?;
    Ok(row.location)
}

/// Checks that `s3` is present exactly when `kind` needs it.
///
/// Defends `add`/`preview` as a public API in their own right — `nodh-cli` gates the same
/// rule at the flag layer before it ever gets here, but `nodh-bench` and tests call these
/// functions directly, so the boundary has to hold on its own.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `kind` and `s3` disagree, or if `s3` is present
/// but fails its own validation.
fn validate_kind_config(kind: LocationKind, s3: Option<&S3Config>) -> Result<()> {
    match (kind, s3) {
        (LocationKind::S3, None) => Err(NodhError::Validation {
            message: "location kind is s3 but no s3 config was given".to_owned(),
        }),
        (LocationKind::Local, Some(_)) => Err(NodhError::Validation {
            message: "location kind is local but an s3 config was given".to_owned(),
        }),
        (LocationKind::S3, Some(config)) => config.validate(),
        (LocationKind::Local, None) => Ok(()),
    }
}

/// Resolves what `add`/`preview` should record as `Location::path`/`Location::volume_id`
/// for `req`, branching on `req.kind`.
///
/// Local: canonicalises and checks the path is a writable directory, then probes its
/// volume UUID. No runlock is ever held here — `location add` never touches a flow — so
/// the `diskutil` spawn `volume_uuid` makes has none of the fork/flock hazard
/// `sys::hostname`'s doc describes for a spawn made elsewhere.
///
/// S3: none of that is meaningful — `req.path` isn't a local filesystem path, so it is
/// used as-is (its real convention is decided at `nodh location add --kind s3` time, not
/// here), and there is no local volume to identify.
fn resolve_path(req: &AddRequest) -> Result<(PathBuf, Option<String>)> {
    match req.kind {
        LocationKind::Local => {
            let path = canonicalise(&req.path)?;
            check_usable(&path)?;
            let volume_id = Current::volume_uuid(&path);
            Ok((path, volume_id))
        }
        LocationKind::S3 => Ok((req.path.clone(), None)),
    }
}

/// Resolves a path to its canonical form, reporting a missing path as user error.
///
/// Canonicalising is what stops `/Volumes/HDD/../HDD` and a symlinked mount point from
/// registering as two different locations pointing at one drive.
fn canonicalise(path: &Path) -> Result<PathBuf> {
    Current::canonicalize(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => NodhError::Validation {
            message: format!("{} does not exist", path.display()),
        },
        _ => NodhError::destination_io(path, e),
    })
}

/// Rejects a path that is not a directory this process can write into.
///
/// Writability is checked by writing, not by inspecting mode bits: a read-only mount —
/// an NTFS volume on stock macOS, say — has perfectly ordinary-looking permissions and
/// fails on the first real write. Better to find out now than mid-backup.
fn check_usable(path: &Path) -> Result<()> {
    if !path.is_dir() {
        return Err(NodhError::Validation {
            message: format!("{} is not a directory", path.display()),
        });
    }

    let probe = path.join(".nodh-write-probe");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            std::fs::remove_file(&probe).ok();
            Ok(())
        }
        Err(e) => Err(NodhError::Validation {
            message: format!("{} is not writable ({e})", path.display()),
        }),
    }
}

/// Derives a name from the path, adding a numeric suffix until it is free.
///
/// The suffix loop is bounded rather than `loop`: an unbounded search for a free name
/// is a hang waiting for a pathological catalog, and at a hundred collisions the user
/// wants to pick a name themselves anyway.
fn unique_slug(conn: &Connection, path: &Path) -> Result<String> {
    let base = slug(path);
    if locations::find_by_name(conn, &base)?.is_none() {
        return Ok(base);
    }
    for n in 2..=99 {
        let candidate = format!("{base}-{n}");
        if locations::find_by_name(conn, &candidate)?.is_none() {
            return Ok(candidate);
        }
    }
    Err(NodhError::Validation {
        message: format!("too many locations already named \"{base}\": pass --name"),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    /// What the OS says the folder's filesystem is, so the tests hold on any OS.
    fn fs_type(path: &Path) -> String {
        Current::fs_type_name(path).unwrap()
    }

    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-eng-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::remove_dir_all(&path).ok();
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(crate) fn sub(&self, name: &str) -> PathBuf {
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

    pub(crate) fn db() -> Connection {
        let mut conn = nodh_index::connection::open_in_memory().unwrap();
        nodh_index::migrate(&mut conn).unwrap();
        conn
    }

    pub(crate) fn request(path: &Path, name: Option<&str>) -> AddRequest {
        AddRequest {
            path: path.to_path_buf(),
            name: name.map(ToOwned::to_owned),
            kind: LocationKind::Local,
            s3: None,
        }
    }

    #[test]
    fn check_name_reports_a_taken_name_but_allows_the_row_itself() {
        let dir = TempDir::new("check-name");
        let conn = db();
        let row = add(&conn, &request(&dir.0, Some("Docs"))).unwrap();

        assert!(matches!(
            check_name(&conn, "docs", None),
            Err(NodhError::NameTaken { .. })
        ));
        check_name(&conn, "docs", Some(row.id)).unwrap();
        check_name(&conn, "fresh", None).unwrap();
    }

    #[test]
    fn edit_renames_a_location() {
        let dir = TempDir::new("edit");
        let conn = db();
        add(&conn, &request(&dir.0, Some("docs"))).unwrap();

        let row = edit(
            &conn,
            "docs",
            &EditRequest {
                name: Some("Work docs".to_owned()),
            },
        )
        .unwrap();

        assert_eq!(row.location.name, "Work docs");
        assert_eq!(get(&conn, "Work docs").unwrap().id, row.id);
    }

    #[test]
    fn edit_refuses_a_malformed_name_and_an_unknown_location() {
        let dir = TempDir::new("edit-bad");
        let conn = db();
        add(&conn, &request(&dir.0, Some("docs"))).unwrap();

        let bad = EditRequest {
            name: Some("a/b".to_owned()),
        };
        assert!(matches!(
            edit(&conn, "docs", &bad),
            Err(NodhError::Validation { .. })
        ));
        assert!(matches!(
            edit(&conn, "nope", &EditRequest::default()),
            Err(NodhError::NotFound { .. })
        ));
    }

    #[test]
    fn adding_a_location_probes_it_and_records_the_answer() {
        let dir = TempDir::new("add");
        let conn = db();
        let row = add(&conn, &request(&dir.0, Some("docs"))).unwrap();

        assert_eq!(row.location.name, "docs");
        assert_eq!(
            row.location.caps.fs_type,
            fs_type(&dir.0),
            "caps must be probed"
        );
        assert!(row.location.probed_at.is_some());
        // The OS's own answer for the folder: a real mount on macOS always has one, and a
        // container's overlay mount on Linux has none.
        assert_eq!(row.location.volume_id, Current::volume_uuid(&dir.0));
    }

    #[test]
    fn preview_probes_the_volume_id_too() {
        let dir = TempDir::new("preview-vol");
        let row = preview(&request(&dir.0, Some("docs"))).unwrap();
        // The OS's own answer for the folder: a real mount on macOS always has one, and a
        // container's overlay mount on Linux has none.
        assert_eq!(row.location.volume_id, Current::volume_uuid(&dir.0));
    }

    #[test]
    fn adding_a_location_writes_nothing_into_it() {
        // Registering a folder as a possible source must leave no trace. `.nodh/`
        // appears only when a flow names it as a destination.
        let dir = TempDir::new("clean");
        add(&db(), &request(&dir.0, Some("docs"))).unwrap();

        let entries: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(std::result::Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert!(entries.is_empty(), "add left {entries:?} behind");
    }

    #[test]
    fn a_name_is_derived_when_none_is_given() {
        let dir = TempDir::new("slug");
        let conn = db();
        let sub = dir.sub("My Documents");
        let row = add(&conn, &request(&sub, None)).unwrap();
        assert_eq!(row.location.name, "my-documents");
    }

    #[test]
    fn derived_names_get_a_suffix_rather_than_colliding() {
        let dir = TempDir::new("suffix");
        let conn = db();
        let a = dir.sub("one/photos");
        let b = dir.sub("two/photos");

        assert_eq!(
            add(&conn, &request(&a, None)).unwrap().location.name,
            "photos"
        );
        assert_eq!(
            add(&conn, &request(&b, None)).unwrap().location.name,
            "photos-2"
        );
    }

    #[test]
    fn the_same_place_cannot_be_registered_twice() {
        let dir = TempDir::new("dup");
        let conn = db();
        add(&conn, &request(&dir.0, Some("first"))).unwrap();

        let err = add(&conn, &request(&dir.0, Some("second"))).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("first"), "{err}");
    }

    #[test]
    fn a_path_reached_two_ways_is_one_location() {
        // `/tmp/x/sub/..` and `/tmp/x` are the same drive and must not become two
        // registrations with two independent sets of file state.
        let dir = TempDir::new("canon");
        let conn = db();
        dir.sub("sub");
        add(&conn, &request(&dir.0.join("sub").join(".."), Some("a"))).unwrap();

        assert!(add(&conn, &request(&dir.0, Some("b"))).is_err());
    }

    #[test]
    fn a_missing_path_is_a_validation_error() {
        let dir = TempDir::new("missing");
        let err = add(&db(), &request(&dir.0.join("nope"), Some("x"))).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("does not exist"), "{err}");
    }

    #[test]
    fn a_file_is_not_a_location() {
        let dir = TempDir::new("file");
        let file = dir.0.join("a.txt");
        fs::write(&file, b"x").unwrap();
        let err = add(&db(), &request(&file, Some("x"))).unwrap_err();
        assert!(err.to_string().contains("not a directory"), "{err}");
    }

    #[test]
    fn a_bad_name_is_refused_before_anything_is_written() {
        let dir = TempDir::new("badname");
        let conn = db();
        assert!(add(&conn, &request(&dir.0, Some("not/a/name"))).is_err());
        assert!(list(&conn).unwrap().is_empty());
    }

    #[test]
    fn reprobing_replaces_the_recorded_capabilities() {
        let dir = TempDir::new("reprobe");
        let conn = db();
        let row = add(&conn, &request(&dir.0, Some("docs"))).unwrap();

        // Corrupt the stored answer, then prove a re-probe fixes it.
        let wrong = nodh_core::LocationCaps {
            fs_type: "stale".to_owned(),
            ..nodh_core::LocationCaps::default()
        };
        locations::update_caps(&conn, row.id, &wrong, "old").unwrap();
        assert_eq!(get(&conn, "docs").unwrap().location.caps.fs_type, "stale");

        let fresh = reprobe(&conn, "docs").unwrap();
        assert_eq!(fresh.location.caps.fs_type, fs_type(&dir.0));
        assert_eq!(
            get(&conn, "docs").unwrap().location.caps.fs_type,
            fs_type(&dir.0)
        );
    }

    #[test]
    fn removing_an_unused_location_succeeds() {
        let dir = TempDir::new("rm");
        let conn = db();
        add(&conn, &request(&dir.0, Some("docs"))).unwrap();
        remove(&conn, "docs").unwrap();
        assert!(list(&conn).unwrap().is_empty());
    }

    #[test]
    fn removing_an_unknown_location_is_not_found() {
        assert_eq!(remove(&db(), "nope").unwrap_err().exit_code(), 5);
    }

    #[test]
    fn preview_probes_but_registers_nothing() {
        // `--dry-run` still has to answer "what can this drive store?", which is the
        // question `nodh location add` exists to answer.
        let dir = TempDir::new("preview");
        let conn = db();
        let row = preview(&request(&dir.0, Some("docs"))).unwrap();

        assert_eq!(row.location.caps.fs_type, fs_type(&dir.0));
        assert!(
            list(&conn).unwrap().is_empty(),
            "preview wrote to the catalog"
        );
        assert!(
            !dir.0.join(".nodh").exists(),
            "preview left probe debris behind"
        );
    }

    #[test]
    fn preview_rejects_the_same_input_add_would() {
        let dir = TempDir::new("previewbad");
        assert!(preview(&request(&dir.0.join("nope"), Some("x"))).is_err());
        assert!(preview(&request(&dir.0, Some("not/a/name"))).is_err());
    }

    #[test]
    fn s3_kind_without_config_is_a_validation_error() {
        let err = validate_kind_config(LocationKind::S3, None).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn local_kind_with_config_is_a_validation_error() {
        let config = nodh_core::S3Config {
            bucket: "b".to_owned(),
            endpoint: None,
            region: None,
            path_style: false,
            credential_env: "NODH_S3_X".to_owned(),
        };
        let err = validate_kind_config(LocationKind::Local, Some(&config)).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn s3_kind_delegates_to_the_configs_own_validation() {
        let config = nodh_core::S3Config {
            bucket: String::new(),
            endpoint: None,
            region: None,
            path_style: false,
            credential_env: "NODH_S3_X".to_owned(),
        };
        let err = validate_kind_config(LocationKind::S3, Some(&config)).unwrap_err();
        assert!(err.to_string().contains("--bucket"), "{err}");
    }
}
