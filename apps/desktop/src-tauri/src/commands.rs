use crate::errors::desktop_message;
use crate::{
    catalog,
    dto::{
        AdvancedBackupOverrides, AdvancedBackupSettings, AdvancedSettingValue, AppBootstrap,
        AutoBackupFlowResult, AutoBackupPreview, AutoBackupResult, AutoBackupSkip,
        AutoBackupTarget, BackupRunResult, BackupScheduleSettings, BrowseFileEntry,
        BrowseFilesRequest, BrowseFilesResult, CatalogStatsSummary, CheckChangesEntry,
        CheckChangesGroup, CheckChangesPreview, CheckChangesRequest, CheckNameRequest,
        DeleteSourceCandidate, DeleteSourceDaysSettings, DeleteSourcePreview,
        DeleteSourceRunResult, DriveFlowUsage, DriveSpaceSummary, FileNoteRequest, FileTagRequest,
        FlowRunSummary, FlowSummary, ForgetFlowRequest, GetAdvancedBackupSettingsRequest,
        GetDeleteSourceDaysSettingsRequest, GetLocationAdvancedBackupOverridesRequest,
        GetLocationDeleteSourceDaysRequest, GetLocationPruneDaysRequest,
        GetLocationStopBehaviorRequest, GetPruneDaysSettingsRequest,
        GetSkippedGlobalExcludesRequest, GetStopBehaviorSettingsRequest, GlobalBackupSchedule,
        KeptFile, LifecycleState, ListFlowRunsRequest, ListRecentRunsRequest, LocationIdRequest,
        LocationSummary, OpenFileOutcome, OperationOutcome, PreviewDeleteSourceRequest,
        PreviewPruneRequest, PreviewReindexRequest, PruneCandidate, PruneDaysSettings,
        PrunePreview, PruneRunResult, ReindexPreview, ReindexRunResult, ReplaceS3KeysRequest,
        ReplaceS3KeysResult, RestoreRunResult, RevealFileRequest, RunBackupRequest,
        RunDeleteSourceRequest, RunPruneRequest, RunReindexRequest, RunRestoreRequest,
        RunVerifyRequest, S3KeySetSummary, S3KeysInput, S3LocationRequest, ScheduleConditions,
        SetAdvancedBackupSettingRequest, SetBackupScheduleRequest, SetDeleteSourceDaysRequest,
        SetGlobalExcludesRequest, SetPruneDaysRequest, SetSkippedGlobalExcludesRequest,
        SetStopBehaviorRequest, SetVerifyAllDaysRequest, StopBehaviorSettings,
        StopOperationRequest, UnsetAdvancedBackupSettingRequest, UnsetDeleteSourceDaysRequest,
        UnsetPruneDaysRequest, UnsetStopBehaviorRequest, UpdateFlowRequest, UpdateLocationRequest,
        VerifyAllSettings, VerifyIssue, VerifyRunResult,
    },
    errors::AppError,
    events, lifecycle,
    state::AppState,
};
use nodh_core::NodhError;
// Relative paths go to the UI with `/` on every OS: the UI splits on it to build
// folders and breadcrumbs, and a path it sends back parses the same on Windows.
use nodh_core::meta::{EntryKind, FileState};
use nodh_core::slash_path::to_slash_lossy;
use nodh_engine::backup::{Action, Event, Observer, Progress, Summary};
use nodh_engine::delete_source as delete_source_engine;
use nodh_engine::devices::Marker;
use nodh_engine::prune as prune_engine;
use nodh_engine::reindex as reindex_engine;
use nodh_engine::restore as restore_engine;
use nodh_engine::s3_keys;
use nodh_engine::verify as verify_engine;
use nodh_fs_s3::Keys;
use nodh_fs_s3::credentials::{self, KeySource};
use nodh_os::{Current, Platform as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::Emitter;

const AUTO_BACKUP_OPERATION_ID: &str = "auto-backup";
const FLOW_RUN_HISTORY_LIMIT: i64 = 50;
/// The most operations the Dashboard activity reads: hourly backups of 3 Flows for a month.
const RECENT_RUNS_MAX: i64 = 3_000;
const RECENT_RUNS_MAX_DAYS: u32 = 366;
const BROWSE_FILES_DEFAULT_LIMIT: i64 = 500;
const BROWSE_FILES_MAX_LIMIT: i64 = 2_000;
const PRUNE_PREVIEW_LIMIT: usize = 120;
const DELETE_SOURCE_PREVIEW_LIMIT: usize = 120;

fn catalog_connection() -> Result<nodh_index::Connection, AppError> {
    nodh_index::open(&catalog::catalog_path())
        .map_err(|error| AppError::failed("nodh could not open the backup catalog.", &error))
}

/// `NODH_VOLUMES_DIR`: a folder to scan for volumes instead of asking the OS. Unset in
/// production.
fn volumes_dir_override() -> Option<PathBuf> {
    std::env::var_os("NODH_VOLUMES_DIR").map(PathBuf::from)
}

#[allow(clippy::needless_pass_by_value)]
fn map_location_error(error: nodh_core::NodhError) -> AppError {
    AppError::Catalog {
        message: desktop_message(&error),
        details: Some(error.to_string()),
    }
}

fn capability_summary(caps: &nodh_core::LocationCaps) -> String {
    if caps.is_lossless() {
        "Full metadata fidelity".to_owned()
    } else {
        "Metadata stored in index".to_owned()
    }
}

/// Reachability of a local Location, read by listing the folder.
///
/// A plain `exists()` check reports a folder that macOS privacy controls
/// (Desktop, Documents, Downloads, removable volumes) block as "missing".
/// Listing the folder tells the two apart, so the user is told to grant
/// access again instead of to look for a folder that is still there.
fn local_reachability(path: &std::path::Path, location_type: &str) -> &'static str {
    match std::fs::read_dir(path) {
        Ok(_) => "reachable",
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => "needs_access",
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if location_type == "external_drive" {
                "missing_drive"
            } else {
                "missing_folder"
            }
        }
        Err(_) => "not_reachable",
    }
}

/// Whether nodh can try to use a bucket: its keys are found. It does not ask the provider,
/// because a screen with many Flows would then wait for the network on every refresh; a
/// backup checks the bucket itself and reports what the provider answers.
fn s3_reachability(config: Option<&nodh_core::S3Config>) -> &'static str {
    let keys = config.map(|s3| nodh_fs_s3::credentials::resolve_from_env(&s3.credential_env));
    if matches!(keys, Some(Ok(_))) {
        "reachable"
    } else {
        "needs_access"
    }
}

fn location_reachability(location: &nodh_core::Location) -> &'static str {
    match location.kind {
        nodh_core::LocationKind::S3 => s3_reachability(location.s3.as_ref()),
        nodh_core::LocationKind::Local => {
            local_reachability(&location.path, location_type(location))
        }
    }
}

fn location_type(location: &nodh_core::Location) -> &'static str {
    match location.kind {
        nodh_core::LocationKind::S3 => "s3",
        nodh_core::LocationKind::Local if Current::is_volume_path(&location.path) => {
            "external_drive"
        }
        nodh_core::LocationKind::Local => "folder",
    }
}

fn summarize_location(
    connection: &nodh_index::Connection,
    row: nodh_index::LocationRow,
) -> Result<LocationSummary, AppError> {
    let location = row.location;
    let in_use = nodh_index::store::flows::first_using(connection, row.id)
        .map_err(|error| AppError::failed("nodh could not read Location usage.", &error))?
        .is_some();
    let location_type = location_type(&location);
    let reachability = location_reachability(&location);
    let capability_report = location.caps.report(Current::NATIVE_FS);
    let target = location.s3.as_ref().map_or_else(
        || location.path.display().to_string(),
        |config| format!("s3://{}", config.bucket),
    );

    Ok(LocationSummary {
        id: row.id,
        name: location.name,
        kind: match location.kind {
            nodh_core::LocationKind::Local => "local".to_owned(),
            nodh_core::LocationKind::S3 => "s3".to_owned(),
        },
        location_type: location_type.to_owned(),
        target,
        reachability: reachability.to_owned(),
        in_use,
        capability_summary: capability_summary(&location.caps),
        capability_report,
        probed_at: location.probed_at,
        credential_env: location
            .s3
            .as_ref()
            .map(|config| config.credential_env.clone()),
    })
}

fn summarize_flow(
    connection: &nodh_index::Connection,
    detail: nodh_engine::flows::FlowDetail,
) -> Result<FlowSummary, AppError> {
    let source_row = nodh_index::store::locations::require_by_id(connection, detail.flow.src_id)
        .map_err(map_location_error)?;
    let destination_row =
        nodh_index::store::locations::require_by_id(connection, detail.flow.dst_id)
            .map_err(map_location_error)?;
    let source = summarize_location(connection, source_row)?;
    let destination = summarize_location(connection, destination_row)?;
    let latest = nodh_index::store::runs::latest(connection, detail.id)
        .map_err(|error| AppError::failed("nodh could not read Flow history.", &error))?;

    Ok(FlowSummary {
        id: detail.id,
        name: detail.flow.name,
        source,
        destination,
        destination_prefix: detail.flow.dest_prefix.display().to_string(),
        excludes: detail.flow.excludes,
        last_run_status: latest.as_ref().map(|run| run.status.clone()),
        last_run_at: latest.and_then(|run| run.finished_at.or(Some(run.started_at))),
    })
}

fn flow_by_id(
    connection: &nodh_index::Connection,
    flow_id: i64,
) -> Result<nodh_index::FlowRow, AppError> {
    nodh_index::store::flows::list(connection)
        .map_err(map_location_error)?
        .into_iter()
        .find(|row| row.id == flow_id)
        .ok_or_else(|| AppError::Catalog {
            message: format!("No Flow with id {flow_id} is recorded in this backup."),
            details: None,
        })
}

fn flow_detail_by_id(
    connection: &nodh_index::Connection,
    flow_id: i64,
) -> Result<nodh_engine::flows::FlowDetail, AppError> {
    nodh_engine::flows::list(connection)
        .map_err(map_location_error)?
        .into_iter()
        .find(|detail| detail.id == flow_id)
        .ok_or_else(|| AppError::Catalog {
            message: format!("No Flow with id {flow_id} is recorded in this backup."),
            details: None,
        })
}

/// Resolves a run's options from the settings store, through the engine resolver the
/// CLI and the MCP server also use. The desktop has no per-run flags, so every run
/// defers to whatever the Settings, Flow or Location screens set.
fn resolve_advanced_backup_options(
    connection: &nodh_index::Connection,
    flow_id: i64,
    dst_id: i64,
    dry_run: bool,
) -> Result<nodh_engine::backup::Options, AppError> {
    let overrides = nodh_engine::backup::Overrides {
        dry_run,
        ..Default::default()
    };
    nodh_engine::backup::resolve_options(connection, flow_id, dst_id, &overrides)
        .map_err(map_setting_error)
}

/// Resolves `ignore_inode` for a delete-source plan or run against the flow's source
/// location, since delete-source compares source-side metadata.
fn resolve_delete_source_ignore_inode(
    connection: &nodh_index::Connection,
    flow_id: i64,
    src_id: i64,
) -> Result<bool, AppError> {
    nodh_engine::backup::resolve_ignore_inode(connection, flow_id, src_id, false)
        .map_err(map_setting_error)
}

/// Maps a settings failure: a stored value that no longer parses is shown as its own
/// validation message, and anything else as a failed read.
fn map_setting_error(error: NodhError) -> AppError {
    match error {
        NodhError::Validation { .. } => AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        },
        other => AppError::failed("nodh could not read an advanced backup setting.", &other),
    }
}

fn auto_skip(
    label: impl Into<String>,
    reason: impl Into<String>,
    target: Option<String>,
) -> AutoBackupSkip {
    AutoBackupSkip {
        label: label.into(),
        reason: reason.into(),
        target,
    }
}

fn auto_flow_result(result: BackupRunResult) -> AutoBackupFlowResult {
    AutoBackupFlowResult {
        flow_id: result.flow_id,
        flow_name: result.flow_name,
        status: result.status,
        message: result.message,
        files_copied: result.files_copied,
        bytes_copied: result.bytes_copied,
        files_seen: result.files_seen,
        files_failed: result.files_failed,
        warnings: result.warnings,
    }
}

fn auto_error_result(
    flow_id: i64,
    flow_name: String,
    status: &str,
    message: String,
    warnings: Vec<String>,
) -> AutoBackupFlowResult {
    AutoBackupFlowResult {
        flow_id,
        flow_name,
        status: status.to_owned(),
        message,
        files_copied: 0,
        bytes_copied: 0,
        files_seen: 0,
        files_failed: 0,
        warnings,
    }
}

fn backup_status(summary: &Summary) -> (&'static str, String) {
    if let Some(error) = summary.interruption() {
        return ("stopped", desktop_message(&error));
    }

    if let Some(error) = summary.partial_failure() {
        return ("partial_failure", desktop_message(&error));
    }

    if summary.files_copied == 0
        && summary.dirs == 0
        && summary.symlinks == 0
        && summary.hardlinks == 0
        && summary.meta_only == 0
    {
        return (
            "no_changes",
            format!("{} was already up to date.", summary.flow),
        );
    }

    (
        "complete",
        format!(
            "{} completed. {} file(s) copied.",
            summary.flow, summary.files_copied
        ),
    )
}

fn backup_failure_result(
    operation_id: String,
    flow_id: i64,
    flow_name: String,
    error: &nodh_core::NodhError,
    summary: Option<Summary>,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> BackupRunResult {
    let message = desktop_message(error);
    let Some(summary) = summary else {
        let status = if matches!(error, NodhError::IndexDiverged { .. }) {
            "diverged"
        } else {
            "failed"
        };
        return BackupRunResult {
            operation_id,
            flow_id,
            flow_name,
            status: status.to_owned(),
            message,
            files_copied: 0,
            bytes_copied: 0,
            files_seen: 0,
            files_failed: 0,
            failed_paths,
            warnings,
        };
    };

    BackupRunResult {
        operation_id,
        flow_id,
        flow_name,
        status: "failed".to_owned(),
        message,
        files_copied: summary.files_copied,
        bytes_copied: summary.bytes_copied,
        files_seen: summary.considered(),
        files_failed: summary.failed,
        failed_paths,
        warnings,
    }
}

fn backup_success_result(
    operation_id: String,
    flow_id: i64,
    summary: &Summary,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> BackupRunResult {
    let (status, message) = backup_status(summary);
    BackupRunResult {
        operation_id,
        flow_id,
        flow_name: summary.flow.clone(),
        status: status.to_owned(),
        message,
        files_copied: summary.files_copied,
        bytes_copied: summary.bytes_copied,
        files_seen: summary.considered(),
        files_failed: summary.failed,
        failed_paths,
        warnings,
    }
}

fn entry_kind_label(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Dir => "folder",
        EntryKind::Symlink => "symlink",
        EntryKind::Fifo => "fifo",
        EntryKind::Socket => "socket",
        EntryKind::Device => "device",
    }
}

fn file_state_label(state: FileState) -> &'static str {
    match state {
        FileState::Pending => "pending",
        FileState::Copying => "copying",
        FileState::Copied => "copied",
        FileState::Verified => "verified",
        FileState::Failed => "failed",
        FileState::DeletedFromSource => "deleted_from_source",
    }
}

fn parse_entry_kind(value: &str) -> Result<EntryKind, AppError> {
    match value {
        "file" => Ok(EntryKind::File),
        "folder" => Ok(EntryKind::Dir),
        "symlink" => Ok(EntryKind::Symlink),
        "fifo" => Ok(EntryKind::Fifo),
        "socket" => Ok(EntryKind::Socket),
        "device" => Ok(EntryKind::Device),
        _ => Err(AppError::Catalog {
            message: format!("Unsupported file type filter: {value}."),
            details: None,
        }),
    }
}

fn parse_file_state(value: &str) -> Result<FileState, AppError> {
    match value {
        "pending" => Ok(FileState::Pending),
        "copying" => Ok(FileState::Copying),
        "copied" => Ok(FileState::Copied),
        "verified" => Ok(FileState::Verified),
        "failed" => Ok(FileState::Failed),
        "deleted_from_source" => Ok(FileState::DeletedFromSource),
        _ => Err(AppError::Catalog {
            message: format!("Unsupported file state filter: {value}."),
            details: None,
        }),
    }
}

fn parse_file_sort(value: Option<&str>) -> Result<nodh_index::store::files::SortField, AppError> {
    match value.unwrap_or("name") {
        "name" | "path" => Ok(nodh_index::store::files::SortField::Name),
        "size" => Ok(nodh_index::store::files::SortField::Size),
        "modified" => Ok(nodh_index::store::files::SortField::Mtime),
        "kind" => Ok(nodh_index::store::files::SortField::Kind),
        "state" => Ok(nodh_index::store::files::SortField::State),
        value => Err(AppError::Catalog {
            message: format!("Unsupported file sort: {value}."),
            details: None,
        }),
    }
}

fn ns_to_ms(value: i128) -> i64 {
    let value = value / 1_000_000;
    match i64::try_from(value) {
        Ok(value) => value,
        Err(_) if value.is_negative() => i64::MIN,
        Err(_) => i64::MAX,
    }
}

fn bounded_browse_limit(limit: Option<i64>) -> i64 {
    limit
        .filter(|value| *value > 0)
        .unwrap_or(BROWSE_FILES_DEFAULT_LIMIT)
        .min(BROWSE_FILES_MAX_LIMIT)
}

fn normalize_optional_text(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn normalize_file_tag(tag: &str) -> Result<String, AppError> {
    let normalized = tag.trim().to_owned();
    if normalized.is_empty() {
        return Err(AppError::Catalog {
            message: "Tags cannot be empty.".to_owned(),
            details: None,
        });
    }
    if normalized.len() > 48 {
        return Err(AppError::Catalog {
            message: "Tags must be 48 characters or shorter.".to_owned(),
            details: None,
        });
    }
    if normalized.contains(',') {
        return Err(AppError::Catalog {
            message: "Use separate tags instead of commas inside one tag.".to_owned(),
            details: None,
        });
    }
    Ok(normalized)
}

fn require_file_row(
    connection: &nodh_index::Connection,
    file_id: i64,
) -> Result<nodh_index::FileRow, AppError> {
    nodh_index::store::files::get_by_id(connection, file_id)
        .map_err(|error| AppError::failed("nodh could not read that file entry.", &error))?
        .ok_or_else(|| AppError::Catalog {
            message: format!("No file with id {file_id} is recorded in this backup."),
            details: None,
        })
}

fn reveal_path(path: &Path) -> Result<(), AppError> {
    Current::reveal_in_file_manager(path).map_err(|error| {
        AppError::failed(
            &format!("The file browser did not open {}.", path.display()),
            &error,
        )
    })
}

fn path_contains_query(path: &Path, normalized_query: &str) -> bool {
    path.display()
        .to_string()
        .to_lowercase()
        .contains(normalized_query)
}

fn folder_total_sizes(
    connection: &nodh_index::Connection,
    rows: &[nodh_index::FileRow],
) -> Result<HashMap<(i64, String), u64>, AppError> {
    let mut sizes = HashMap::new();

    for folder in rows.iter().filter(|row| row.kind == EntryKind::Dir) {
        let folder_path = to_slash_lossy(&folder.rel_path).into_owned();
        let descendants = nodh_index::store::files::list(
            connection,
            folder.flow_id,
            Some(&folder.rel_path),
            None,
        )
        .map_err(|error| AppError::failed("nodh could not calculate folder sizes.", &error))?;
        let total_size = descendants
            .iter()
            .filter(|row| row.kind == EntryKind::File)
            .map(|row| row.meta.size)
            .sum();
        sizes.insert((folder.flow_id, folder_path), total_size);
    }

    Ok(sizes)
}

fn browse_file_entry(
    flow_names: &HashMap<i64, String>,
    flow_destinations: &HashMap<i64, &nodh_engine::flows::FlowDetail>,
    folder_sizes: &HashMap<(i64, String), u64>,
    tags_by_file: &HashMap<i64, Vec<String>>,
    notes_by_file: &HashMap<i64, String>,
    row: nodh_index::FileRow,
) -> BrowseFileEntry {
    let path = to_slash_lossy(&row.rel_path).into_owned();
    let name = row
        .rel_path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(path.as_str())
        .to_owned();
    let parent = row
        .rel_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| to_slash_lossy(parent).into_owned())
        .unwrap_or_default();
    let flow_name = flow_names
        .get(&row.flow_id)
        .cloned()
        .unwrap_or_else(|| format!("Flow {}", row.flow_id));
    let size = folder_sizes
        .get(&(row.flow_id, path.clone()))
        .copied()
        .unwrap_or(row.meta.size);
    let destination = flow_destinations.get(&row.flow_id);
    let destination_name = destination.map_or_else(
        || format!("Destination of {flow_name}"),
        |detail| detail.dst.name.clone(),
    );
    let destination_path = destination.map(|detail| detail.dest_path_label(&row.rel_path));
    // A bucket has no path on this computer to look at or to show.
    let destination_reachable = destination.is_some_and(|detail| {
        detail.dst.kind == nodh_core::LocationKind::Local
            && detail.dest_path(&row.rel_path).exists()
    });

    BrowseFileEntry {
        id: row.id,
        flow_id: row.flow_id,
        flow_name,
        destination_name,
        path,
        name,
        parent,
        kind: entry_kind_label(row.kind).to_owned(),
        state: file_state_label(row.state).to_owned(),
        size,
        modified_ms: ns_to_ms(row.meta.mtime_ns),
        meta_offloaded: row.meta_offloaded,
        error: row.error,
        state_changed_at: row.state_changed_at,
        destination_path,
        destination_reachable,
        tags: tags_by_file.get(&row.id).cloned().unwrap_or_default(),
        note: notes_by_file.get(&row.id).cloned(),
    }
}

#[derive(Debug, Default)]
struct PreviewBucket {
    count: u64,
    entries: Vec<CheckChangesEntry>,
}

impl PreviewBucket {
    fn push(&mut self, entry: CheckChangesEntry) {
        self.count += 1;
        self.entries.push(entry);
    }
}

#[derive(Debug, Default)]
struct PreviewObserver {
    new: PreviewBucket,
    changed: PreviewBucket,
    replace: PreviewBucket,
    metadata_only: PreviewBucket,
    retry: PreviewBucket,
    gone_from_source: PreviewBucket,
    unchanged: PreviewBucket,
    warnings: Vec<String>,
    failed: u64,
}

impl PreviewObserver {
    fn group(action: &str, label: &str, bucket: &PreviewBucket) -> CheckChangesGroup {
        CheckChangesGroup {
            action: action.to_owned(),
            label: label.to_owned(),
            count: bucket.count,
            entries: bucket.entries.clone(),
        }
    }

    fn into_groups(self) -> (Vec<CheckChangesGroup>, Vec<String>, u64) {
        let groups = vec![
            Self::group("new", "New", &self.new),
            Self::group("changed", "Changed", &self.changed),
            Self::group("replace", "Replace", &self.replace),
            Self::group("metadata_only", "Metadata only", &self.metadata_only),
            Self::group("retry", "Retry", &self.retry),
            Self::group(
                "gone_from_source",
                "Gone from source",
                &self.gone_from_source,
            ),
            Self::group("unchanged", "Unchanged", &self.unchanged),
        ];
        (groups, self.warnings, self.failed)
    }
}

impl Observer for PreviewObserver {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Entry { action, entry } => {
                let preview = CheckChangesEntry {
                    path: to_slash_lossy(&entry.rel_path).into_owned(),
                    kind: Some(entry_kind_label(entry.kind).to_owned()),
                    bytes: (entry.kind == EntryKind::File).then_some(entry.meta.size),
                };
                match action {
                    Action::Skip => self.unchanged.push(preview),
                    Action::New => self.new.push(preview),
                    Action::Changed => self.changed.push(preview),
                    Action::Replace => self.replace.push(preview),
                    Action::MetaOnly => self.metadata_only.push(preview),
                    Action::Retry => self.retry.push(preview),
                }
            }
            Event::Deleted { rel_path } => {
                self.gone_from_source.push(CheckChangesEntry {
                    path: to_slash_lossy(rel_path).into_owned(),
                    kind: None,
                    bytes: None,
                });
            }
            Event::Failed { rel_path, error } => {
                self.failed += 1;
                let path = to_slash_lossy(rel_path).into_owned();
                if path.is_empty() {
                    self.warnings.push(desktop_message(error));
                } else {
                    self.warnings
                        .push(format!("{path}: {}", desktop_message(error)));
                }
            }
            Event::Warn(message) => self.warnings.push((*message).to_owned()),
            _ => {}
        }
    }
}

struct BackupObserver {
    app: tauri::AppHandle,
    operation_id: String,
    flow_id: i64,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
    last_summary: Option<Summary>,
    last_emit: Option<Instant>,
    current_path: Option<String>,
}

impl BackupObserver {
    fn new(app: tauri::AppHandle, operation_id: String, flow_id: i64) -> Self {
        Self {
            app,
            operation_id,
            flow_id,
            failed_paths: Vec::new(),
            warnings: Vec::new(),
            last_summary: None,
            last_emit: None,
            current_path: None,
        }
    }

    fn emit_phase(&mut self, phase: &str, progress: Progress, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last_emit
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(140))
        {
            return;
        }

        self.last_emit = Some(now);
        let percent = if progress.total_known {
            Some(percent_of(progress.bytes_done, progress.bytes_known))
        } else {
            None
        };

        let _ = self.app.emit(
            events::names::OPERATION_PROGRESS,
            events::OperationProgress {
                operation_id: self.operation_id.clone(),
                flow_id: self.flow_id,
                phase: phase.to_owned(),
                files_done: progress.files_done,
                files_known: progress.files_known,
                bytes_done: progress.bytes_done,
                bytes_known: progress.bytes_known,
                total_known: progress.total_known,
                percent,
                current_path: self.current_path.clone(),
            },
        );
    }

    fn into_parts(self) -> (Option<Summary>, Vec<String>, Vec<String>) {
        (self.last_summary, self.failed_paths, self.warnings)
    }
}

impl Observer for BackupObserver {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::RunStart { .. } => {
                self.emit_phase("Preparing", Progress::default(), true);
            }
            Event::Entry { entry, .. } => {
                self.current_path = Some(to_slash_lossy(&entry.rel_path).into_owned());
            }
            Event::Progress(progress) => {
                let phase = if progress.total_known {
                    "Updating index"
                } else if progress.bytes_done > 0 {
                    "Copying"
                } else {
                    "Scanning"
                };
                self.emit_phase(phase, **progress, false);
            }
            Event::Checkpoint {
                rel_path,
                bytes_done: _,
            } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
            }
            Event::Failed { rel_path, error } => {
                let path = to_slash_lossy(rel_path).into_owned();
                if !path.is_empty() {
                    self.failed_paths.push(path);
                }
                self.warnings.push(desktop_message(error));
            }
            Event::Stopping => {
                self.emit_phase("Stopping", Progress::default(), true);
            }
            Event::Warn(message) => {
                self.warnings.push((*message).to_owned());
            }
            Event::RunEnd { summary } => {
                self.last_summary = Some((*summary).clone());
                self.emit_phase(
                    "Complete",
                    Progress {
                        files_done: summary.considered(),
                        files_known: summary.considered(),
                        bytes_done: summary.bytes_copied,
                        bytes_known: summary.bytes_copied,
                        total_known: true,
                    },
                    true,
                );
            }
            _ => {}
        }
    }
}

struct VerifyObserver {
    app: tauri::AppHandle,
    operation_id: String,
    flow_id: i64,
    issues: Vec<VerifyIssue>,
    warnings: Vec<String>,
    last_summary: Option<verify_engine::Summary>,
    last_emit: Option<Instant>,
    current_path: Option<String>,
}

impl VerifyObserver {
    fn new(app: tauri::AppHandle, operation_id: String, flow_id: i64) -> Self {
        Self {
            app,
            operation_id,
            flow_id,
            issues: Vec::new(),
            warnings: Vec::new(),
            last_summary: None,
            last_emit: None,
            current_path: None,
        }
    }

    fn emit_progress(
        &mut self,
        phase: &str,
        files_done: u64,
        files_known: u64,
        bytes_done: u64,
        bytes_known: u64,
        force: bool,
    ) {
        let now = Instant::now();
        if !force
            && self
                .last_emit
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(140))
        {
            return;
        }

        self.last_emit = Some(now);
        let percent = Some(percent_of(bytes_done, bytes_known));

        let _ = self.app.emit(
            events::names::OPERATION_PROGRESS,
            events::OperationProgress {
                operation_id: self.operation_id.clone(),
                flow_id: self.flow_id,
                phase: phase.to_owned(),
                files_done,
                files_known,
                bytes_done,
                bytes_known,
                total_known: true,
                percent,
                current_path: self.current_path.clone(),
            },
        );
    }

    fn into_parts(
        self,
    ) -> (
        Option<verify_engine::Summary>,
        Vec<VerifyIssue>,
        Vec<String>,
    ) {
        (self.last_summary, self.issues, self.warnings)
    }
}

impl verify_engine::Observer for VerifyObserver {
    fn on(&mut self, event: &verify_engine::Event<'_>) {
        match event {
            verify_engine::Event::Started { .. } => {
                self.emit_progress("Preparing", 0, 0, 0, 0, true);
            }
            verify_engine::Event::Verified { rel_path } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
            }
            verify_engine::Event::Mismatched { rel_path } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                self.issues.push(VerifyIssue {
                    path,
                    kind: "mismatched".to_owned(),
                    reason: "Destination bytes do not match the recorded hash.".to_owned(),
                });
            }
            verify_engine::Event::Missing { rel_path } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                self.issues.push(VerifyIssue {
                    path,
                    kind: "missing".to_owned(),
                    reason: "The file is missing at the destination.".to_owned(),
                });
            }
            verify_engine::Event::Progress {
                files_done,
                files_known,
                bytes_done,
                bytes_known,
            } => {
                self.emit_progress(
                    "Verifying",
                    *files_done,
                    *files_known,
                    *bytes_done,
                    *bytes_known,
                    false,
                );
            }
            verify_engine::Event::Warn(message) => self.warnings.push((*message).to_owned()),
            verify_engine::Event::Ended { summary } => {
                self.last_summary = Some((*summary).clone());
                self.emit_progress(
                    "Complete",
                    summary.files_verified + summary.mismatched + summary.missing,
                    summary.files_verified + summary.mismatched + summary.missing,
                    summary.bytes_hashed,
                    summary.bytes_hashed,
                    true,
                );
            }
        }
    }
}

struct RestoreObserver {
    app: tauri::AppHandle,
    operation_id: String,
    flow_id: i64,
    candidates: u64,
    restored: u64,
    bytes_restored: u64,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
    last_summary: Option<restore_engine::Summary>,
    last_emit: Option<Instant>,
    current_path: Option<String>,
}

struct PruneObserver {
    app: tauri::AppHandle,
    operation_id: String,
    flow_id: i64,
    candidates: u64,
    pruned: u64,
    bytes_freed: u64,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
    last_summary: Option<prune_engine::Summary>,
    last_emit: Option<Instant>,
    current_path: Option<String>,
}

impl PruneObserver {
    fn new(app: tauri::AppHandle, operation_id: String, flow_id: i64) -> Self {
        Self {
            app,
            operation_id,
            flow_id,
            candidates: 0,
            pruned: 0,
            bytes_freed: 0,
            failed_paths: Vec::new(),
            warnings: Vec::new(),
            last_summary: None,
            last_emit: None,
            current_path: None,
        }
    }

    fn emit_progress(&mut self, phase: &str, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last_emit
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(140))
        {
            return;
        }

        self.last_emit = Some(now);
        let percent = Some(percent_of(self.pruned, self.candidates));

        let _ = self.app.emit(
            events::names::OPERATION_PROGRESS,
            events::OperationProgress {
                operation_id: self.operation_id.clone(),
                flow_id: self.flow_id,
                phase: phase.to_owned(),
                files_done: self.pruned,
                files_known: self.candidates,
                bytes_done: self.bytes_freed,
                bytes_known: self.bytes_freed,
                total_known: true,
                percent,
                current_path: self.current_path.clone(),
            },
        );
    }

    fn into_parts(self) -> (Option<prune_engine::Summary>, Vec<String>, Vec<String>) {
        (self.last_summary, self.failed_paths, self.warnings)
    }
}

impl prune_engine::Observer for PruneObserver {
    fn on(&mut self, event: &prune_engine::Event<'_>) {
        match event {
            prune_engine::Event::Started { candidates, .. } => {
                self.candidates = (*candidates).try_into().unwrap_or(u64::MAX);
                self.emit_progress("Preparing cleanup", true);
            }
            prune_engine::Event::Pruned { rel_path, bytes } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.pruned += 1;
                self.bytes_freed = self.bytes_freed.saturating_add(*bytes);
                self.emit_progress("Removing destination copies", false);
            }
            prune_engine::Event::SkippedStale { rel_path } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.warnings.push(format!(
                    "{} was skipped because it is no longer eligible.",
                    rel_path.display()
                ));
            }
            prune_engine::Event::Failed { rel_path, reason } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                if !path.is_empty() {
                    self.failed_paths.push(path);
                }
                self.warnings.push((*reason).to_owned());
            }
            prune_engine::Event::Warn(message) => self.warnings.push((*message).to_owned()),
            prune_engine::Event::Ended { summary } => {
                self.last_summary = Some((*summary).clone());
                self.pruned = summary.pruned;
                self.bytes_freed = summary.bytes_freed;
                self.emit_progress("Complete", true);
            }
        }
    }
}

/// Per-file detail a delete-source pass collected, carried into the run result.
#[derive(Default)]
struct DeleteSourceNotes {
    failed_paths: Vec<String>,
    kept: Vec<KeptFile>,
    warnings: Vec<String>,
}

struct DeleteSourceObserver {
    app: tauri::AppHandle,
    operation_id: String,
    flow_id: i64,
    candidates: u64,
    deleted: u64,
    bytes_freed: u64,
    failed_paths: Vec<String>,
    kept: Vec<KeptFile>,
    warnings: Vec<String>,
    last_summary: Option<delete_source_engine::Summary>,
    last_emit: Option<Instant>,
    current_path: Option<String>,
}

impl DeleteSourceObserver {
    fn new(app: tauri::AppHandle, operation_id: String, flow_id: i64) -> Self {
        Self {
            app,
            operation_id,
            flow_id,
            candidates: 0,
            deleted: 0,
            bytes_freed: 0,
            failed_paths: Vec::new(),
            kept: Vec::new(),
            warnings: Vec::new(),
            last_summary: None,
            last_emit: None,
            current_path: None,
        }
    }

    fn emit_progress(&mut self, phase: &str, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last_emit
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(140))
        {
            return;
        }

        self.last_emit = Some(now);
        let percent = Some(percent_of(self.deleted, self.candidates));

        let _ = self.app.emit(
            events::names::OPERATION_PROGRESS,
            events::OperationProgress {
                operation_id: self.operation_id.clone(),
                flow_id: self.flow_id,
                phase: phase.to_owned(),
                files_done: self.deleted,
                files_known: self.candidates,
                bytes_done: self.bytes_freed,
                bytes_known: self.bytes_freed,
                total_known: true,
                percent,
                current_path: self.current_path.clone(),
            },
        );
    }

    fn into_parts(self) -> (Option<delete_source_engine::Summary>, DeleteSourceNotes) {
        (
            self.last_summary,
            DeleteSourceNotes {
                failed_paths: self.failed_paths,
                kept: self.kept,
                warnings: self.warnings,
            },
        )
    }
}

impl delete_source_engine::Observer for DeleteSourceObserver {
    fn on(&mut self, event: &delete_source_engine::Event<'_>) {
        match event {
            delete_source_engine::Event::Started { candidates, .. } => {
                self.candidates = (*candidates).try_into().unwrap_or(u64::MAX);
                self.emit_progress("Preparing source cleanup", true);
            }
            delete_source_engine::Event::Deleted { rel_path, bytes } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.deleted += 1;
                self.bytes_freed = self.bytes_freed.saturating_add(*bytes);
                self.emit_progress("Removing source files", false);
            }
            delete_source_engine::Event::SkippedStale { rel_path } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                self.kept.push(KeptFile {
                    path,
                    reason: "Changed or no longer verified since the preview".to_owned(),
                });
            }
            delete_source_engine::Event::DestinationNotSafe { rel_path, reason } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                self.kept.push(KeptFile {
                    path,
                    reason: (*reason).to_owned(),
                });
            }
            delete_source_engine::Event::Failed { rel_path, reason } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                if !path.is_empty() {
                    self.failed_paths.push(path);
                }
                self.warnings.push((*reason).to_owned());
            }
            delete_source_engine::Event::Warn(message) => {
                self.warnings.push((*message).to_owned());
            }
            delete_source_engine::Event::Ended { summary } => {
                self.last_summary = Some((*summary).clone());
                self.deleted = summary.deleted;
                self.bytes_freed = summary.bytes_freed;
                self.emit_progress("Complete", true);
            }
        }
    }
}

struct ReindexObserver {
    app: tauri::AppHandle,
    operation_id: String,
    flow_id: i64,
    processed: u64,
    bytes_hashed: u64,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
    last_summary: Option<reindex_engine::Summary>,
    last_emit: Option<Instant>,
    current_path: Option<String>,
}

impl ReindexObserver {
    fn new(app: tauri::AppHandle, operation_id: String, flow_id: i64) -> Self {
        Self {
            app,
            operation_id,
            flow_id,
            processed: 0,
            bytes_hashed: 0,
            failed_paths: Vec::new(),
            warnings: Vec::new(),
            last_summary: None,
            last_emit: None,
            current_path: None,
        }
    }

    fn emit_progress(&mut self, phase: &str, complete: bool) {
        let now = Instant::now();
        if !complete
            && self
                .last_emit
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(140))
        {
            return;
        }

        self.last_emit = Some(now);
        let _ = self.app.emit(
            events::names::OPERATION_PROGRESS,
            events::OperationProgress {
                operation_id: self.operation_id.clone(),
                flow_id: self.flow_id,
                phase: phase.to_owned(),
                files_done: self.processed,
                files_known: self.processed,
                bytes_done: self.bytes_hashed,
                bytes_known: self.bytes_hashed,
                total_known: false,
                percent: if complete { Some(100) } else { None },
                current_path: self.current_path.clone(),
            },
        );
    }

    fn into_parts(self) -> (Option<reindex_engine::Summary>, Vec<String>, Vec<String>) {
        (self.last_summary, self.failed_paths, self.warnings)
    }
}

impl reindex_engine::Observer for ReindexObserver {
    fn on(&mut self, event: &reindex_engine::Event<'_>) {
        match event {
            reindex_engine::Event::Started { .. } => {
                self.emit_progress("Reading the destination", false);
            }
            reindex_engine::Event::SeededFromSnapshot { rel_path } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.processed += 1;
                self.emit_progress("Rebuilding from the drive's snapshot", false);
            }
            reindex_engine::Event::Reconstructed { rel_path, .. } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.processed += 1;
                self.emit_progress("Reconstructing from the destination", false);
            }
            reindex_engine::Event::SkippedForeign { rel_path } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.warnings.push(format!(
                    "{} was skipped: not a file, directory, or symlink.",
                    rel_path.display()
                ));
            }
            reindex_engine::Event::Failed { rel_path, reason } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                if !path.is_empty() {
                    self.failed_paths.push(path);
                }
                self.warnings.push((*reason).to_owned());
            }
            reindex_engine::Event::Warn(message) => self.warnings.push((*message).to_owned()),
            reindex_engine::Event::Ended { summary } => {
                self.last_summary = Some((*summary).clone());
                self.bytes_hashed = summary.bytes_hashed;
                self.emit_progress("Complete", true);
            }
        }
    }
}

impl RestoreObserver {
    fn new(app: tauri::AppHandle, operation_id: String, flow_id: i64) -> Self {
        Self {
            app,
            operation_id,
            flow_id,
            candidates: 0,
            restored: 0,
            bytes_restored: 0,
            failed_paths: Vec::new(),
            warnings: Vec::new(),
            last_summary: None,
            last_emit: None,
            current_path: None,
        }
    }

    fn emit_progress(&mut self, phase: &str, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last_emit
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(140))
        {
            return;
        }

        self.last_emit = Some(now);
        let percent = Some(percent_of(self.restored, self.candidates));

        let _ = self.app.emit(
            events::names::OPERATION_PROGRESS,
            events::OperationProgress {
                operation_id: self.operation_id.clone(),
                flow_id: self.flow_id,
                phase: phase.to_owned(),
                files_done: self.restored,
                files_known: self.candidates,
                bytes_done: self.bytes_restored,
                bytes_known: self.bytes_restored,
                total_known: true,
                percent,
                current_path: self.current_path.clone(),
            },
        );
    }

    fn into_parts(self) -> (Option<restore_engine::Summary>, Vec<String>, Vec<String>) {
        (self.last_summary, self.failed_paths, self.warnings)
    }
}

impl restore_engine::Observer for RestoreObserver {
    fn on(&mut self, event: &restore_engine::Event<'_>) {
        match event {
            restore_engine::Event::Started { candidates, .. } => {
                self.candidates = (*candidates).try_into().unwrap_or(u64::MAX);
                self.emit_progress("Preparing restore", true);
            }
            restore_engine::Event::Restored {
                rel_path, bytes, ..
            } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.restored += 1;
                self.bytes_restored = self.bytes_restored.saturating_add(*bytes);
                self.emit_progress("Restoring", false);
            }
            restore_engine::Event::Skipped { rel_path, reason } => {
                self.current_path = Some(to_slash_lossy(rel_path).into_owned());
                self.warnings
                    .push(format!("{}: {reason}", rel_path.display()));
            }
            restore_engine::Event::Mismatched { rel_path } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                self.failed_paths.push(path);
            }
            restore_engine::Event::Failed { rel_path, reason } => {
                let path = to_slash_lossy(rel_path).into_owned();
                self.current_path = Some(path.clone());
                if !path.is_empty() {
                    self.failed_paths.push(path);
                }
                self.warnings.push((*reason).to_owned());
            }
            restore_engine::Event::Warn(message) => self.warnings.push((*message).to_owned()),
            restore_engine::Event::Ended { summary } => {
                self.last_summary = Some((*summary).clone());
                self.restored = summary.restored;
                self.bytes_restored = summary.bytes_restored;
                self.emit_progress("Complete", true);
            }
        }
    }
}

fn verify_result_from_summary(
    operation_id: String,
    flow_id: i64,
    summary: verify_engine::Summary,
    failed_paths: Vec<VerifyIssue>,
    warnings: Vec<String>,
) -> VerifyRunResult {
    let failed = summary.mismatched + summary.missing;
    let status = if summary.interrupted {
        "stopped"
    } else if failed == 0 {
        "passed"
    } else if summary.files_verified > 0 {
        "partial"
    } else {
        "failed"
    };
    let message = match status {
        "passed" => {
            if summary.files_verified == 0 {
                "No unchecked files needed verification.".to_owned()
            } else {
                format!(
                    "Verified {} file(s). No mismatches found.",
                    summary.files_verified
                )
            }
        }
        "partial" => format!(
            "Verified {} file(s), but {} file(s) need attention.",
            summary.files_verified, failed
        ),
        "stopped" => "Verification stopped before every file was checked.".to_owned(),
        _ => format!("{failed} file(s) failed verification."),
    };

    VerifyRunResult {
        operation_id,
        flow_id,
        flow_name: summary.flow,
        status: status.to_owned(),
        message,
        files_verified: summary.files_verified,
        bytes_hashed: summary.bytes_hashed,
        files_checked: summary.files_verified + failed,
        mismatched: summary.mismatched,
        missing: summary.missing,
        failed_paths,
        warnings,
    }
}

fn restore_result_from_summary(
    operation_id: String,
    flow_id: i64,
    summary: restore_engine::Summary,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> RestoreRunResult {
    let status = if summary.interrupted {
        "stopped"
    } else if summary.mismatched + summary.failed > 0 {
        "partial_failure"
    } else {
        "complete"
    };
    let message = match status {
        "complete" => {
            if summary.skipped > 0 {
                format!(
                    "Restored {} item(s). {} existing target item(s) were skipped.",
                    summary.restored, summary.skipped
                )
            } else {
                format!("Restored {} item(s).", summary.restored)
            }
        }
        "stopped" => "Restore stopped before every selected item was written.".to_owned(),
        _ => format!(
            "Restored {} item(s), but {} item(s) need attention.",
            summary.restored,
            summary.mismatched + summary.failed
        ),
    };

    RestoreRunResult {
        operation_id,
        flow_id,
        flow_name: summary.flow,
        status: status.to_owned(),
        message,
        target_path: summary.into.display().to_string(),
        restored: summary.restored,
        bytes_restored: summary.bytes_restored,
        skipped: summary.skipped,
        mismatched: summary.mismatched,
        failed: summary.failed,
        failed_paths,
        warnings,
    }
}

#[allow(clippy::too_many_arguments)]
fn restore_result_from_error(
    operation_id: String,
    flow_id: i64,
    flow_name: String,
    target_path: &Path,
    error: &NodhError,
    summary: Option<restore_engine::Summary>,
    mut failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> RestoreRunResult {
    if failed_paths.is_empty() {
        failed_paths.push(target_path.display().to_string());
    }

    if let Some(mut summary) = summary {
        summary.interrupted = matches!(error, NodhError::Interrupted { .. });
        return restore_result_from_summary(operation_id, flow_id, summary, failed_paths, warnings);
    }

    RestoreRunResult {
        operation_id,
        flow_id,
        flow_name,
        status: if matches!(error, NodhError::Interrupted { .. }) {
            "stopped".to_owned()
        } else {
            "failed".to_owned()
        },
        message: desktop_message(error),
        target_path: target_path.display().to_string(),
        restored: 0,
        bytes_restored: 0,
        skipped: 0,
        mismatched: 0,
        failed: 1,
        failed_paths,
        warnings,
    }
}

fn prune_status(summary: &prune_engine::Summary) -> &'static str {
    if summary.interrupted {
        "stopped"
    } else if summary.failed > 0 {
        "partial_failure"
    } else {
        "complete"
    }
}

fn prune_message(summary: &prune_engine::Summary) -> String {
    match prune_status(summary) {
        "complete" if summary.pruned == 0 => {
            "No old deleted destination files were eligible for cleanup.".to_owned()
        }
        "complete" => format!("Cleaned up {} old destination file(s).", summary.pruned),
        "stopped" => "Cleanup stopped before every candidate was checked.".to_owned(),
        _ => format!(
            "Cleaned up {} file(s), but {} file(s) need attention.",
            summary.pruned, summary.failed
        ),
    }
}

fn prune_summary_json(summary: &prune_engine::Summary, older_than_days: u32) -> String {
    serde_json::json!({
        "older_than_days": older_than_days,
        "pruned": summary.pruned,
        "bytes_freed": summary.bytes_freed,
        "skipped_stale": summary.skipped_stale,
        "failed": summary.failed,
    })
    .to_string()
}

fn record_prune_history(
    connection: &nodh_index::Connection,
    flow_id: i64,
    summary: &prune_engine::Summary,
    older_than_days: u32,
) -> Result<(), AppError> {
    let run_id = nodh_index::store::runs::start_kind(
        connection,
        flow_id,
        nodh_index::store::runs::KIND_PRUNE,
        &nodh_engine::host::name(),
        &nodh_core::time::now_rfc3339(),
    )
    .map_err(|error| AppError::failed("nodh could not record cleanup history.", &error))?;
    let status = match prune_status(summary) {
        "complete" => nodh_index::store::runs::STATUS_COMPLETE,
        "stopped" => nodh_index::store::runs::STATUS_INTERRUPTED,
        _ => nodh_index::store::runs::STATUS_FAILED,
    };
    nodh_index::store::runs::finish_with_summary(
        connection,
        run_id,
        status,
        &nodh_core::time::now_rfc3339(),
        i64::try_from(summary.pruned).unwrap_or(i64::MAX),
        i64::try_from(summary.bytes_freed).unwrap_or(i64::MAX),
        Some(&prune_summary_json(summary, older_than_days)),
    )
    .map_err(|error| AppError::failed("nodh could not record cleanup history.", &error))
}

fn prune_result_from_summary(
    operation_id: String,
    flow_id: i64,
    summary: &prune_engine::Summary,
    older_than_days: u32,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> PruneRunResult {
    PruneRunResult {
        operation_id,
        flow_id,
        flow_name: summary.flow.clone(),
        status: prune_status(summary).to_owned(),
        message: prune_message(summary),
        older_than_days,
        pruned: summary.pruned,
        bytes_freed: summary.bytes_freed,
        skipped_stale: summary.skipped_stale,
        failed: summary.failed,
        failed_paths,
        warnings,
    }
}

#[allow(clippy::too_many_arguments)]
fn prune_result_from_error(
    operation_id: String,
    flow_id: i64,
    flow_name: String,
    older_than_days: u32,
    error: &NodhError,
    summary: Option<prune_engine::Summary>,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> PruneRunResult {
    if let Some(mut summary) = summary {
        summary.interrupted = matches!(error, NodhError::Interrupted { .. });
        return prune_result_from_summary(
            operation_id,
            flow_id,
            &summary,
            older_than_days,
            failed_paths,
            warnings,
        );
    }

    PruneRunResult {
        operation_id,
        flow_id,
        flow_name,
        status: if matches!(error, NodhError::Interrupted { .. }) {
            "stopped".to_owned()
        } else {
            "failed".to_owned()
        },
        message: desktop_message(error),
        older_than_days,
        pruned: 0,
        bytes_freed: 0,
        skipped_stale: 0,
        failed: 1,
        failed_paths,
        warnings,
    }
}

fn verify_result_from_error(
    operation_id: String,
    flow_id: i64,
    flow_name: String,
    error: &NodhError,
    summary: Option<verify_engine::Summary>,
    mut failed_paths: Vec<VerifyIssue>,
    warnings: Vec<String>,
) -> VerifyRunResult {
    if failed_paths.is_empty() {
        failed_paths.push(VerifyIssue {
            path: String::new(),
            kind: "unreadable".to_owned(),
            reason: desktop_message(error),
        });
    }

    if let Some(mut summary) = summary {
        summary.interrupted = matches!(error, NodhError::Interrupted { .. });
        return verify_result_from_summary(operation_id, flow_id, summary, failed_paths, warnings);
    }

    VerifyRunResult {
        operation_id,
        flow_id,
        flow_name,
        status: if matches!(error, NodhError::Interrupted { .. }) {
            "stopped".to_owned()
        } else {
            "failed".to_owned()
        },
        message: desktop_message(error),
        files_verified: 0,
        bytes_hashed: 0,
        files_checked: 0,
        mismatched: 0,
        missing: 0,
        failed_paths,
        warnings,
    }
}

/// Returns whether the native app currently has work that can be interrupted.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_lifecycle_state(state: tauri::State<'_, AppState>) -> LifecycleState {
    LifecycleState {
        active_operations: state.has_active_operations(),
        stop_requested: state.should_stop_after_current_file(),
    }
}

/// Starts native lifecycle tracking for an operation adapter.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn begin_operation(
    state: tauri::State<'_, AppState>,
    operation_id: String,
) -> Result<LifecycleState, AppError> {
    if operation_id.trim().is_empty() {
        return Err(AppError::Internal(
            "operation id cannot be empty".to_owned(),
        ));
    }

    state.start_operation(operation_id);
    Ok(LifecycleState {
        active_operations: state.has_active_operations(),
        stop_requested: state.should_stop_after_current_file(),
    })
}

/// Finishes native lifecycle tracking and routes a failure notification if needed.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn finish_operation(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
    operation_id: String,
    outcome: OperationOutcome,
) -> Result<LifecycleState, AppError> {
    state.finish_operation(&operation_id);
    lifecycle::notify_if_needed(&app, outcome).map_err(|error| {
        AppError::Internal(format!("could not show operation notification: {error}"))
    })?;

    Ok(LifecycleState {
        active_operations: state.has_active_operations(),
        stop_requested: state.should_stop_after_current_file(),
    })
}

/// Runs one Flow backup and emits progress while the engine works.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn run_backup(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
    input: RunBackupRequest,
) -> Result<BackupRunResult, AppError> {
    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let operation_id = format!("backup-flow-{}", input.flow_id);
    let cancel = state
        .start_cancellable_operation(operation_id.clone())
        .map_err(AppError::Internal)?;
    let mut observer = BackupObserver::new(app.clone(), operation_id.clone(), input.flow_id);
    let options =
        resolve_advanced_backup_options(&connection, input.flow_id, flow.flow.dst_id, false)?;

    let outcome =
        match nodh_engine::backup::run(&connection, &flow_name, &options, &cancel, &mut observer) {
            Ok(summary) => {
                let (_, failed_paths, warnings) = observer.into_parts();
                backup_success_result(
                    operation_id.clone(),
                    input.flow_id,
                    &summary,
                    failed_paths,
                    warnings,
                )
            }
            Err(error) => {
                let (summary, failed_paths, warnings) = observer.into_parts();
                backup_failure_result(
                    operation_id.clone(),
                    input.flow_id,
                    flow_name.clone(),
                    &error,
                    summary,
                    failed_paths,
                    warnings,
                )
            }
        };

    state.finish_operation(&operation_id);
    let notification_outcome = match outcome.status.as_str() {
        "complete" | "no_changes" => OperationOutcome::Success,
        "partial_failure" => OperationOutcome::PartialFailure,
        _ => OperationOutcome::Failure,
    };
    lifecycle::notify_if_needed(&app, notification_outcome).map_err(|error| {
        AppError::Internal(format!("could not show operation notification: {error}"))
    })?;

    Ok(outcome)
}

/// Runs one read-only Flow verification and emits progress while destination files are read.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn run_verify(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
    input: RunVerifyRequest,
) -> Result<VerifyRunResult, AppError> {
    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let operation_id = format!("verify-flow-{}", input.flow_id);
    let cancel = state
        .start_cancellable_operation(operation_id.clone())
        .map_err(AppError::Internal)?;
    let mut observer = VerifyObserver::new(app.clone(), operation_id.clone(), input.flow_id);

    let outcome = match verify_engine::run(
        &connection,
        &flow_name,
        verify_engine::Options { all: input.all },
        &cancel,
        &mut observer,
    ) {
        Ok(summary) => {
            let (_, failed_paths, warnings) = observer.into_parts();
            verify_result_from_summary(
                operation_id.clone(),
                input.flow_id,
                summary,
                failed_paths,
                warnings,
            )
        }
        Err(error) => {
            let (summary, failed_paths, warnings) = observer.into_parts();
            verify_result_from_error(
                operation_id.clone(),
                input.flow_id,
                flow_name.clone(),
                &error,
                summary,
                failed_paths,
                warnings,
            )
        }
    };

    state.finish_operation(&operation_id);
    let notification_outcome = match outcome.status.as_str() {
        "passed" => OperationOutcome::Success,
        "partial" => OperationOutcome::PartialFailure,
        _ => OperationOutcome::Failure,
    };
    lifecycle::notify_if_needed(&app, notification_outcome).map_err(|error| {
        AppError::Internal(format!("could not show operation notification: {error}"))
    })?;

    Ok(outcome)
}

/// Restores one Flow into a local folder and emits progress while files are written.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn run_restore(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
    input: RunRestoreRequest,
) -> Result<RestoreRunResult, AppError> {
    let target_path = input.target_path.trim();
    if target_path.is_empty() {
        return Err(AppError::Internal(
            "Restore target folder cannot be empty.".to_owned(),
        ));
    }

    let on_conflict = match input.on_conflict.as_str() {
        "skip" => restore_engine::ConflictPolicy::Skip,
        "overwrite" => restore_engine::ConflictPolicy::Overwrite,
        other => {
            return Err(AppError::Internal(format!(
                "Unknown restore conflict policy: {other}"
            )));
        }
    };

    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let operation_id = format!("restore-flow-{}", input.flow_id);
    let target = PathBuf::from(target_path);
    let cancel = state
        .start_cancellable_operation(operation_id.clone())
        .map_err(AppError::Internal)?;
    let mut observer = RestoreObserver::new(app.clone(), operation_id.clone(), input.flow_id);

    let outcome = match restore_engine::run(
        &connection,
        &flow_name,
        &target,
        &restore_engine::Options {
            paths: Vec::new(),
            dry_run: false,
            on_conflict,
        },
        &cancel,
        &mut observer,
    ) {
        Ok(summary) => {
            let (_, failed_paths, warnings) = observer.into_parts();
            restore_result_from_summary(
                operation_id.clone(),
                input.flow_id,
                summary,
                failed_paths,
                warnings,
            )
        }
        Err(error) => {
            let (summary, failed_paths, warnings) = observer.into_parts();
            restore_result_from_error(
                operation_id.clone(),
                input.flow_id,
                flow_name.clone(),
                &target,
                &error,
                summary,
                failed_paths,
                warnings,
            )
        }
    };

    state.finish_operation(&operation_id);
    let notification_outcome = match outcome.status.as_str() {
        "complete" => OperationOutcome::Success,
        "partial_failure" => OperationOutcome::PartialFailure,
        _ => OperationOutcome::Failure,
    };
    lifecycle::notify_if_needed(&app, notification_outcome).map_err(|error| {
        AppError::Internal(format!("could not show operation notification: {error}"))
    })?;

    Ok(outcome)
}

/// Previews old destination copies that can be removed after confirmation.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn preview_prune(input: PreviewPruneRequest) -> Result<PrunePreview, AppError> {
    if input.older_than_days == 0 {
        return Err(AppError::Catalog {
            message: "Cleanup retention must be at least one day.".to_owned(),
            details: None,
        });
    }

    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let plan =
        prune_engine::plan(&connection, &flow_name, input.older_than_days).map_err(|error| {
            AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            }
        })?;
    let candidate_count = plan.candidates.len().try_into().unwrap_or(u64::MAX);
    let candidates = plan
        .candidates
        .iter()
        .take(PRUNE_PREVIEW_LIMIT)
        .map(|candidate| PruneCandidate {
            path: to_slash_lossy(&candidate.rel_path).into_owned(),
            bytes: candidate.size,
        })
        .collect();

    Ok(PrunePreview {
        flow_id: input.flow_id,
        flow_name,
        older_than_days: input.older_than_days,
        candidate_count,
        bytes_recoverable: plan.total_bytes(),
        candidates,
        truncated: plan.candidates.len() > PRUNE_PREVIEW_LIMIT,
        warnings: Vec::new(),
    })
}

/// Removes old destination copies after the frontend has shown a preview.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn run_prune(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
    input: RunPruneRequest,
) -> Result<PruneRunResult, AppError> {
    if input.older_than_days == 0 {
        return Err(AppError::Catalog {
            message: "Cleanup retention must be at least one day.".to_owned(),
            details: None,
        });
    }

    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let operation_id = format!("prune-flow-{}", input.flow_id);
    let cancel = state
        .start_cancellable_operation(operation_id.clone())
        .map_err(AppError::Internal)?;
    let mut observer = PruneObserver::new(app.clone(), operation_id.clone(), input.flow_id);

    let outcome = (|| {
        let plan = prune_engine::plan(&connection, &flow_name, input.older_than_days).map_err(
            |error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            },
        )?;

        match prune_engine::execute(
            &connection,
            &flow_name,
            &plan.candidates,
            input.older_than_days,
            &cancel,
            &mut observer,
        ) {
            Ok(summary) => {
                record_prune_history(&connection, input.flow_id, &summary, input.older_than_days)?;
                let (_, failed_paths, warnings) = observer.into_parts();
                Ok(prune_result_from_summary(
                    operation_id.clone(),
                    input.flow_id,
                    &summary,
                    input.older_than_days,
                    failed_paths,
                    warnings,
                ))
            }
            Err(error) => {
                let (summary, failed_paths, warnings) = observer.into_parts();
                if let Some(summary) = summary.as_ref() {
                    record_prune_history(
                        &connection,
                        input.flow_id,
                        summary,
                        input.older_than_days,
                    )?;
                }
                Ok(prune_result_from_error(
                    operation_id.clone(),
                    input.flow_id,
                    flow_name.clone(),
                    input.older_than_days,
                    &error,
                    summary,
                    failed_paths,
                    warnings,
                ))
            }
        }
    })();

    state.finish_operation(&operation_id);

    match &outcome {
        Ok(result) => {
            let notification_outcome = match result.status.as_str() {
                "complete" => OperationOutcome::Success,
                "partial_failure" => OperationOutcome::PartialFailure,
                _ => OperationOutcome::Failure,
            };
            lifecycle::notify_if_needed(&app, notification_outcome).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
        Err(_) => {
            lifecycle::notify_if_needed(&app, OperationOutcome::Failure).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
    }

    outcome
}

fn delete_source_status(summary: &delete_source_engine::Summary) -> &'static str {
    if summary.interrupted {
        "stopped"
    } else if summary.failed > 0 {
        "partial_failure"
    } else {
        "complete"
    }
}

fn delete_source_message(summary: &delete_source_engine::Summary) -> String {
    match delete_source_status(summary) {
        "complete" if summary.deleted == 0 => {
            "No verified source files were eligible to delete.".to_owned()
        }
        "complete" => format!("Deleted {} source file(s).", summary.deleted),
        "stopped" => "Source cleanup stopped before every candidate was checked.".to_owned(),
        _ => format!(
            "Deleted {} file(s), but {} file(s) need attention.",
            summary.deleted, summary.failed
        ),
    }
}

fn delete_source_summary_json(
    summary: &delete_source_engine::Summary,
    older_than_days: u32,
    mode: &str,
) -> String {
    serde_json::json!({
        "older_than_days": older_than_days,
        "mode": mode,
        "deleted": summary.deleted,
        "bytes_freed": summary.bytes_freed,
        "skipped_stale": summary.skipped_stale,
        "skipped_unsafe": summary.skipped_unsafe,
        "failed": summary.failed,
    })
    .to_string()
}

fn record_delete_source_history(
    connection: &nodh_index::Connection,
    flow_id: i64,
    summary: &delete_source_engine::Summary,
    older_than_days: u32,
    mode: &str,
) -> Result<(), AppError> {
    let run_id = nodh_index::store::runs::start_kind(
        connection,
        flow_id,
        nodh_index::store::runs::KIND_DELETE_SOURCE,
        &nodh_engine::host::name(),
        &nodh_core::time::now_rfc3339(),
    )
    .map_err(|error| AppError::failed("nodh could not record source-cleanup history.", &error))?;
    let status = match delete_source_status(summary) {
        "complete" => nodh_index::store::runs::STATUS_COMPLETE,
        "stopped" => nodh_index::store::runs::STATUS_INTERRUPTED,
        _ => nodh_index::store::runs::STATUS_FAILED,
    };
    nodh_index::store::runs::finish_with_summary(
        connection,
        run_id,
        status,
        &nodh_core::time::now_rfc3339(),
        i64::try_from(summary.deleted).unwrap_or(i64::MAX),
        i64::try_from(summary.bytes_freed).unwrap_or(i64::MAX),
        Some(&delete_source_summary_json(summary, older_than_days, mode)),
    )
    .map_err(|error| AppError::failed("nodh could not record source-cleanup history.", &error))
}

fn delete_source_result_from_summary(
    operation_id: String,
    flow_id: i64,
    summary: &delete_source_engine::Summary,
    older_than_days: u32,
    mode: &str,
    notes: DeleteSourceNotes,
) -> DeleteSourceRunResult {
    DeleteSourceRunResult {
        operation_id,
        flow_id,
        flow_name: summary.flow.clone(),
        status: delete_source_status(summary).to_owned(),
        message: delete_source_message(summary),
        older_than_days,
        mode: mode.to_owned(),
        deleted: summary.deleted,
        bytes_freed: summary.bytes_freed,
        skipped_stale: summary.skipped_stale,
        skipped_unsafe: summary.skipped_unsafe,
        failed: summary.failed,
        failed_paths: notes.failed_paths,
        kept: notes.kept,
        warnings: notes.warnings,
    }
}

#[allow(clippy::too_many_arguments)]
fn delete_source_result_from_error(
    operation_id: String,
    flow_id: i64,
    flow_name: String,
    older_than_days: u32,
    mode: &str,
    error: &NodhError,
    summary: Option<delete_source_engine::Summary>,
    notes: DeleteSourceNotes,
) -> DeleteSourceRunResult {
    if let Some(mut summary) = summary {
        summary.interrupted = matches!(error, NodhError::Interrupted { .. });
        return delete_source_result_from_summary(
            operation_id,
            flow_id,
            &summary,
            older_than_days,
            mode,
            notes,
        );
    }

    DeleteSourceRunResult {
        operation_id,
        flow_id,
        flow_name,
        status: if matches!(error, NodhError::Interrupted { .. }) {
            "stopped".to_owned()
        } else {
            "failed".to_owned()
        },
        message: desktop_message(error),
        older_than_days,
        mode: mode.to_owned(),
        deleted: 0,
        bytes_freed: 0,
        skipped_stale: 0,
        skipped_unsafe: 0,
        failed: 1,
        failed_paths: notes.failed_paths,
        kept: notes.kept,
        warnings: notes.warnings,
    }
}

fn parse_delete_source_mode(raw: &str) -> Result<delete_source_engine::Mode, AppError> {
    match raw {
        "trash" => Ok(delete_source_engine::Mode::Trash),
        "permanent" => Ok(delete_source_engine::Mode::Permanent),
        other => Err(AppError::Catalog {
            message: format!("Unknown delete-source mode {other:?}."),
            details: None,
        }),
    }
}

/// Previews verified source files that can be removed after confirmation.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn preview_delete_source(
    input: PreviewDeleteSourceRequest,
) -> Result<DeleteSourcePreview, AppError> {
    if input.older_than_days == 0 {
        return Err(AppError::Catalog {
            message: "Source-deletion age must be at least one day.".to_owned(),
            details: None,
        });
    }

    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let ignore_inode =
        resolve_delete_source_ignore_inode(&connection, input.flow_id, flow.flow.src_id)?;
    let plan =
        delete_source_engine::plan(&connection, &flow_name, input.older_than_days, ignore_inode)
            .map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })?;
    let candidate_count = plan.candidates.len().try_into().unwrap_or(u64::MAX);
    let candidates = plan
        .candidates
        .iter()
        .take(DELETE_SOURCE_PREVIEW_LIMIT)
        .map(|candidate| DeleteSourceCandidate {
            path: to_slash_lossy(&candidate.rel_path).into_owned(),
            bytes: candidate.size,
        })
        .collect();
    let skipped_changed = plan
        .skipped
        .iter()
        .filter(|s| matches!(s, delete_source_engine::Skipped::Changed { .. }))
        .count()
        .try_into()
        .unwrap_or(u64::MAX);
    let skipped_gone = plan
        .skipped
        .iter()
        .filter(|s| {
            matches!(
                s,
                delete_source_engine::Skipped::Gone { .. }
                    | delete_source_engine::Skipped::DestinationMissing { .. }
                    | delete_source_engine::Skipped::DestinationChanged { .. }
            )
        })
        .count()
        .try_into()
        .unwrap_or(u64::MAX);

    Ok(DeleteSourcePreview {
        flow_id: input.flow_id,
        flow_name,
        older_than_days: input.older_than_days,
        candidate_count,
        bytes_recoverable: plan.total_bytes(),
        candidates,
        truncated: plan.candidates.len() > DELETE_SOURCE_PREVIEW_LIMIT,
        skipped_changed,
        skipped_gone,
        warnings: Vec::new(),
    })
}

/// Removes verified source files after the frontend has shown a preview.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn run_delete_source(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
    input: RunDeleteSourceRequest,
) -> Result<DeleteSourceRunResult, AppError> {
    if input.older_than_days == 0 {
        return Err(AppError::Catalog {
            message: "Source-deletion age must be at least one day.".to_owned(),
            details: None,
        });
    }
    let mode = parse_delete_source_mode(&input.mode)?;

    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let operation_id = format!("delete-source-flow-{}", input.flow_id);
    let cancel = state
        .start_cancellable_operation(operation_id.clone())
        .map_err(AppError::Internal)?;
    let mut observer = DeleteSourceObserver::new(app.clone(), operation_id.clone(), input.flow_id);
    let ignore_inode =
        resolve_delete_source_ignore_inode(&connection, input.flow_id, flow.flow.src_id)?;

    let outcome = (|| {
        let plan = delete_source_engine::plan(
            &connection,
            &flow_name,
            input.older_than_days,
            ignore_inode,
        )
        .map_err(|error| AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        })?;

        match delete_source_engine::execute(
            &connection,
            &flow_name,
            &plan.candidates,
            delete_source_engine::Options { mode },
            ignore_inode,
            &cancel,
            &mut observer,
        ) {
            Ok(summary) => {
                record_delete_source_history(
                    &connection,
                    input.flow_id,
                    &summary,
                    input.older_than_days,
                    &input.mode,
                )?;
                let (_, notes) = observer.into_parts();
                Ok(delete_source_result_from_summary(
                    operation_id.clone(),
                    input.flow_id,
                    &summary,
                    input.older_than_days,
                    &input.mode,
                    notes,
                ))
            }
            Err(error) => {
                let (summary, notes) = observer.into_parts();
                if let Some(summary) = summary.as_ref() {
                    record_delete_source_history(
                        &connection,
                        input.flow_id,
                        summary,
                        input.older_than_days,
                        &input.mode,
                    )?;
                }
                Ok(delete_source_result_from_error(
                    operation_id.clone(),
                    input.flow_id,
                    flow_name.clone(),
                    input.older_than_days,
                    &input.mode,
                    &error,
                    summary,
                    notes,
                ))
            }
        }
    })();

    state.finish_operation(&operation_id);

    match &outcome {
        Ok(result) => {
            let notification_outcome = match result.status.as_str() {
                "complete" => OperationOutcome::Success,
                "partial_failure" => OperationOutcome::PartialFailure,
                _ => OperationOutcome::Failure,
            };
            lifecycle::notify_if_needed(&app, notification_outcome).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
        Err(_) => {
            lifecycle::notify_if_needed(&app, OperationOutcome::Failure).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
    }

    outcome
}

fn reindex_status(summary: &reindex_engine::Summary) -> &'static str {
    if summary.interrupted {
        "stopped"
    } else if summary.failed > 0 {
        "partial_failure"
    } else {
        "complete"
    }
}

fn reindex_message(summary: &reindex_engine::Summary) -> String {
    let rebuilt = summary.seeded_from_snapshot + summary.reconstructed;
    match reindex_status(summary) {
        "complete" => format!(
            "Rebuilt {rebuilt} row(s) from the destination ({} confirmed against the \
             source, {} from destination evidence only).",
            summary.source_confirmed, summary.degraded
        ),
        "stopped" => "Index rebuild stopped before every destination entry was processed. \
                      Nothing was lost: run it again to carry on."
            .to_owned(),
        _ => format!(
            "Rebuilt {rebuilt} row(s), but {} entr{} could not be reconstructed.",
            summary.failed,
            if summary.failed == 1 { "y" } else { "ies" }
        ),
    }
}

fn reindex_summary_json(
    summary: &reindex_engine::Summary,
    allow_unreachable_source: bool,
) -> String {
    serde_json::json!({
        "allow_unreachable_source": allow_unreachable_source,
        "seeded_from_snapshot": summary.seeded_from_snapshot,
        "reconstructed": summary.reconstructed,
        "source_confirmed": summary.source_confirmed,
        "degraded": summary.degraded,
        "skipped_foreign": summary.skipped_foreign,
        "bytes_hashed": summary.bytes_hashed,
        "failed": summary.failed,
    })
    .to_string()
}

fn record_reindex_history(
    connection: &nodh_index::Connection,
    flow_id: i64,
    summary: &reindex_engine::Summary,
    allow_unreachable_source: bool,
) -> Result<(), AppError> {
    let run_id = nodh_index::store::runs::start_kind(
        connection,
        flow_id,
        nodh_index::store::runs::KIND_REINDEX,
        &nodh_engine::host::name(),
        &nodh_core::time::now_rfc3339(),
    )
    .map_err(|error| AppError::failed("nodh could not record index-rebuild history.", &error))?;
    let status = match reindex_status(summary) {
        "complete" => nodh_index::store::runs::STATUS_COMPLETE,
        "stopped" => nodh_index::store::runs::STATUS_INTERRUPTED,
        _ => nodh_index::store::runs::STATUS_FAILED,
    };
    let rebuilt = summary.seeded_from_snapshot + summary.reconstructed;
    nodh_index::store::runs::finish_with_summary(
        connection,
        run_id,
        status,
        &nodh_core::time::now_rfc3339(),
        i64::try_from(rebuilt).unwrap_or(i64::MAX),
        i64::try_from(summary.bytes_hashed).unwrap_or(i64::MAX),
        Some(&reindex_summary_json(summary, allow_unreachable_source)),
    )
    .map_err(|error| AppError::failed("nodh could not record index-rebuild history.", &error))
}

fn reindex_result_from_summary(
    operation_id: String,
    flow_id: i64,
    summary: &reindex_engine::Summary,
    allow_unreachable_source: bool,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> ReindexRunResult {
    ReindexRunResult {
        operation_id,
        flow_id,
        flow_name: summary.flow.clone(),
        status: reindex_status(summary).to_owned(),
        message: reindex_message(summary),
        allow_unreachable_source,
        seeded_from_snapshot: summary.seeded_from_snapshot,
        reconstructed: summary.reconstructed,
        source_confirmed: summary.source_confirmed,
        degraded: summary.degraded,
        skipped_foreign: summary.skipped_foreign,
        bytes_hashed: summary.bytes_hashed,
        failed: summary.failed,
        failed_paths,
        warnings,
    }
}

#[allow(clippy::too_many_arguments)]
fn reindex_result_from_error(
    operation_id: String,
    flow_id: i64,
    flow_name: String,
    allow_unreachable_source: bool,
    error: &NodhError,
    summary: Option<reindex_engine::Summary>,
    failed_paths: Vec<String>,
    warnings: Vec<String>,
) -> ReindexRunResult {
    if let Some(mut summary) = summary {
        summary.interrupted = matches!(error, NodhError::Interrupted { .. });
        return reindex_result_from_summary(
            operation_id,
            flow_id,
            &summary,
            allow_unreachable_source,
            failed_paths,
            warnings,
        );
    }

    ReindexRunResult {
        operation_id,
        flow_id,
        flow_name,
        status: if matches!(error, NodhError::Interrupted { .. }) {
            "stopped".to_owned()
        } else {
            "failed".to_owned()
        },
        message: desktop_message(error),
        allow_unreachable_source,
        seeded_from_snapshot: 0,
        reconstructed: 0,
        source_confirmed: 0,
        degraded: 0,
        skipped_foreign: 0,
        bytes_hashed: 0,
        failed: 1,
        failed_paths,
        warnings,
    }
}

/// Previews how many currently tracked rows a Flow's index rebuild would discard.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn preview_reindex(input: PreviewReindexRequest) -> Result<ReindexPreview, AppError> {
    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let existing_rows = nodh_index::store::files::counts_by_state(&connection, flow.id)
        .map_err(map_location_error)?
        .total();
    Ok(ReindexPreview {
        flow_id: input.flow_id,
        flow_name: flow.flow.name.clone(),
        existing_rows: u64::try_from(existing_rows).unwrap_or(u64::MAX),
    })
}

/// Rebuilds one Flow's index rows from what is on its destination, discarding the
/// rows currently tracked for it.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn run_reindex(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
    input: RunReindexRequest,
) -> Result<ReindexRunResult, AppError> {
    let connection = catalog_connection()?;
    let flow = flow_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let operation_id = format!("reindex-flow-{}", input.flow_id);
    let cancel = state
        .start_cancellable_operation(operation_id.clone())
        .map_err(AppError::Internal)?;
    let mut observer = ReindexObserver::new(app.clone(), operation_id.clone(), input.flow_id);

    let outcome = match reindex_engine::run(
        &connection,
        &flow_name,
        reindex_engine::Options {
            allow_unreachable_source: input.allow_unreachable_source,
            dry_run: false,
        },
        &cancel,
        &mut observer,
    ) {
        Ok(summary) => {
            record_reindex_history(
                &connection,
                input.flow_id,
                &summary,
                input.allow_unreachable_source,
            )?;
            let (_, failed_paths, warnings) = observer.into_parts();
            Ok(reindex_result_from_summary(
                operation_id.clone(),
                input.flow_id,
                &summary,
                input.allow_unreachable_source,
                failed_paths,
                warnings,
            ))
        }
        Err(error) => {
            let (summary, failed_paths, warnings) = observer.into_parts();
            if let Some(summary) = summary.as_ref() {
                record_reindex_history(
                    &connection,
                    input.flow_id,
                    summary,
                    input.allow_unreachable_source,
                )?;
            }
            Ok(reindex_result_from_error(
                operation_id.clone(),
                input.flow_id,
                flow_name.clone(),
                input.allow_unreachable_source,
                &error,
                summary,
                failed_paths,
                warnings,
            ))
        }
    };

    state.finish_operation(&operation_id);

    match &outcome {
        Ok(result) => {
            let notification_outcome = match result.status.as_str() {
                "complete" => OperationOutcome::Success,
                "partial_failure" => OperationOutcome::PartialFailure,
                _ => OperationOutcome::Failure,
            };
            lifecycle::notify_if_needed(&app, notification_outcome).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
        Err(_) => {
            lifecycle::notify_if_needed(&app, OperationOutcome::Failure).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
    }

    outcome
}

/// Reads `delete_source_days` at Flow, source-Location, and global scope, plus the
/// effective value a run would actually use.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_delete_source_days_settings(
    input: GetDeleteSourceDaysSettingsRequest,
) -> Result<DeleteSourceDaysSettings, AppError> {
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    let source_location_id = detail.flow.src_id;

    let read = |location_id: Option<i64>, flow_id: Option<i64>| {
        nodh_index::store::settings::get(
            &connection,
            location_id,
            flow_id,
            nodh_core::settings::KEY_DELETE_SOURCE_DAYS,
        )
        .map_err(|error| {
            AppError::failed("nodh could not read the delete-source setting.", &error)
        })?
        .map(|raw| {
            nodh_core::settings::parse_delete_source_days(&raw).map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })
        })
        .transpose()
    };

    let flow_override = read(None, Some(input.flow_id))?;
    let location_override = read(Some(source_location_id), None)?;
    let global_value = read(None, None)?;

    let (effective, effective_source) = if let Some(days) = flow_override {
        (Some(days), "flow")
    } else if let Some(days) = location_override {
        (Some(days), "location")
    } else if let Some(days) = global_value {
        (Some(days), "global")
    } else {
        (None, "none")
    };

    Ok(DeleteSourceDaysSettings {
        flow_override,
        location_override,
        global_value,
        effective,
        effective_source: effective_source.to_owned(),
    })
}

/// Reads the `delete_source_days` override set directly on one Location, independent
/// of any Flow — used by the Locations page, which has no single Flow in view.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_location_delete_source_days(
    input: GetLocationDeleteSourceDaysRequest,
) -> Result<Option<u32>, AppError> {
    let connection = catalog_connection()?;
    nodh_index::store::settings::get(
        &connection,
        Some(input.location_id),
        None,
        nodh_core::settings::KEY_DELETE_SOURCE_DAYS,
    )
    .map_err(|error| AppError::failed("nodh could not read the delete-source setting.", &error))?
    .map(|raw| {
        nodh_core::settings::parse_delete_source_days(&raw).map_err(|error| AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        })
    })
    .transpose()
}

/// Sets `delete_source_days` at Flow or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_delete_source_days(input: SetDeleteSourceDaysRequest) -> Result<(), AppError> {
    nodh_core::settings::parse_delete_source_days(&input.days.to_string()).map_err(|error| {
        AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        }
    })?;

    let (location_id, flow_id) = match input.scope.as_str() {
        "flow" => (None, Some(input.id)),
        "location" => (Some(input.id), None),
        other => {
            return Err(AppError::Catalog {
                message: format!("Unknown settings scope {other:?}."),
                details: None,
            });
        }
    };

    let connection = catalog_connection()?;
    nodh_index::store::settings::set(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_DELETE_SOURCE_DAYS,
        &input.days.to_string(),
    )
    .map_err(|error| AppError::failed("nodh could not save the delete-source setting.", &error))
}

/// Clears a `delete_source_days` override at Flow or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn unset_delete_source_days(input: UnsetDeleteSourceDaysRequest) -> Result<(), AppError> {
    let (location_id, flow_id) = match input.scope.as_str() {
        "flow" => (None, Some(input.id)),
        "location" => (Some(input.id), None),
        other => {
            return Err(AppError::Catalog {
                message: format!("Unknown settings scope {other:?}."),
                details: None,
            });
        }
    };

    let connection = catalog_connection()?;
    nodh_index::store::settings::unset(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_DELETE_SOURCE_DAYS,
    )
    .map_err(|error| AppError::failed("nodh could not clear the delete-source setting.", &error))
}

/// Reads `prune_days` at Flow, destination-Location, and global scope, plus the
/// effective value a run would actually use — mirrors `nodh prune`'s own resolution,
/// which walks the flow's *destination* Location, since that is what a cleanup
/// retention window is really about.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_prune_days_settings(
    input: GetPruneDaysSettingsRequest,
) -> Result<PruneDaysSettings, AppError> {
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    let destination_location_id = detail.flow.dst_id;

    let read = |location_id: Option<i64>, flow_id: Option<i64>| {
        nodh_index::store::settings::get(
            &connection,
            location_id,
            flow_id,
            nodh_core::settings::KEY_PRUNE_DAYS,
        )
        .map_err(|error| AppError::failed("nodh could not read the cleanup setting.", &error))?
        .map(|raw| {
            nodh_core::settings::parse_prune_days(&raw).map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })
        })
        .transpose()
    };

    let flow_override = read(None, Some(input.flow_id))?;
    let location_override = read(Some(destination_location_id), None)?;
    let global_value = read(None, None)?;

    let (effective, effective_source) = if let Some(days) = flow_override {
        (Some(days), "flow")
    } else if let Some(days) = location_override {
        (Some(days), "location")
    } else if let Some(days) = global_value {
        (Some(days), "global")
    } else {
        (None, "none")
    };

    Ok(PruneDaysSettings {
        flow_override,
        location_override,
        global_value,
        effective,
        effective_source: effective_source.to_owned(),
    })
}

/// Reads the `prune_days` override set directly on one Location, independent of any
/// Flow — used by the Locations page, which has no single Flow in view.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_location_prune_days(
    input: GetLocationPruneDaysRequest,
) -> Result<Option<u32>, AppError> {
    let connection = catalog_connection()?;
    nodh_index::store::settings::get(
        &connection,
        Some(input.location_id),
        None,
        nodh_core::settings::KEY_PRUNE_DAYS,
    )
    .map_err(|error| AppError::failed("nodh could not read the cleanup setting.", &error))?
    .map(|raw| {
        nodh_core::settings::parse_prune_days(&raw).map_err(|error| AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        })
    })
    .transpose()
}

/// Reads the global `prune_days` default, with no Flow or Location in view — used by
/// the Settings page's Retention tab.
#[tauri::command]
pub fn get_global_prune_days() -> Result<Option<u32>, AppError> {
    let connection = catalog_connection()?;
    nodh_index::store::settings::get(&connection, None, None, nodh_core::settings::KEY_PRUNE_DAYS)
        .map_err(|error| AppError::failed("nodh could not read the cleanup setting.", &error))?
        .map(|raw| {
            nodh_core::settings::parse_prune_days(&raw).map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })
        })
        .transpose()
}

/// Resolves a "global"/"location"/"flow" scope string plus optional id to the
/// `(location_id, flow_id)` pair the store layer keys on.
fn resolve_prune_days_scope(
    scope: &str,
    id: Option<i64>,
) -> Result<(Option<i64>, Option<i64>), AppError> {
    match scope {
        "global" => Ok((None, None)),
        "location" => id
            .map(|id| (Some(id), None))
            .ok_or_else(|| AppError::Catalog {
                message: "A Location id is required for a location-scoped setting.".to_owned(),
                details: None,
            }),
        "flow" => id
            .map(|id| (None, Some(id)))
            .ok_or_else(|| AppError::Catalog {
                message: "A Flow id is required for a flow-scoped setting.".to_owned(),
                details: None,
            }),
        other => Err(AppError::Catalog {
            message: format!("Unknown settings scope {other:?}."),
            details: None,
        }),
    }
}

/// Reads the glob patterns every backup run skips, on top of each Flow's own list.
#[tauri::command]
pub fn get_global_excludes() -> Result<Vec<String>, AppError> {
    let connection = catalog_connection()?;
    let raw = nodh_index::store::settings::get(
        &connection,
        None,
        None,
        nodh_core::settings::KEY_EXCLUDES,
    )
    .map_err(|error| AppError::failed("nodh could not read the global exclude list.", &error))?;
    Ok(raw
        .map(|raw| nodh_core::settings::split_excludes(&raw))
        .unwrap_or_default())
}

/// Replaces the global exclude list. An empty list removes the setting, so no blank
/// value stays in the catalog.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_global_excludes(input: SetGlobalExcludesRequest) -> Result<(), AppError> {
    let joined =
        nodh_core::settings::join_excludes(&input.patterns).map_err(|error| AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        })?;
    let connection = catalog_connection()?;
    let key = nodh_core::settings::KEY_EXCLUDES;
    let result = if joined.is_empty() {
        // Clearing a list that was never saved is not an error.
        match nodh_index::store::settings::unset(&connection, None, None, key) {
            Err(NodhError::NotFound { .. }) => Ok(()),
            other => other,
        }
    } else {
        nodh_index::store::settings::set(&connection, None, None, key, &joined)
    };
    result.map_err(|error| AppError::failed("nodh could not save the global exclude list.", &error))
}

/// Resolves the scope of a skip list. Global scope has no meaning here: the global list
/// itself is the place to remove a pattern for every Flow.
fn resolve_skip_scope(scope: &str, id: i64) -> Result<(Option<i64>, Option<i64>), AppError> {
    if scope == "global" {
        return Err(AppError::Catalog {
            message: "Skipped global excludes apply to a Location or a Flow only.".to_owned(),
            details: None,
        });
    }
    resolve_prune_days_scope(scope, Some(id))
}

/// Reads the global exclude patterns that one Location or one Flow does not apply.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_skipped_global_excludes(
    input: GetSkippedGlobalExcludesRequest,
) -> Result<Vec<String>, AppError> {
    let (location_id, flow_id) = resolve_skip_scope(&input.scope, input.id)?;
    let connection = catalog_connection()?;
    let raw = nodh_index::store::settings::get(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_SKIP_GLOBAL_EXCLUDES,
    )
    .map_err(|error| AppError::failed("nodh could not read the skipped exclude rules.", &error))?;
    Ok(raw
        .map(|raw| nodh_core::settings::split_excludes(&raw))
        .unwrap_or_default())
}

/// Replaces the global exclude patterns that one Location or one Flow does not apply.
/// An empty list removes the setting.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_skipped_global_excludes(input: SetSkippedGlobalExcludesRequest) -> Result<(), AppError> {
    let (location_id, flow_id) = resolve_skip_scope(&input.scope, input.id)?;
    let joined =
        nodh_core::settings::join_excludes(&input.patterns).map_err(|error| AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        })?;
    let connection = catalog_connection()?;
    let key = nodh_core::settings::KEY_SKIP_GLOBAL_EXCLUDES;
    let result = if joined.is_empty() {
        match nodh_index::store::settings::unset(&connection, location_id, flow_id, key) {
            Err(NodhError::NotFound { .. }) => Ok(()),
            other => other,
        }
    } else {
        nodh_index::store::settings::set(&connection, location_id, flow_id, key, &joined)
    };
    result
        .map_err(|error| AppError::failed("nodh could not save the skipped exclude rules.", &error))
}

/// Sets `prune_days` at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_prune_days(input: SetPruneDaysRequest) -> Result<(), AppError> {
    nodh_core::settings::parse_prune_days(&input.days.to_string()).map_err(|error| {
        AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        }
    })?;

    let (location_id, flow_id) = resolve_prune_days_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::set(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_PRUNE_DAYS,
        &input.days.to_string(),
    )
    .map_err(|error| AppError::failed("nodh could not save the cleanup setting.", &error))
}

/// Clears a `prune_days` override at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn unset_prune_days(input: UnsetPruneDaysRequest) -> Result<(), AppError> {
    let (location_id, flow_id) = resolve_prune_days_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::unset(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_PRUNE_DAYS,
    )
    .map_err(|error| AppError::failed("nodh could not clear the cleanup setting.", &error))
}

/// Reads `verify_all_days` at Flow, destination-Location, and global scope, plus the
/// schedule that applies and whether a full verify is due. Resolution mirrors the CLI's
/// post-backup scheduled verify, including its 30-day default when nothing is set.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_verify_all_settings(
    input: GetPruneDaysSettingsRequest,
) -> Result<VerifyAllSettings, AppError> {
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    let read_error = |error: NodhError| {
        AppError::failed("nodh could not read the full-verify schedule.", &error)
    };
    let read = |location_id: Option<i64>, flow_id: Option<i64>| {
        let raw = nodh_index::store::settings::get(
            &connection,
            location_id,
            flow_id,
            nodh_core::settings::KEY_VERIFY_ALL_DAYS,
        )
        .map_err(read_error)?;
        if let Some(raw) = raw.as_deref() {
            nodh_core::settings::parse_verify_all_days(raw).map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })?;
        }
        Ok::<_, AppError>(raw)
    };

    let flow_override = read(None, Some(input.flow_id))?;
    let location_override = read(Some(detail.flow.dst_id), None)?;
    let global_value = read(None, None)?;

    let (raw, effective_source) = match (&flow_override, &location_override, &global_value) {
        (Some(raw), _, _) => (Some(raw.as_str()), "flow"),
        (None, Some(raw), _) => (Some(raw.as_str()), "location"),
        (None, None, Some(raw)) => (Some(raw.as_str()), "global"),
        (None, None, None) => (None, "default"),
    };
    let effective_days = match raw {
        Some(raw) => nodh_core::settings::parse_verify_all_days(raw).map_err(read_error)?,
        None => Some(nodh_core::settings::DEFAULT_VERIFY_ALL_DAYS),
    };

    let last_full_verify_at =
        nodh_index::store::runs::last_full_verify_at(&connection, input.flow_id)
            .map_err(read_error)?;
    let due = match effective_days {
        Some(days) => nodh_engine::verify::full_verify_due(
            &connection,
            &detail.flow.name,
            days,
            nodh_core::time::now_secs(),
        )
        .map_err(read_error)?,
        None => false,
    };

    Ok(VerifyAllSettings {
        flow_override,
        location_override,
        global_value,
        effective_days,
        effective_source: effective_source.to_owned(),
        last_full_verify_at,
        due,
    })
}

/// Sets `verify_all_days` (a day count or `"off"`) at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_verify_all_days(input: SetVerifyAllDaysRequest) -> Result<(), AppError> {
    let value = input.value.trim();
    nodh_core::settings::parse_verify_all_days(value).map_err(|error| AppError::Catalog {
        message: desktop_message(&error),
        details: Some(error.to_string()),
    })?;
    let (location_id, flow_id) = resolve_prune_days_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::set(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_VERIFY_ALL_DAYS,
        value,
    )
    .map_err(|error| AppError::failed("nodh could not save the full-verify schedule.", &error))
}

/// Clears a `verify_all_days` override at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn unset_verify_all_days(input: UnsetPruneDaysRequest) -> Result<(), AppError> {
    let (location_id, flow_id) = resolve_prune_days_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::unset(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_VERIFY_ALL_DAYS,
    )
    .map_err(|error| AppError::failed("nodh could not clear the full-verify schedule.", &error))
}

/// Reads `backup_schedule` at Flow, destination-Location, and global scope, plus the
/// schedule that applies and when this Flow runs next. Resolution is the same as
/// `nodh schedule run-due`: unset everywhere means off.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_backup_schedule_settings(
    input: GetPruneDaysSettingsRequest,
) -> Result<BackupScheduleSettings, AppError> {
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    let read_error =
        |error: NodhError| AppError::failed("nodh could not read the backup schedule.", &error);
    let read = |location_id: Option<i64>, flow_id: Option<i64>| {
        nodh_index::store::settings::get(
            &connection,
            location_id,
            flow_id,
            nodh_core::settings::KEY_BACKUP_SCHEDULE,
        )
        .map_err(read_error)
    };

    let flow_override = read(None, Some(input.flow_id))?;
    let location_override = read(Some(detail.flow.dst_id), None)?;
    let global_value = read(None, None)?;
    let effective_source = match (&flow_override, &location_override, &global_value) {
        (Some(_), _, _) => "flow",
        (None, Some(_), _) => "location",
        (None, None, Some(_)) => "global",
        (None, None, None) => "default",
    };

    let schedule =
        nodh_engine::schedule::of(&connection, &detail).map_err(|error| AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        })?;
    Ok(BackupScheduleSettings {
        flow_override,
        location_override,
        global_value,
        effective: schedule.schedule.map(|value| value.to_string()),
        effective_source: effective_source.to_owned(),
        last_attempt_at: schedule.last_attempt_at,
        next_due_at: schedule.next_due_secs.map(nodh_core::time::format_rfc3339),
        present: schedule.present,
        conditions: read_schedule_conditions(
            &connection,
            Some(input.flow_id),
            Some(detail.flow.dst_id),
        )?,
        inherited_conditions: read_schedule_conditions(
            &connection,
            None,
            Some(detail.flow.dst_id),
        )?,
    })
}

/// Resolves the schedule conditions at one scope and every wider one, the same way the
/// scheduled job does. Unset everywhere means: back up on battery, and catch up.
fn read_schedule_conditions(
    connection: &nodh_index::Connection,
    flow_id: Option<i64>,
    location_id: Option<i64>,
) -> Result<ScheduleConditions, AppError> {
    use nodh_core::settings as keys;
    let read = |key: &str, parse: fn(&str) -> nodh_core::Result<bool>, default: bool| {
        nodh_index::store::settings::resolve(connection, key, flow_id, location_id)
            .and_then(|raw| raw.map_or(Ok(default), |raw| parse(&raw)))
            .map_err(|error| AppError::failed("nodh could not read the schedule settings.", &error))
    };
    Ok(ScheduleConditions {
        skip_on_battery: read(
            keys::KEY_SCHEDULE_SKIP_ON_BATTERY,
            keys::parse_schedule_skip_on_battery,
            false,
        )?,
        catch_up: read(
            keys::KEY_SCHEDULE_CATCH_UP,
            keys::parse_schedule_catch_up,
            true,
        )?,
    })
}

/// The keys one schedule is made of. Save and reset always touch all of them, so a
/// Flow either follows the default schedule fully or has its own fully.
const SCHEDULE_KEYS: [&str; 3] = [
    nodh_core::settings::KEY_BACKUP_SCHEDULE,
    nodh_core::settings::KEY_SCHEDULE_SKIP_ON_BATTERY,
    nodh_core::settings::KEY_SCHEDULE_CATCH_UP,
];

/// Reads the global default schedule and its conditions.
#[tauri::command]
pub fn get_global_backup_schedule() -> Result<GlobalBackupSchedule, AppError> {
    let connection = catalog_connection()?;
    let value = nodh_index::store::settings::get(
        &connection,
        None,
        None,
        nodh_core::settings::KEY_BACKUP_SCHEDULE,
    )
    .map_err(|error| AppError::failed("nodh could not read the backup schedule.", &error))?;
    Ok(GlobalBackupSchedule {
        value,
        conditions: read_schedule_conditions(&connection, None, None)?,
    })
}

/// Saves `backup_schedule` (`off`, `every:<hours>`, `daily:<hour>`,
/// `weekly:<days>:<hour>` or `connect:<hours>`) and both schedule conditions at Global,
/// Flow, or Location scope.
/// The canonical form is stored, so the app and `nodh schedule show` read back the same
/// text.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_backup_schedule(input: SetBackupScheduleRequest) -> Result<(), AppError> {
    let parsed =
        nodh_core::settings::parse_backup_schedule(input.value.trim()).map_err(|error| {
            AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            }
        })?;
    let value = parsed.map_or_else(
        || nodh_core::backup_schedule::OFF.to_owned(),
        |schedule| schedule.to_string(),
    );
    let (location_id, flow_id) = resolve_prune_days_scope(&input.scope, input.id)?;
    let [schedule_key, battery_key, catch_up_key] = SCHEDULE_KEYS;
    let values = [
        (schedule_key, value),
        (battery_key, input.conditions.skip_on_battery.to_string()),
        (catch_up_key, input.conditions.catch_up.to_string()),
    ];

    let connection = catalog_connection()?;
    for (key, value) in values {
        nodh_index::store::settings::set(&connection, location_id, flow_id, key, &value).map_err(
            |error| AppError::failed("nodh could not save the backup schedule.", &error),
        )?;
    }
    Ok(())
}

/// Clears the schedule and its conditions at Global, Flow, or Location scope, so the
/// scope follows the next wider one again.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn unset_backup_schedule(input: UnsetPruneDaysRequest) -> Result<(), AppError> {
    let (location_id, flow_id) = resolve_prune_days_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    for key in SCHEDULE_KEYS {
        match nodh_index::store::settings::unset(&connection, location_id, flow_id, key) {
            Ok(()) | Err(NodhError::NotFound { .. }) => {}
            Err(error) => {
                return Err(AppError::failed(
                    "nodh could not clear the backup schedule.",
                    &error,
                ));
            }
        }
    }
    Ok(())
}

/// Reads `stop_behavior` at Flow, destination-Location, and global scope, plus the
/// effective value a run would actually use. Unlike `prune_days`, there is always a
/// real default to fall back to, so `effective` is never absent.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_stop_behavior_settings(
    input: GetStopBehaviorSettingsRequest,
) -> Result<StopBehaviorSettings, AppError> {
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    let destination_location_id = detail.flow.dst_id;

    let read = |location_id: Option<i64>, flow_id: Option<i64>| {
        nodh_index::store::settings::get(
            &connection,
            location_id,
            flow_id,
            nodh_core::settings::KEY_STOP_BEHAVIOR,
        )
        .map_err(|error| {
            AppError::failed("nodh could not read the stop-behavior setting.", &error)
        })?
        .map(|raw| {
            nodh_core::settings::parse_stop_behavior(&raw)
                .map(str::to_owned)
                .map_err(|error| AppError::Catalog {
                    message: desktop_message(&error),
                    details: Some(error.to_string()),
                })
        })
        .transpose()
    };

    let flow_override = read(None, Some(input.flow_id))?;
    let location_override = read(Some(destination_location_id), None)?;
    let global_value = read(None, None)?;

    let (effective, effective_source) = if let Some(value) = &flow_override {
        (value.clone(), "flow")
    } else if let Some(value) = &location_override {
        (value.clone(), "location")
    } else if let Some(value) = &global_value {
        (value.clone(), "global")
    } else {
        (
            nodh_core::settings::STOP_BEHAVIOR_AFTER_CURRENT_FILE.to_owned(),
            "default",
        )
    };

    Ok(StopBehaviorSettings {
        flow_override,
        location_override,
        global_value,
        effective,
        effective_source: effective_source.to_owned(),
    })
}

/// Reads the `stop_behavior` override set directly on one Location, independent of
/// any Flow — used by the Locations page, which has no single Flow in view.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_location_stop_behavior(
    input: GetLocationStopBehaviorRequest,
) -> Result<Option<String>, AppError> {
    let connection = catalog_connection()?;
    nodh_index::store::settings::get(
        &connection,
        Some(input.location_id),
        None,
        nodh_core::settings::KEY_STOP_BEHAVIOR,
    )
    .map_err(|error| AppError::failed("nodh could not read the stop-behavior setting.", &error))?
    .map(|raw| {
        nodh_core::settings::parse_stop_behavior(&raw)
            .map(str::to_owned)
            .map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })
    })
    .transpose()
}

/// Reads the global `stop_behavior` default, with no Flow or Location in view — used
/// by the Settings page.
#[tauri::command]
pub fn get_global_stop_behavior() -> Result<Option<String>, AppError> {
    let connection = catalog_connection()?;
    nodh_index::store::settings::get(
        &connection,
        None,
        None,
        nodh_core::settings::KEY_STOP_BEHAVIOR,
    )
    .map_err(|error| AppError::failed("nodh could not read the stop-behavior setting.", &error))?
    .map(|raw| {
        nodh_core::settings::parse_stop_behavior(&raw)
            .map(str::to_owned)
            .map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })
    })
    .transpose()
}

/// Resolves a "global"/"location"/"flow" scope string plus optional id to the
/// `(location_id, flow_id)` pair the store layer keys on.
fn resolve_stop_behavior_scope(
    scope: &str,
    id: Option<i64>,
) -> Result<(Option<i64>, Option<i64>), AppError> {
    match scope {
        "global" => Ok((None, None)),
        "location" => id
            .map(|id| (Some(id), None))
            .ok_or_else(|| AppError::Catalog {
                message: "A Location id is required for a location-scoped setting.".to_owned(),
                details: None,
            }),
        "flow" => id
            .map(|id| (None, Some(id)))
            .ok_or_else(|| AppError::Catalog {
                message: "A Flow id is required for a flow-scoped setting.".to_owned(),
                details: None,
            }),
        other => Err(AppError::Catalog {
            message: format!("Unknown settings scope {other:?}."),
            details: None,
        }),
    }
}

/// Sets `stop_behavior` at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_stop_behavior(input: SetStopBehaviorRequest) -> Result<(), AppError> {
    nodh_core::settings::parse_stop_behavior(&input.value).map_err(|error| AppError::Catalog {
        message: desktop_message(&error),
        details: Some(error.to_string()),
    })?;

    let (location_id, flow_id) = resolve_stop_behavior_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::set(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_STOP_BEHAVIOR,
        &input.value,
    )
    .map_err(|error| AppError::failed("nodh could not save the stop-behavior setting.", &error))
}

/// Clears a `stop_behavior` override at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn unset_stop_behavior(input: UnsetStopBehaviorRequest) -> Result<(), AppError> {
    let (location_id, flow_id) = resolve_stop_behavior_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::unset(
        &connection,
        location_id,
        flow_id,
        nodh_core::settings::KEY_STOP_BEHAVIOR,
    )
    .map_err(|error| AppError::failed("nodh could not clear the stop-behavior setting.", &error))
}

/// Validates a raw setting value for one of the five advanced backup flags, returning
/// its canonical string form. Shared by every advanced-backup command so validation
/// stays in one place rather than one `match` per command.
fn parse_advanced_value(key: &str, raw: &str) -> Result<String, AppError> {
    let result = match key {
        nodh_core::settings::KEY_WRITERS => {
            nodh_core::settings::parse_writers(raw).map(|v| v.to_string())
        }
        nodh_core::settings::KEY_FILES_CACHE => {
            nodh_core::settings::parse_files_cache(raw).map(str::to_owned)
        }
        nodh_core::settings::KEY_IGNORE_INODE => {
            nodh_core::settings::parse_ignore_inode(raw).map(|v| v.to_string())
        }
        nodh_core::settings::KEY_CLONE_FILES => {
            nodh_core::settings::parse_clone_files(raw).map(|v| v.to_string())
        }
        nodh_core::settings::KEY_DURABILITY => {
            nodh_core::settings::parse_durability(raw).map(|v| v.as_str().to_owned())
        }
        other => {
            return Err(AppError::Catalog {
                message: format!("Unknown advanced backup setting {other:?}."),
                details: None,
            });
        }
    };
    result.map_err(|error| AppError::Catalog {
        message: desktop_message(&error),
        details: Some(error.to_string()),
    })
}

/// The five advanced backup setting keys, in display order.
const ADVANCED_BACKUP_KEYS: [&str; 5] = [
    nodh_core::settings::KEY_WRITERS,
    nodh_core::settings::KEY_FILES_CACHE,
    nodh_core::settings::KEY_IGNORE_INODE,
    nodh_core::settings::KEY_CLONE_FILES,
    nodh_core::settings::KEY_DURABILITY,
];

/// The compiled engine default for one advanced backup flag, as a canonical string —
/// `None` for `writers`, which has no fixed default (an unset writers count means "let
/// the engine auto-tune").
fn advanced_key_default(key: &str) -> Option<&'static str> {
    match key {
        nodh_core::settings::KEY_FILES_CACHE => Some("ctime,inode,size"),
        nodh_core::settings::KEY_IGNORE_INODE => Some("false"),
        nodh_core::settings::KEY_CLONE_FILES => Some("true"),
        nodh_core::settings::KEY_DURABILITY => Some("safe"),
        _ => None,
    }
}

/// Resolves a "global"/"location"/"flow" scope string plus optional id to the
/// `(location_id, flow_id)` pair the store layer keys on. A separate function from
/// `resolve_prune_days_scope`/`resolve_stop_behavior_scope` (identical logic) to avoid
/// touching that already-tested code for an unrelated feature.
fn resolve_advanced_backup_scope(
    scope: &str,
    id: Option<i64>,
) -> Result<(Option<i64>, Option<i64>), AppError> {
    match scope {
        "global" => Ok((None, None)),
        "location" => id
            .map(|id| (Some(id), None))
            .ok_or_else(|| AppError::Catalog {
                message: "A Location id is required for a location-scoped setting.".to_owned(),
                details: None,
            }),
        "flow" => id
            .map(|id| (None, Some(id)))
            .ok_or_else(|| AppError::Catalog {
                message: "A Flow id is required for a flow-scoped setting.".to_owned(),
                details: None,
            }),
        other => Err(AppError::Catalog {
            message: format!("Unknown settings scope {other:?}."),
            details: None,
        }),
    }
}

/// Reads one advanced backup flag at Flow, destination-Location, and global scope, plus
/// the effective value a run would actually use.
fn read_advanced_setting(
    connection: &nodh_index::Connection,
    key: &str,
    flow_id: i64,
    destination_location_id: i64,
) -> Result<AdvancedSettingValue, AppError> {
    let read = |location_id: Option<i64>, flow_id: Option<i64>| {
        nodh_index::store::settings::get(connection, location_id, flow_id, key)
            .map_err(|error| {
                AppError::failed("nodh could not read an advanced backup setting.", &error)
            })?
            .map(|raw| parse_advanced_value(key, &raw))
            .transpose()
    };

    let flow_override = read(None, Some(flow_id))?;
    let location_override = read(Some(destination_location_id), None)?;
    let global_value = read(None, None)?;

    let (effective, effective_source) = if let Some(value) = flow_override.clone() {
        (Some(value), "flow")
    } else if let Some(value) = location_override.clone() {
        (Some(value), "location")
    } else if let Some(value) = global_value.clone() {
        (Some(value), "global")
    } else if let Some(default) = advanced_key_default(key) {
        (Some(default.to_owned()), "default")
    } else {
        (None, "none")
    };

    Ok(AdvancedSettingValue {
        flow_override,
        location_override,
        global_value,
        effective,
        effective_source: effective_source.to_owned(),
    })
}

/// Reads all five advanced backup flags at Flow, destination-Location, and global
/// scope, plus each one's effective value — mirrors `get_prune_days_settings`, bundled
/// across all five keys in one round trip.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_advanced_backup_settings(
    input: GetAdvancedBackupSettingsRequest,
) -> Result<AdvancedBackupSettings, AppError> {
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    let destination_location_id = detail.flow.dst_id;

    Ok(AdvancedBackupSettings {
        writers: read_advanced_setting(
            &connection,
            nodh_core::settings::KEY_WRITERS,
            input.flow_id,
            destination_location_id,
        )?,
        files_cache: read_advanced_setting(
            &connection,
            nodh_core::settings::KEY_FILES_CACHE,
            input.flow_id,
            destination_location_id,
        )?,
        ignore_inode: read_advanced_setting(
            &connection,
            nodh_core::settings::KEY_IGNORE_INODE,
            input.flow_id,
            destination_location_id,
        )?,
        clone_files: read_advanced_setting(
            &connection,
            nodh_core::settings::KEY_CLONE_FILES,
            input.flow_id,
            destination_location_id,
        )?,
        durability: read_advanced_setting(
            &connection,
            nodh_core::settings::KEY_DURABILITY,
            input.flow_id,
            destination_location_id,
        )?,
    })
}

/// Reads the raw advanced backup flag overrides set directly on one Location,
/// independent of any Flow — used by the Locations page, which has no single Flow in
/// view.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn get_location_advanced_backup_overrides(
    input: GetLocationAdvancedBackupOverridesRequest,
) -> Result<AdvancedBackupOverrides, AppError> {
    let connection = catalog_connection()?;
    let read = |key: &str| {
        nodh_index::store::settings::get(&connection, Some(input.location_id), None, key)
            .map_err(|error| {
                AppError::failed("nodh could not read an advanced backup setting.", &error)
            })?
            .map(|raw| parse_advanced_value(key, &raw))
            .transpose()
    };

    Ok(AdvancedBackupOverrides {
        writers: read(nodh_core::settings::KEY_WRITERS)?,
        files_cache: read(nodh_core::settings::KEY_FILES_CACHE)?,
        ignore_inode: read(nodh_core::settings::KEY_IGNORE_INODE)?,
        clone_files: read(nodh_core::settings::KEY_CLONE_FILES)?,
        durability: read(nodh_core::settings::KEY_DURABILITY)?,
    })
}

/// Reads the raw global advanced backup flag defaults, with no Flow or Location in
/// view — used by the Settings page's Advanced tab.
#[tauri::command]
pub fn get_global_advanced_backup_overrides() -> Result<AdvancedBackupOverrides, AppError> {
    let connection = catalog_connection()?;
    let read = |key: &str| {
        nodh_index::store::settings::get(&connection, None, None, key)
            .map_err(|error| {
                AppError::failed("nodh could not read an advanced backup setting.", &error)
            })?
            .map(|raw| parse_advanced_value(key, &raw))
            .transpose()
    };

    Ok(AdvancedBackupOverrides {
        writers: read(nodh_core::settings::KEY_WRITERS)?,
        files_cache: read(nodh_core::settings::KEY_FILES_CACHE)?,
        ignore_inode: read(nodh_core::settings::KEY_IGNORE_INODE)?,
        clone_files: read(nodh_core::settings::KEY_CLONE_FILES)?,
        durability: read(nodh_core::settings::KEY_DURABILITY)?,
    })
}

/// Sets one advanced backup flag at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_advanced_backup_setting(input: SetAdvancedBackupSettingRequest) -> Result<(), AppError> {
    let canonical = parse_advanced_value(&input.key, &input.value)?;
    let (location_id, flow_id) = resolve_advanced_backup_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::set(&connection, location_id, flow_id, &input.key, &canonical)
        .map_err(|error| {
            AppError::failed("nodh could not save the advanced backup setting.", &error)
        })
}

/// Clears one advanced backup flag override at Global, Flow, or Location scope.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn unset_advanced_backup_setting(
    input: UnsetAdvancedBackupSettingRequest,
) -> Result<(), AppError> {
    if !ADVANCED_BACKUP_KEYS.contains(&input.key.as_str()) {
        return Err(AppError::Catalog {
            message: format!("Unknown advanced backup setting {:?}.", input.key),
            details: None,
        });
    }
    let (location_id, flow_id) = resolve_advanced_backup_scope(&input.scope, input.id)?;

    let connection = catalog_connection()?;
    nodh_index::store::settings::unset(&connection, location_id, flow_id, &input.key).map_err(
        |error| AppError::failed("nodh could not clear the advanced backup setting.", &error),
    )
}

/// Returns plugged-in destination drive matches without starting a backup.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value, clippy::too_many_lines)]
pub fn preview_auto_backup(
    state: tauri::State<'_, AppState>,
) -> Result<AutoBackupPreview, AppError> {
    let connection = catalog_connection()?;
    let reports = nodh_engine::devices::list(&connection, volumes_dir_override().as_deref())
        .map_err(|error| AppError::Catalog {
            message: desktop_message(&error),
            details: Some(error.to_string()),
        })?;
    let targets = nodh_engine::devices::targets_for(&connection, &reports).map_err(|error| {
        AppError::failed(
            "nodh could not match plugged-in drives to saved Flows.",
            &error,
        )
    })?;
    let flow_details = nodh_engine::flows::list(&connection).map_err(map_location_error)?;
    let flow_by_name: HashMap<String, nodh_engine::flows::FlowDetail> = flow_details
        .iter()
        .cloned()
        .map(|detail| (detail.flow.name.clone(), detail))
        .collect();
    let target_names: HashSet<String> = targets
        .iter()
        .map(|target| target.flow_name.clone())
        .collect();

    let mut runnable = Vec::new();
    let mut skipped = Vec::new();

    for report in &reports {
        match (&report.marker, &report.registered) {
            (Marker::Unreadable(reason), _) => skipped.push(auto_skip(
                report.mount_path.display().to_string(),
                format!("nodh found a Location marker but could not read it: {reason}"),
                Some(report.mount_path.display().to_string()),
            )),
            (Marker::Present(_), None) => skipped.push(auto_skip(
                report.mount_path.display().to_string(),
                "This drive belongs to nodh, but it is not registered in this catalog.",
                Some(report.mount_path.display().to_string()),
            )),
            (Marker::Absent, _) | (Marker::Present(_), Some(_)) => {}
        }
    }

    for target in targets {
        let Some(detail) = flow_by_name.get(&target.flow_name) else {
            skipped.push(auto_skip(
                target.flow_name,
                "This Flow was matched by the device scan but is no longer in the catalog.",
                Some(target.mount_path.display().to_string()),
            ));
            continue;
        };

        if state.is_operation_active(&format!("backup-flow-{}", detail.id))
            || state.is_operation_active(AUTO_BACKUP_OPERATION_ID)
        {
            skipped.push(auto_skip(
                detail.flow.name.clone(),
                "This Flow is already running.",
                Some(target.mount_path.display().to_string()),
            ));
            continue;
        }

        let summary = summarize_flow(&connection, detail.clone())?;
        let mut warnings = Vec::new();
        if target.volume_id_mismatch {
            warnings.push(
                "The mounted drive identifier does not match the identifier recorded for this Location."
                    .to_owned(),
            );
        }

        runnable.push(AutoBackupTarget {
            flow_id: summary.id,
            flow_name: summary.name,
            source_name: summary.source.name,
            destination_name: summary.destination.name,
            destination_type: summary.destination.location_type,
            destination_target: summary.destination.target,
            mount_path: target.mount_path.display().to_string(),
            volume_id_mismatch: target.volume_id_mismatch,
            warnings,
        });
    }

    for detail in flow_details {
        if target_names.contains(&detail.flow.name) {
            continue;
        }
        if detail.dst.kind == nodh_core::LocationKind::Local
            && Current::is_volume_path(&detail.dst.path)
            && !detail.dst.path.exists()
        {
            skipped.push(auto_skip(
                detail.flow.name,
                "Destination drive is not connected.",
                Some(detail.dst.path.display().to_string()),
            ));
        }
    }

    Ok(AutoBackupPreview {
        mounted_devices: reports.len().try_into().unwrap_or(u64::MAX),
        runnable_flows: runnable.len().try_into().unwrap_or(u64::MAX),
        targets: runnable,
        skipped,
    })
}

/// Runs every Flow whose destination is currently matched to a plugged-in drive.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value, clippy::too_many_lines)]
pub fn run_auto_backup(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<AutoBackupResult, AppError> {
    let connection = catalog_connection()?;
    let operation_id = AUTO_BACKUP_OPERATION_ID.to_owned();
    let cancel = state
        .start_cancellable_operation(operation_id.clone())
        .map_err(AppError::Internal)?;

    let outcome = (|| -> Result<AutoBackupResult, AppError> {
        let reports = nodh_engine::devices::list(&connection, volumes_dir_override().as_deref())
            .map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })?;
        let targets =
            nodh_engine::devices::targets_for(&connection, &reports).map_err(|error| {
                AppError::failed(
                    "nodh could not match plugged-in drives to saved Flows.",
                    &error,
                )
            })?;
        let flow_details = nodh_engine::flows::list(&connection).map_err(map_location_error)?;
        let flow_by_name: HashMap<String, nodh_engine::flows::FlowDetail> = flow_details
            .into_iter()
            .map(|detail| (detail.flow.name.clone(), detail))
            .collect();

        let mut results = Vec::new();
        let mut attempted = 0_u64;
        let mut succeeded = 0_u64;
        let mut skipped = 0_u64;
        let mut failed = 0_u64;

        for target in targets {
            if cancel.is_requested() {
                skipped += 1;
                results.push(auto_error_result(
                    0,
                    target.flow_name,
                    "skipped",
                    "Skipped because the batch was stopped.".to_owned(),
                    Vec::new(),
                ));
                continue;
            }

            let Some(detail) = flow_by_name.get(&target.flow_name) else {
                skipped += 1;
                results.push(auto_error_result(
                    0,
                    target.flow_name,
                    "skipped",
                    "Skipped because the Flow is no longer in the catalog.".to_owned(),
                    Vec::new(),
                ));
                continue;
            };

            attempted += 1;
            let flow_name = detail.flow.name.clone();
            let mut observer = BackupObserver::new(app.clone(), operation_id.clone(), detail.id);
            let options = match resolve_advanced_backup_options(
                &connection,
                detail.id,
                detail.flow.dst_id,
                false,
            ) {
                Ok(options) => options,
                Err(error) => {
                    failed += 1;
                    results.push(auto_error_result(
                        detail.id,
                        flow_name,
                        "failed",
                        error.to_string(),
                        Vec::new(),
                    ));
                    continue;
                }
            };

            match nodh_engine::backup::run(
                &connection,
                &flow_name,
                &options,
                &cancel,
                &mut observer,
            ) {
                Ok(summary) => {
                    let (_, failed_paths, warnings) = observer.into_parts();
                    let result = backup_success_result(
                        operation_id.clone(),
                        detail.id,
                        &summary,
                        failed_paths,
                        warnings,
                    );
                    if result.status == "complete" || result.status == "no_changes" {
                        succeeded += 1;
                    } else {
                        failed += 1;
                    }
                    results.push(auto_flow_result(result));
                }
                Err(NodhError::FlowBusy { .. }) => {
                    skipped += 1;
                    results.push(auto_error_result(
                        detail.id,
                        flow_name,
                        "skipped",
                        "Skipped because this Flow is already running.".to_owned(),
                        Vec::new(),
                    ));
                }
                Err(error) => {
                    failed += 1;
                    let (summary, failed_paths, warnings) = observer.into_parts();
                    let result = backup_failure_result(
                        operation_id.clone(),
                        detail.id,
                        flow_name,
                        &error,
                        summary,
                        failed_paths,
                        warnings,
                    );
                    results.push(auto_flow_result(result));
                }
            }
        }

        let status = if attempted == 0 && skipped > 0 {
            "skipped"
        } else if failed == 0 {
            "success"
        } else if succeeded > 0 || skipped > 0 {
            "partial_success"
        } else {
            "failed"
        };
        let message = match status {
            "success" => format!("Backed up {succeeded} plugged-in Flow(s)."),
            "partial_success" => format!(
                "Backed up {succeeded} Flow(s), with {failed} failed and {skipped} skipped."
            ),
            "skipped" => "No plugged-in Flow could be backed up.".to_owned(),
            _ => format!("{failed} plugged-in Flow backup(s) failed."),
        };

        Ok(AutoBackupResult {
            operation_id,
            status: status.to_owned(),
            message,
            attempted,
            succeeded,
            skipped,
            failed,
            flows: results,
        })
    })();

    state.finish_operation(AUTO_BACKUP_OPERATION_ID);

    match &outcome {
        Ok(result) => {
            let notification_outcome = match result.status.as_str() {
                "success" | "skipped" => OperationOutcome::Success,
                "partial_success" => OperationOutcome::PartialFailure,
                _ => OperationOutcome::Failure,
            };
            lifecycle::notify_if_needed(&app, notification_outcome).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
        Err(_) => {
            lifecycle::notify_if_needed(&app, OperationOutcome::Failure).map_err(|error| {
                AppError::Internal(format!("could not show operation notification: {error}"))
            })?;
        }
    }

    outcome
}

/// Previews the next Flow backup without writing files or creating history.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn check_changes(
    _state: tauri::State<'_, AppState>,
    input: CheckChangesRequest,
) -> Result<CheckChangesPreview, AppError> {
    let connection = catalog_connection()?;
    let flow = flow_detail_by_id(&connection, input.flow_id)?;
    let flow_name = flow.flow.name.clone();
    let destination_available = location_reachability(&flow.dst) == "reachable";
    let mut observer = PreviewObserver::default();
    let cancel = nodh_core::Cancel::new();
    let options =
        resolve_advanced_backup_options(&connection, input.flow_id, flow.flow.dst_id, true)?;

    let summary =
        nodh_engine::backup::run(&connection, &flow_name, &options, &cancel, &mut observer)
            .map_err(|error| AppError::Catalog {
                message: desktop_message(&error),
                details: Some(error.to_string()),
            })?;
    let (groups, warnings, failed) = observer.into_groups();

    Ok(CheckChangesPreview {
        flow_id: input.flow_id,
        flow_name,
        destination_available,
        limited_reason: (!destination_available).then(|| {
            format!(
                "Destination {} is not reachable. This preview is based on the catalog and source scan; exact destination-side repair checks may be limited.",
                flow.dst.name
            )
        }),
        files_to_copy: summary.files_copied + summary.symlinks + summary.dirs + summary.hardlinks,
        bytes_to_copy: summary.bytes_copied,
        metadata_only: summary.meta_only,
        gone_from_source: summary.deleted,
        unchanged: summary.skipped,
        failed,
        groups,
        warnings,
    })
}

/// Requests that a running operation stop after the current file.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn request_stop_operation(
    state: tauri::State<'_, AppState>,
    input: StopOperationRequest,
) -> Result<LifecycleState, AppError> {
    if !state.request_stop_for_operation(&input.operation_id) {
        return Err(AppError::Catalog {
            message: "That backup is no longer running.".to_owned(),
            details: None,
        });
    }

    Ok(LifecycleState {
        active_operations: state.has_active_operations(),
        stop_requested: state.should_stop_after_current_file(),
    })
}

/// Allows the next close request after the frontend confirmation dialog is accepted.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn confirm_close(
    state: tauri::State<'_, AppState>,
    window: tauri::Window,
) -> Result<(), AppError> {
    state.request_stop();
    state.allow_next_close();
    window
        .close()
        .map_err(|error| AppError::Internal(format!("could not close window: {error}")))
}

/// Returns startup data used by the frontend bridge health check.
#[tauri::command]
pub fn get_app_bootstrap(_state: tauri::State<'_, AppState>) -> AppBootstrap {
    AppBootstrap {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        backend_ready: true,
        catalog: catalog::state(),
    }
}

/// Returns the current catalog state. Never creates the database, but upgrades one an
/// older nodh created.
#[tauri::command]
pub fn get_catalog_state(_state: tauri::State<'_, AppState>) -> crate::dto::CatalogState {
    catalog::state()
}

/// Creates or upgrades the local catalog and returns its ready state.
#[tauri::command]
pub fn initialize_catalog(
    _state: tauri::State<'_, AppState>,
) -> Result<crate::dto::CatalogState, AppError> {
    catalog::initialize()
}

/// Returns saved locations without changing the catalog or probing targets.
#[tauri::command]
pub fn list_locations(
    _state: tauri::State<'_, AppState>,
) -> Result<Vec<LocationSummary>, AppError> {
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(Vec::new());
    }

    let connection = catalog_connection()?;
    let rows = nodh_index::store::locations::list(&connection)
        .map_err(|error| AppError::failed("nodh could not read saved locations.", &error))?;

    rows.into_iter()
        .map(|row| summarize_location(&connection, row))
        .collect()
}

/// Returns saved Flows and their current endpoint reachability.
#[tauri::command]
pub fn list_flows(_state: tauri::State<'_, AppState>) -> Result<Vec<FlowSummary>, AppError> {
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let connection = catalog_connection()?;
    nodh_engine::flows::list(&connection)
        .map_err(map_location_error)?
        .into_iter()
        .map(|detail| summarize_flow(&connection, detail))
        .collect()
}

/// Re-measures one Location's capabilities, for example after a drive is reformatted.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn probe_location(input: LocationIdRequest) -> Result<LocationSummary, AppError> {
    let connection = catalog_connection()?;
    let row = nodh_index::store::locations::require_by_id(&connection, input.location_id)
        .map_err(map_location_error)?;
    let row = nodh_engine::locations::reprobe(&connection, &row.location.name)
        .map_err(map_location_error)?;
    if row.location.kind == nodh_core::LocationKind::Local
        && Current::is_volume_path(&row.location.path)
    {
        measure_and_save_space(&connection, row.id, &row.location.path)?;
    }
    summarize_location(&connection, row)
}

/// Removes one Location from the catalog. The files at its path are not touched.
///
/// The engine refuses while a Flow still uses the Location and names that Flow.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn forget_location(input: LocationIdRequest) -> Result<(), AppError> {
    let connection = catalog_connection()?;
    let row = nodh_index::store::locations::require_by_id(&connection, input.location_id)
        .map_err(map_location_error)?;
    nodh_engine::locations::remove(&connection, &row.location.name).map_err(map_location_error)?;
    Ok(())
}

/// Removes one Flow and its catalog history. Destination files stay in place.
///
/// Refuses while any operation runs, so a backup never loses its Flow row mid-run.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn forget_flow(
    state: tauri::State<'_, AppState>,
    input: ForgetFlowRequest,
) -> Result<(), AppError> {
    if state.has_active_operations() {
        return Err(AppError::Catalog {
            message: "Wait for the running operation to finish before you forget a Flow."
                .to_owned(),
            details: None,
        });
    }
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    nodh_engine::flows::remove(&connection, &detail.flow.name).map_err(map_location_error)?;
    Ok(())
}

/// Renames one Location. Only the catalog changes; nothing on the drive is written.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn update_location(input: UpdateLocationRequest) -> Result<LocationSummary, AppError> {
    let connection = catalog_connection()?;
    let row = nodh_index::store::locations::require_by_id(&connection, input.location_id)
        .map_err(map_location_error)?;
    let request = nodh_engine::locations::EditRequest {
        name: Some(input.name),
    };
    let row = nodh_engine::locations::edit(&connection, &row.location.name, &request)
        .map_err(map_location_error)?;
    summarize_location(&connection, row)
}

/// Renames one Flow or replaces its exclude patterns.
///
/// Allowed while a backup runs: the run loaded the Flow before it started, keys its
/// lock on the uuid, and reads the new excludes only on its next start.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn update_flow(input: UpdateFlowRequest) -> Result<FlowSummary, AppError> {
    let connection = catalog_connection()?;
    let detail = flow_detail_by_id(&connection, input.flow_id)?;
    let request = nodh_engine::flows::EditRequest {
        name: input.name,
        excludes: input.excludes,
    };
    let detail = nodh_engine::flows::edit(&connection, &detail.flow.name, &request)
        .map_err(map_location_error)?;
    summarize_flow(&connection, detail)
}

/// Checks a Location name while the user types it. Writes nothing.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn check_location_name(input: CheckNameRequest) -> Result<(), AppError> {
    let connection = catalog_connection()?;
    nodh_engine::locations::check_name(&connection, &input.name, input.except_id)
        .map_err(map_location_error)
}

/// Checks a Flow name while the user types it. Writes nothing.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn check_flow_name(input: CheckNameRequest) -> Result<(), AppError> {
    let connection = catalog_connection()?;
    nodh_engine::flows::check_name(&connection, &input.name, input.except_id)
        .map_err(map_location_error)
}

/// Returns recent operation history for one Flow.
#[tauri::command]
pub fn list_flow_runs(
    _state: tauri::State<'_, AppState>,
    input: ListFlowRunsRequest,
) -> Result<Vec<FlowRunSummary>, AppError> {
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let connection = catalog_connection()?;
    nodh_index::store::runs::history(&connection, input.flow_id, FLOW_RUN_HISTORY_LIMIT)
        .map_err(|error| AppError::failed("nodh could not read Flow history.", &error))?
        .into_iter()
        .map(flow_run_summary)
        .collect()
}

/// Returns the operations of every Flow from the last `days` days, newest first, for
/// the Dashboard activity chart and recent list.
#[tauri::command]
pub fn list_recent_runs(
    _state: tauri::State<'_, AppState>,
    input: ListRecentRunsRequest,
) -> Result<Vec<FlowRunSummary>, AppError> {
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let days = u64::from(input.days.min(RECENT_RUNS_MAX_DAYS));
    let since =
        nodh_core::time::format_rfc3339(nodh_core::time::now_secs().saturating_sub(days * 86_400));
    let connection = catalog_connection()?;
    nodh_index::store::runs::across_flows(
        &connection,
        &since,
        i64::from(input.min_count),
        RECENT_RUNS_MAX,
    )
    .map_err(|error| AppError::failed("nodh could not read the backup history.", &error))?
    .into_iter()
    .map(flow_run_summary)
    .collect()
}

/// Returns file totals across the whole catalog for the Dashboard.
///
/// The totals take one pass over every file, so they are cached until a run starts or
/// finishes or a Flow is added or removed. Async, so the pass does not block the UI.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn get_catalog_stats(
    state: tauri::State<'_, AppState>,
) -> Result<CatalogStatsSummary, AppError> {
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(nodh_engine::stats::CatalogStats::default().into());
    }
    let connection = catalog_connection()?;
    Ok(cached_catalog_stats(&state, &connection)?.into())
}

/// The catalog stats, from the cache when no run or Flow changed them since.
fn cached_catalog_stats(
    state: &AppState,
    connection: &nodh_index::Connection,
) -> Result<nodh_engine::stats::CatalogStats, AppError> {
    let read_failed = |error: nodh_core::NodhError| {
        AppError::failed("nodh could not read the backup totals.", &error)
    };
    let marker = nodh_engine::stats::change_marker(connection).map_err(read_failed)?;
    if let Some(cached) = state.cached_catalog_stats(&marker) {
        return Ok(cached);
    }
    let totals = nodh_engine::stats::catalog_stats(connection).map_err(read_failed)?;
    state.cache_catalog_stats(marker, totals.clone());
    Ok(totals)
}

/// Measures a connected drive and saves the reading, so it can be shown while the drive
/// is unplugged. Returns `None` when the drive is not connected or cannot be measured.
fn measure_and_save_space(
    connection: &nodh_index::Connection,
    location_id: i64,
    path: &Path,
) -> Result<Option<nodh_index::store::locations::SavedSpace>, AppError> {
    if !path.exists() {
        return Ok(None);
    }
    let Some(space) = Current::disk_space(path) else {
        return Ok(None);
    };
    let measured_at = nodh_core::time::now_rfc3339();
    nodh_index::store::locations::record_space(
        connection,
        location_id,
        space.capacity,
        space.free,
        &measured_at,
    )
    .map_err(|error| AppError::failed("nodh could not save the drive space.", &error))?;
    Ok(Some(nodh_index::store::locations::SavedSpace {
        total: space.capacity,
        free: space.free,
        seen_at: measured_at,
    }))
}

/// Returns size and free space of every external drive Location, sources included.
///
/// A connected drive is measured now and the reading saved. An unplugged one shows its
/// last saved reading. S3 has no fixed size and a folder on the computer's own disk is
/// the computer's disk, so neither is listed.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn get_drive_space(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<DriveSpaceSummary>, AppError> {
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let connection = catalog_connection()?;
    let locations = nodh_index::store::locations::list(&connection)
        .map_err(|error| AppError::failed("nodh could not read saved locations.", &error))?;
    let flows = nodh_engine::flows::list(&connection).map_err(map_location_error)?;
    let totals = cached_catalog_stats(&state, &connection)?;
    let kept_bytes = |flow_id: i64| {
        totals
            .flows
            .iter()
            .find(|flow| flow.flow_id == flow_id)
            .map_or(0, |flow| {
                flow.verified.bytes + flow.copied.bytes + flow.deleted_from_source.bytes
            })
    };

    // Two Locations can be folders on one drive. They share one reading and one bar.
    let mut drives: Vec<DriveSpaceSummary> = Vec::new();
    for row in locations {
        let location = &row.location;
        if location.kind != nodh_core::LocationKind::Local {
            continue;
        }
        let Some(root) = Current::volume_root(&location.path) else {
            continue;
        };
        let live = measure_and_save_space(&connection, row.id, &location.path)?;
        let space =
            match live {
                Some(space) => Some(space),
                None => nodh_index::store::locations::saved_space(&connection, row.id).map_err(
                    |error| AppError::failed("nodh could not read the saved drive space.", &error),
                )?,
            };
        let usage = flows
            .iter()
            .filter(|detail| detail.flow.dst_id == row.id)
            .map(|detail| DriveFlowUsage {
                flow_id: detail.id,
                bytes: kept_bytes(detail.id),
            });

        let key = root.to_string_lossy().into_owned();
        let index = drives
            .iter()
            .position(|drive| drive.key == key)
            .unwrap_or_else(|| {
                drives.push(DriveSpaceSummary {
                    name: root
                        .file_name()
                        .map_or_else(|| key.clone(), |name| name.to_string_lossy().into_owned()),
                    key,
                    location_ids: Vec::new(),
                    connected: false,
                    total: None,
                    free: None,
                    measured_at: None,
                    flows: Vec::new(),
                });
                drives.len() - 1
            });
        let drive = &mut drives[index];
        drive.location_ids.push(row.id);
        drive.connected |= location.path.exists();
        drive.flows.extend(usage);
        // The newest reading wins, and a live one is the newest. RFC 3339 UTC strings
        // sort by time.
        if let Some(space) = space
            && drive
                .measured_at
                .as_ref()
                .is_none_or(|seen| space.seen_at > *seen)
        {
            drive.total = Some(space.total);
            drive.free = Some(space.free);
            drive.measured_at = Some(space.seen_at);
        }
    }
    Ok(drives)
}

/// Returns a capped read-only view of backed-up files for the Files route.
#[tauri::command(async)]
pub fn browse_files(
    _state: tauri::State<'_, AppState>,
    input: BrowseFilesRequest,
) -> Result<BrowseFilesResult, AppError> {
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(BrowseFilesResult {
            scope: "all_backups".to_owned(),
            flow_id: input.flow_id,
            prefix: None,
            query: normalize_optional_text(input.query),
            returned: 0,
            limit: bounded_browse_limit(input.limit),
            truncated: false,
            entries: Vec::new(),
        });
    }

    browse_files_in(&catalog_connection()?, input)
}

/// [`browse_files`] against an open catalog, so tests can run it on a fixture.
// One linear pipeline: parse the request, read the matches, then shape the entries.
// Splitting it would spread the filter rules over several functions.
#[allow(clippy::too_many_lines)]
fn browse_files_in(
    connection: &nodh_index::Connection,
    input: BrowseFilesRequest,
) -> Result<BrowseFilesResult, AppError> {
    let flows = nodh_engine::flows::list(connection).map_err(map_location_error)?;
    let flow_names: HashMap<i64, String> = flows
        .iter()
        .map(|detail| (detail.id, detail.flow.name.clone()))
        .collect();
    let flow_destinations: HashMap<i64, &nodh_engine::flows::FlowDetail> = flows
        .iter()
        .filter(|detail| matches!(detail.dst.kind, nodh_core::LocationKind::Local))
        .map(|detail| (detail.id, detail))
        .collect();
    if let Some(flow_id) = input.flow_id
        && !flow_names.contains_key(&flow_id)
    {
        return Err(AppError::Catalog {
            message: format!("No Flow with id {flow_id} is recorded in this backup."),
            details: None,
        });
    }

    let limit = bounded_browse_limit(input.limit);
    let query = normalize_optional_text(input.query);
    let query_lower = query.as_ref().map(|query| query.to_lowercase());
    let prefix = input
        .flow_id
        .and_then(|_| normalize_optional_text(input.prefix));
    let kind_filters = input
        .kinds
        .unwrap_or_default()
        .into_iter()
        .map(|value| parse_entry_kind(value.as_str()))
        .collect::<Result<Vec<_>, _>>()?;
    let state_filters = input
        .states
        .unwrap_or_default()
        .into_iter()
        .map(|value| parse_file_state(value.as_str()))
        .collect::<Result<HashSet<_>, _>>()?;
    let tag_filters = input
        .tags
        .unwrap_or_default()
        .into_iter()
        .filter_map(|tag| normalize_optional_text(Some(tag)))
        .collect::<Vec<_>>();
    let note_query = normalize_optional_text(input.note_query);
    let sort = parse_file_sort(input.sort.as_deref())?;
    let limit_usize = usize::try_from(limit).map_err(|error| AppError::Catalog {
        message: "nodh could not browse backed-up files. The number of rows to show must be \
                  zero or more."
            .to_owned(),
        details: Some(error.to_string()),
    })?;

    // The query also matches tags and notes, so those id sets are read before the rows.
    let query_matches = match query_lower.as_deref() {
        Some(query) => Some((
            nodh_index::store::tags::find_file_ids_containing(connection, query)
                .map_err(|error| AppError::failed("nodh could not search file tags.", &error))?,
            nodh_index::store::notes::find_file_ids_containing(connection, query)
                .map_err(|error| AppError::failed("nodh could not search file notes.", &error))?,
        )),
        None => None,
    };
    let tag_matches = if tag_filters.is_empty() {
        None
    } else {
        Some(
            nodh_index::store::tags::find_file_ids(connection, &tag_filters)
                .map_err(|error| AppError::failed("nodh could not filter file tags.", &error))?,
        )
    };
    let note_matches = match note_query.as_deref() {
        Some(note_query) => Some(
            nodh_index::store::notes::find_file_ids_containing(connection, note_query)
                .map_err(|error| AppError::failed("nodh could not filter file notes.", &error))?,
        ),
        None => None,
    };
    let prefix_path = prefix.as_ref().map(PathBuf::from);
    let keep = |row: &nodh_index::FileRow| {
        let matches_query = match (query_lower.as_deref(), &query_matches) {
            (Some(query), Some((tag_ids, note_ids))) => {
                path_contains_query(&row.rel_path, query)
                    || tag_ids.contains(&row.id)
                    || note_ids.contains(&row.id)
            }
            _ => true,
        };
        matches_query
            && prefix_path
                .as_ref()
                .is_none_or(|prefix| row.rel_path.starts_with(prefix))
            && (state_filters.is_empty() || state_filters.contains(&row.state))
            && tag_matches.as_ref().is_none_or(|ids| ids.contains(&row.id))
            && note_matches
                .as_ref()
                .is_none_or(|ids| ids.contains(&row.id))
    };

    // The filters above run while the rows stream past, and the read stops one row past
    // `limit` (that row only sets `truncated`). An earlier version read a fixed number of
    // rows and filtered them afterwards, so a search across every Flow missed any match
    // past that cap.
    let mut rows = Vec::new();
    nodh_index::store::files::find_each(
        connection,
        &nodh_index::store::files::FindFilter {
            flow_id: input.flow_id,
            kinds: kind_filters,
            min_size: input.min_size,
            max_size: input.max_size,
            sort,
            descending: input.descending.unwrap_or(false),
            limit: None,
        },
        &mut |row| {
            if keep(&row) {
                rows.push(row);
            }
            if rows.len() > limit_usize {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        },
    )
    .map_err(|error| AppError::failed("nodh could not browse backed-up files.", &error))?;

    let truncated = rows.len() > limit_usize;
    let folder_sizes = folder_total_sizes(connection, &rows)?;
    let visible_file_ids = rows
        .iter()
        .take(limit_usize)
        .map(|row| row.id)
        .collect::<Vec<_>>();
    let tags_by_file = nodh_index::store::tags::list_for_files(connection, &visible_file_ids)
        .map_err(|error| AppError::failed("nodh could not load file tags.", &error))?;
    let notes_by_file = nodh_index::store::notes::list_for_files(connection, &visible_file_ids)
        .map_err(|error| AppError::failed("nodh could not load file notes.", &error))?;
    let entries = rows
        .into_iter()
        .take(limit_usize)
        .map(|row| {
            browse_file_entry(
                &flow_names,
                &flow_destinations,
                &folder_sizes,
                &tags_by_file,
                &notes_by_file,
                row,
            )
        })
        .collect::<Vec<_>>();

    Ok(BrowseFilesResult {
        scope: input.flow_id.map_or("all_backups", |_| "flow").to_owned(),
        flow_id: input.flow_id,
        prefix,
        query,
        returned: entries.len(),
        limit,
        truncated,
        entries,
    })
}

/// Adds one keyword tag to a tracked file or directory.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn add_file_tag(input: FileTagRequest) -> Result<(), AppError> {
    let connection = catalog_connection()?;
    let _row = require_file_row(&connection, input.file_id)?;
    let tag = normalize_file_tag(&input.tag)?;
    nodh_index::store::tags::add(&connection, input.file_id, &tag)
        .map_err(|error| AppError::failed("nodh could not save that tag.", &error))
}

/// Removes one keyword tag from a tracked file or directory.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn remove_file_tag(input: FileTagRequest) -> Result<(), AppError> {
    let connection = catalog_connection()?;
    let _row = require_file_row(&connection, input.file_id)?;
    let tag = normalize_file_tag(&input.tag)?;
    nodh_index::store::tags::remove(&connection, input.file_id, &tag)
        .map_err(|error| AppError::failed("nodh could not remove that tag.", &error))
}

/// Sets or removes the note on a tracked file or directory.
#[tauri::command]
pub fn save_file_note(input: FileNoteRequest) -> Result<(), AppError> {
    let connection = catalog_connection()?;
    let _row = require_file_row(&connection, input.file_id)?;
    let body = input.body.unwrap_or_default();
    let trimmed = body.trim();

    if trimmed.is_empty() {
        match nodh_index::store::notes::unset(&connection, input.file_id) {
            Ok(()) | Err(NodhError::NotFound { .. }) => Ok(()),
            Err(error) => Err(AppError::failed("nodh could not remove that note.", &error)),
        }
    } else {
        nodh_index::store::notes::set(&connection, input.file_id, trimmed)
            .map_err(|error| AppError::failed("nodh could not save that note.", &error))
    }
}

/// The path of a tracked entry's copy on a local destination that is connected now.
fn reachable_destination_path(
    detail: &nodh_engine::flows::FlowDetail,
    rel_path: &Path,
    action: &str,
) -> Result<PathBuf, AppError> {
    if !matches!(detail.dst.kind, nodh_core::LocationKind::Local) {
        return Err(AppError::Catalog {
            message: format!("{action} is only available for local destination Locations."),
            details: None,
        });
    }

    let destination_path = detail.dest_path(rel_path);
    if !destination_path.exists() {
        return Err(AppError::Catalog {
            message: format!(
                "{} can't be reached. Connect the drive that holds it, then try again.",
                destination_path.display()
            ),
            details: Some(destination_path.display().to_string()),
        });
    }

    Ok(destination_path)
}

/// Reveals a tracked file or directory in its local destination when available.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn reveal_file_in_destination(input: RevealFileRequest) -> Result<(), AppError> {
    let connection = catalog_connection()?;
    let row = require_file_row(&connection, input.file_id)?;
    let detail = flow_detail_by_id(&connection, row.flow_id)?;
    reveal_path(&reachable_destination_path(
        &detail,
        &row.rel_path,
        "Reveal",
    )?)
}

/// Where Open reads a tracked file: the original on this computer when it is still
/// there, else the backup copy when its drive is connected. The original comes first,
/// so an app that saves on open changes the user's file and not the checked backup.
fn path_to_open(
    detail: &nodh_engine::flows::FlowDetail,
    rel_path: &Path,
) -> Result<PathBuf, AppError> {
    if matches!(detail.src.kind, nodh_core::LocationKind::Local) {
        let source_path = detail.src.path.join(rel_path);
        if source_path.is_file() {
            return Ok(source_path);
        }
    }
    reachable_destination_path(detail, rel_path, "Open").map_err(|_| AppError::Catalog {
        message: "The original file is not on this computer, and its backup drive is not \
                  connected. Connect the backup drive, then try again."
            .to_owned(),
        details: None,
    })
}

/// Opens a tracked file in the app the OS uses for its type: the original if it is on
/// this computer, else the backup copy.
///
/// A file no app is set to open, such as `.DS_Store`, makes the OS opener fail. Then
/// nodh shows the file in the file manager instead, and says so, rather than report a
/// bare exit code.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn open_file_in_destination(input: RevealFileRequest) -> Result<OpenFileOutcome, AppError> {
    let connection = catalog_connection()?;
    let row = require_file_row(&connection, input.file_id)?;
    let detail = flow_detail_by_id(&connection, row.flow_id)?;
    let path = path_to_open(&detail, &row.rel_path)?;
    match Current::open_with_default_app(&path) {
        Ok(()) => return Ok(OpenFileOutcome::Opened),
        Err(error) => crate::logger::warn(&format!(
            "no app opened {}, showing it in the file manager: {error}",
            path.display()
        )),
    }
    reveal_path(&path)?;
    Ok(OpenFileOutcome::Revealed)
}

fn flow_run_summary(run: nodh_index::Run) -> Result<FlowRunSummary, AppError> {
    let summary = run
        .summary_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| AppError::Catalog {
            message: format!(
                "nodh could not read Flow history. A saved run summary is damaged: {error}."
            ),
            details: Some(format!("invalid run summary JSON: {error}")),
        })?;

    Ok(FlowRunSummary {
        id: run.id,
        flow_id: run.flow_id,
        kind: run.kind,
        status: run.status,
        started_at: run.started_at,
        finished_at: run.finished_at,
        host: run.host,
        files: run.files_copied,
        bytes: run.bytes_copied,
        summary,
    })
}

/// Saves a Flow after validating its source and destination pairing.
#[tauri::command]
pub fn add_flow(
    _state: tauri::State<'_, AppState>,
    name: Option<String>,
    source: String,
    destination: String,
    prefix: Option<String>,
    excludes: Vec<String>,
) -> Result<FlowSummary, AppError> {
    let connection = catalog_connection()?;
    let request = nodh_engine::flows::AddRequest {
        from: source,
        to: destination,
        name,
        prefix: prefix.map(PathBuf::from),
        excludes,
    };
    let detail = nodh_engine::flows::add(&connection, &request).map_err(map_location_error)?;
    summarize_flow(&connection, detail)
}

/// Probes a selected folder before it can be saved as a Location.
#[tauri::command(async)]
pub fn preview_local_location(
    _state: tauri::State<'_, AppState>,
    path: String,
    name: Option<String>,
) -> Result<crate::dto::LocalLocationPreview, AppError> {
    let request = nodh_engine::locations::AddRequest {
        path: PathBuf::from(path),
        name: name.filter(|value| !value.trim().is_empty()),
        kind: nodh_core::LocationKind::Local,
        s3: None,
    };
    let row = nodh_engine::locations::preview(&request).map_err(map_location_error)?;
    Ok(crate::dto::LocalLocationPreview {
        path: row.location.path.display().to_string(),
        name: row.location.name,
        capability_summary: capability_summary(&row.location.caps),
        capability_report: row.location.caps.report(Current::NATIVE_FS),
        probed_at: row.location.probed_at,
    })
}

/// Saves a previously selected and probed local folder to the catalog.
#[tauri::command(async)]
pub fn add_local_location(
    _state: tauri::State<'_, AppState>,
    path: String,
    name: Option<String>,
) -> Result<LocationSummary, AppError> {
    let connection = catalog_connection()?;
    let request = nodh_engine::locations::AddRequest {
        path: PathBuf::from(path),
        name: name.filter(|value| !value.trim().is_empty()),
        kind: nodh_core::LocationKind::Local,
        s3: None,
    };
    let row = nodh_engine::locations::add(&connection, &request).map_err(map_location_error)?;
    summarize_location(&connection, row)
}

fn trimmed(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Splits what the form sent into the bucket's config, the typed name and the typed keys.
fn s3_input(
    input: S3LocationRequest,
) -> Result<(nodh_core::S3Config, Option<String>, Option<Keys>), AppError> {
    let mut config = nodh_core::S3Config {
        bucket: input.bucket.trim().to_owned(),
        endpoint: trimmed(input.endpoint),
        region: trimmed(input.region),
        path_style: input.path_style,
        // `s3_keys` picks the name for new keys.
        credential_env: String::new(),
    };
    config.trim_endpoint();
    if let Some(id) = input.keys_from {
        let connection = catalog_connection()?;
        config.credential_env = s3_keys::prefix_of(&connection, &location_name(&connection, id)?)
            .map_err(map_location_error)?;
        return Ok((config, input.name, None));
    }
    let keys = input.keys.as_ref().map(typed_keys).transpose()?;
    Ok((config, input.name, keys))
}

fn typed_keys(input: &S3KeysInput) -> Result<Keys, AppError> {
    Keys::new(
        &input.access_key_id,
        &input.secret_access_key,
        input.session_token.as_deref(),
    )
    .map_err(map_location_error)
}

fn location_name(connection: &nodh_index::Connection, id: i64) -> Result<String, AppError> {
    nodh_index::store::locations::require_by_id(connection, id)
        .map(|row| row.location.name)
        .map_err(map_location_error)
}

/// The request that registers a bucket next to the `existing` Locations.
fn s3_request(
    existing: &[nodh_index::LocationRow],
    config: nodh_core::S3Config,
    name: Option<String>,
) -> nodh_engine::locations::AddRequest {
    nodh_engine::locations::AddRequest {
        path: s3_label(existing.iter().map(|row| &row.location), &config),
        name: name.filter(|value| !value.trim().is_empty()),
        kind: nodh_core::LocationKind::S3,
        s3: Some(config),
    }
}

/// The label a bucket is registered under, which the catalog keeps unique.
///
/// The bucket's name, unless another provider's bucket already has it: two providers can
/// both have a bucket called `backups`. The endpoint's host then goes in front. A bucket
/// that is registered already keeps its label, so that adding it again is refused.
fn s3_label<'a>(
    existing: impl Iterator<Item = &'a nodh_core::Location>,
    config: &'a nodh_core::S3Config,
) -> PathBuf {
    // Compared without the slash, which an older nodh kept in the catalog.
    let host =
        |s3: &'a nodh_core::S3Config| s3.endpoint.as_deref().map(|url| url.trim_end_matches('/'));
    let plain = PathBuf::from(&config.bucket);
    let mut taken = false;
    for location in existing {
        let same = location
            .s3
            .as_ref()
            .is_some_and(|s3| s3.bucket == config.bucket && host(s3) == host(config));
        if same {
            return location.path.clone();
        }
        taken |= location.path == plain;
    }
    if !taken {
        return plain;
    }
    let host = host(config).map_or("aws", |url| {
        url.split_once("://").map_or(url, |(_, rest)| rest)
    });
    PathBuf::from(host).join(plain)
}

/// Probes an S3-compatible Location before it can be saved.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn preview_s3_location(
    _state: tauri::State<'_, AppState>,
    input: S3LocationRequest,
) -> Result<crate::dto::LocalLocationPreview, AppError> {
    let (config, name, keys) = s3_input(input)?;
    let request = s3_request(&[], config, name);
    let row = match &keys {
        Some(keys) => s3_keys::preview_location(&request, keys),
        None => nodh_engine::locations::preview(&request),
    }
    .map_err(map_location_error)?;
    let writable = match &keys {
        Some(keys) => s3_keys::check_writable(&row.location, keys),
        None => nodh_engine::backend::check_writable(&row.location),
    };
    // Not an error: a bucket that only lists and reads is still a good source.
    let summary = match writable {
        Ok(()) => "nodh can read, write and delete files in this bucket.".to_owned(),
        Err(error) => {
            crate::logger::warn(&format!("the bucket refused a test write: {error}"));
            format!(
                "nodh can read this bucket but not write to it, so it can only be a source. {}",
                error.user_message()
            )
        }
    };
    Ok(crate::dto::LocalLocationPreview {
        path: row.location.path.display().to_string(),
        name: row.location.name,
        capability_summary: summary,
        capability_report: row.location.caps.report(Current::NATIVE_FS),
        probed_at: row.location.probed_at,
    })
}

/// Saves a previously selected and probed S3-compatible Location.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn add_s3_location(
    _state: tauri::State<'_, AppState>,
    input: S3LocationRequest,
) -> Result<LocationSummary, AppError> {
    let connection = catalog_connection()?;
    let (config, name, keys) = s3_input(input)?;
    let existing = nodh_engine::locations::list(&connection).map_err(map_location_error)?;
    let request = s3_request(&existing, config, name);
    let row = match &keys {
        Some(keys) => s3_keys::add_location(&connection, &request, keys),
        None => nodh_engine::locations::add(&connection, &request),
    }
    .map_err(map_location_error)?;
    summarize_location(&connection, row)
}

/// Lists every set of S3 keys in use and the Locations that use it. No key is sent.
#[tauri::command(async)]
pub fn list_s3_keys() -> Result<Vec<S3KeySetSummary>, AppError> {
    let connection = catalog_connection()?;
    let sets = s3_keys::list(&connection).map_err(map_location_error)?;
    Ok(sets.into_iter().map(summarize_key_set).collect())
}

fn summarize_key_set(set: s3_keys::KeySet) -> S3KeySetSummary {
    let (source, masked_id, problem) = match set.keys {
        Ok(Some(keys)) => {
            let source = match keys.source {
                KeySource::Environment => "environment",
                KeySource::File => "file",
            };
            (source, Some(keys.masked_id), None)
        }
        Ok(None) => ("missing", None, None),
        Err(error) => ("unusable", None, Some(desktop_message(&error))),
    };
    let (location_ids, location_names) = set
        .locations
        .into_iter()
        .map(|row| (row.id, row.location.name))
        .unzip();
    S3KeySetSummary {
        prefix: set.prefix,
        location_ids,
        location_names,
        source: source.to_owned(),
        masked_id,
        problem,
    }
}

/// Replaces the saved keys of one Location and of every Location that shares them, after
/// each bucket accepted the new ones. The old keys stay when one refuses.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn replace_s3_keys(input: ReplaceS3KeysRequest) -> Result<ReplaceS3KeysResult, AppError> {
    let connection = catalog_connection()?;
    let name = location_name(&connection, input.location_id)?;
    let keys = typed_keys(&input.keys)?;
    let prefix = s3_keys::prefix_of(&connection, &name).map_err(map_location_error)?;
    if credentials::set_in_env(&prefix) {
        // Saved keys would look replaced and never be used.
        return Err(map_location_error(NodhError::Validation {
            message: format!(
                "the keys come from the environment variables {prefix}_*. Change them there, \
                 or unset them and start nodh again"
            ),
        }));
    }
    let locations = s3_keys::replace(&connection, &name, &keys).map_err(map_location_error)?;
    let read_only = locations
        .iter()
        .filter(|location| {
            s3_keys::check_writable(location, &keys)
                .inspect_err(|error| {
                    crate::logger::warn(&format!("the bucket refused a test write: {error}"));
                })
                .is_err()
        })
        .map(|location| location.name.clone())
        .collect();
    Ok(ReplaceS3KeysResult {
        location_names: locations
            .into_iter()
            .map(|location| location.name)
            .collect(),
        read_only,
    })
}

/// Whole-number percent of `done` over `total`, capped at 100. An empty total counts
/// as finished, so a run with nothing to do shows 100 rather than nothing.
fn percent_of(done: u64, total: u64) -> u8 {
    done.saturating_mul(100)
        .checked_div(total)
        .map_or(100, |p| p.min(100).try_into().unwrap_or(100))
}

#[cfg(test)]
mod s3_location_tests {
    use super::{s3_input, s3_label, s3_reachability, summarize_key_set};
    use nodh_core::{Location, LocationKind, S3Config};
    use std::path::PathBuf;

    fn config(endpoint: Option<&str>) -> S3Config {
        S3Config {
            bucket: "backups".to_owned(),
            endpoint: endpoint.map(str::to_owned),
            region: None,
            path_style: false,
            credential_env: "NODH_S3_NEVER_SET".to_owned(),
        }
    }

    fn registered(path: &str, endpoint: Option<&str>) -> Location {
        Location {
            uuid: String::new(),
            name: path.to_owned(),
            kind: LocationKind::S3,
            path: PathBuf::from(path),
            volume_id: None,
            caps: nodh_core::LocationCaps::default(),
            s3: Some(config(endpoint)),
            probed_at: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn the_form_payload_is_read_with_the_names_the_ui_sends() {
        let input = serde_json::from_value(serde_json::json!({
            "bucket": " backups ",
            "endpoint": "",
            "region": "eu-central-1",
            "path_style": true,
            "name": "Cloud",
        }))
        .unwrap();
        let (config, name, keys) = s3_input(input).unwrap();
        assert!(keys.is_none());
        assert_eq!(config.bucket, "backups");
        assert_eq!(config.endpoint, None);
        assert_eq!(config.region.as_deref(), Some("eu-central-1"));
        assert!(config.path_style);
        assert_eq!(name.as_deref(), Some("Cloud"));
    }

    #[test]
    fn typed_keys_are_read_without_a_name_to_save_them_under_and_stay_hidden() {
        let input: crate::dto::S3LocationRequest = serde_json::from_value(serde_json::json!({
            "bucket": "backups",
            "endpoint": "https://acc.r2.cloudflarestorage.com/backups",
            "region": "auto",
            "path_style": false,
            "keys": { "access_key_id": "AKIA", "secret_access_key": "hush" },
        }))
        .unwrap();
        assert!(!format!("{input:?}").contains("hush"));
        let (config, _, keys) = s3_input(input).unwrap();
        assert!(keys.is_some());
        assert_eq!(config.credential_env, "");
        assert_eq!(
            config.endpoint.as_deref(),
            Some("https://acc.r2.cloudflarestorage.com")
        );
    }

    #[test]
    fn a_key_set_without_keys_is_missing_and_one_that_cannot_be_read_says_why() {
        let set = |keys| nodh_engine::s3_keys::KeySet {
            prefix: "NODH_S3_X".to_owned(),
            locations: Vec::new(),
            keys,
        };
        assert_eq!(summarize_key_set(set(Ok(None))).source, "missing");
        let broken = summarize_key_set(set(Err(nodh_core::NodhError::Validation {
            message: "line 3 is not NAME=value".to_owned(),
        })));
        assert_eq!(broken.source, "unusable");
        assert!(broken.problem.unwrap().contains("ine 3"));
    }

    #[test]
    fn a_bucket_is_labelled_with_its_name() {
        assert_eq!(s3_label([].iter(), &config(None)), PathBuf::from("backups"));
    }

    #[test]
    fn a_second_provider_can_have_a_bucket_of_the_same_name() {
        let existing = [registered("backups", Some("https://one.example"))];
        assert_eq!(
            s3_label(existing.iter(), &config(Some("https://two.example/"))),
            PathBuf::from("two.example").join("backups")
        );
    }

    #[test]
    fn the_same_bucket_gets_the_label_it_has_so_that_it_is_refused() {
        let existing = [registered("cloud", Some("https://one.example"))];
        assert_eq!(
            s3_label(existing.iter(), &config(Some("https://one.example"))),
            PathBuf::from("cloud")
        );
    }

    #[test]
    fn a_bucket_without_keys_needs_access() {
        assert_eq!(s3_reachability(Some(&config(None))), "needs_access");
    }
}

#[cfg(test)]
mod reachability_tests {
    use super::local_reachability;

    #[test]
    fn existing_folder_is_reachable() {
        let dir = std::env::temp_dir();
        assert_eq!(local_reachability(&dir, "folder"), "reachable");
    }

    #[test]
    fn missing_path_names_the_location_type() {
        let path = std::env::temp_dir().join("nodh-reachability-test-missing");
        assert_eq!(local_reachability(&path, "folder"), "missing_folder");
        assert_eq!(local_reachability(&path, "external_drive"), "missing_drive");
    }

    #[cfg(all(test, unix))]
    #[test]
    fn unreadable_folder_needs_access() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("nodh-reachability-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let result = local_reachability(&dir, "folder");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        // Root ignores mode bits, so only assert when the folder was really blocked.
        if result != "reachable" {
            assert_eq!(result, "needs_access");
        }
    }
}

#[cfg(test)]
mod browse_files_tests {
    use super::browse_files_in;
    use crate::dto::BrowseFilesRequest;
    use nodh_core::meta::{EntryKind, FileState, Meta};
    use nodh_core::{Flow, Location, LocationCaps, LocationKind};
    use nodh_index::store::files::{FileWrite, upsert};
    use std::path::{Path, PathBuf};

    fn meta() -> Meta {
        Meta {
            size: 1,
            mtime_ns: 1,
            ctime_ns: 1,
            btime_ns: None,
            atime_ns: 1,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 1,
            ino: 1,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    fn location(name: &str, path: &str) -> Location {
        Location {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            kind: LocationKind::Local,
            path: PathBuf::from(path),
            volume_id: None,
            caps: LocationCaps::default(),
            s3: None,
            probed_at: None,
            created_at: "2026-12-13T00:00:00Z".to_owned(),
        }
    }

    fn flow(name: &str, src_id: i64, dst_id: i64) -> Flow {
        Flow {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            src_id,
            dst_id,
            dest_prefix: PathBuf::from(name),
            excludes: Vec::new(),
            created_at: "2026-12-13T00:00:00Z".to_owned(),
        }
    }

    fn put(conn: &nodh_index::Connection, flow_id: i64, rel: &str) {
        let meta = meta();
        upsert(
            conn,
            &FileWrite {
                flow_id,
                rel_path: Path::new(rel),
                kind: EntryKind::File,
                meta: &meta,
                state: FileState::Copied,
                run_id: None,
                link_target: None,
                hardlink_of: None,
                meta_offloaded: false,
                content_hash: None,
                error: None,
                bytes_done: 0,
                staged_name: None,
            },
        )
        .unwrap();
    }

    fn search(query: &str, flow_id: Option<i64>) -> BrowseFilesRequest {
        BrowseFilesRequest {
            flow_id,
            prefix: None,
            query: Some(query.to_owned()),
            kinds: None,
            states: None,
            tags: None,
            note_query: None,
            min_size: None,
            max_size: None,
            sort: None,
            descending: None,
            limit: Some(50),
        }
    }

    #[test]
    fn a_search_across_every_flow_finds_a_match_past_the_first_thousands_of_rows() {
        // The reported bug: the search read the first 5,000 rows across every Flow and
        // filtered them afterwards. One Flow alone had fewer rows, so the same name was
        // found only when that Flow was selected.
        let mut conn = nodh_index::connection::open_in_memory().unwrap();
        nodh_index::migrate(&mut conn).unwrap();
        let src =
            nodh_index::store::locations::insert(&conn, &location("mac", "/Users/u")).unwrap();
        let dst =
            nodh_index::store::locations::insert(&conn, &location("hdd", "/Volumes/HDD")).unwrap();
        let busy = nodh_index::store::flows::insert(&conn, &flow("busy", src, dst)).unwrap();
        let small = nodh_index::store::flows::insert(&conn, &flow("small", src, dst)).unwrap();

        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..6_000 {
            put(&tx, busy, &format!("a/file-{i:05}.txt"));
        }
        put(&tx, small, "work/yogert/index.html");
        tx.commit().unwrap();

        let everywhere = browse_files_in(&conn, search("yogert", None)).unwrap();
        let one_flow = browse_files_in(&conn, search("yogert", Some(small))).unwrap();

        let paths = |entries: &[crate::dto::BrowseFileEntry]| {
            entries
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&everywhere.entries), ["work/yogert/index.html"]);
        assert_eq!(paths(&one_flow.entries), ["work/yogert/index.html"]);
        assert!(!everywhere.truncated);
    }

    #[test]
    fn a_search_stops_one_row_past_the_limit_and_reports_truncation() {
        let mut conn = nodh_index::connection::open_in_memory().unwrap();
        nodh_index::migrate(&mut conn).unwrap();
        let src =
            nodh_index::store::locations::insert(&conn, &location("mac", "/Users/u")).unwrap();
        let dst =
            nodh_index::store::locations::insert(&conn, &location("hdd", "/Volumes/HDD")).unwrap();
        let id = nodh_index::store::flows::insert(&conn, &flow("busy", src, dst)).unwrap();
        for i in 0..60 {
            put(&conn, id, &format!("match-{i:02}.txt"));
        }

        let result = browse_files_in(&conn, search("match", None)).unwrap();

        assert_eq!(result.entries.len(), 50);
        assert!(result.truncated);
    }
}
