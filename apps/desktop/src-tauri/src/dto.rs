/// Stable startup data used by the frontend to verify the Tauri bridge.
#[derive(Debug, serde::Serialize)]
pub struct AppBootstrap {
    /// Version of the native application package.
    pub app_version: String,
    /// Whether the native command boundary initialized successfully.
    pub backend_ready: bool,
    /// Current local catalog state used to choose the first-run screen.
    pub catalog: CatalogState,
}

/// Native lifecycle state used to protect running operations from accidental closure.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LifecycleState {
    /// Whether at least one operation is currently active.
    pub active_operations: bool,
    /// Whether active operations should stop after their current file.
    pub stop_requested: bool,
}

/// Terminal result reported by a native operation adapter.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationOutcome {
    Success,
    NoChanges,
    PartialFailure,
    Failure,
}

/// Stable catalog state returned by native commands.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CatalogState {
    /// Machine-readable state used by the frontend.
    pub status: CatalogStatus,
    /// Short copy suitable for the primary UI state.
    pub message: String,
    /// Optional diagnostic context shown only through progressive disclosure.
    pub details: Option<String>,
}

/// A safe, display-oriented projection of a catalog location.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LocationSummary {
    /// Stable catalog identifier used for row selection.
    pub id: i64,
    /// User-facing location name.
    pub name: String,
    /// Storage backend kind.
    pub kind: String,
    /// User-facing storage type: folder, external drive, or S3.
    pub location_type: String,
    /// Path for local locations, or bucket for S3 locations.
    pub target: String,
    /// Whether the target can currently be reached by the app.
    pub reachability: String,
    /// Whether at least one Flow references this location.
    pub in_use: bool,
    /// Short capability summary for table scanning.
    pub capability_summary: String,
    /// Full capability explanation, including restore consequences.
    pub capability_report: Vec<String>,
    /// Last capability probe timestamp, if one exists.
    pub probed_at: Option<String>,
    /// S3 credential environment prefix, present for S3 locations only.
    pub credential_env: Option<String>,
}

/// Display projection for a saved source-to-destination Flow.
#[derive(Debug, Clone, serde::Serialize)]
pub struct FlowSummary {
    pub id: i64,
    pub name: String,
    pub source: LocationSummary,
    pub destination: LocationSummary,
    pub destination_prefix: String,
    pub excludes: Vec<String>,
    pub last_run_status: Option<String>,
    pub last_run_at: Option<String>,
}

/// Request payload for running one Flow backup from the desktop app.
#[derive(Debug, serde::Deserialize)]
pub struct RunBackupRequest {
    /// Stable catalog id of the Flow to run.
    pub flow_id: i64,
}

/// Request payload that names one saved Location by catalog id.
#[derive(Debug, serde::Deserialize)]
pub struct LocationIdRequest {
    /// Stable catalog id of the Location.
    pub location_id: i64,
}

/// S3 keys as a person typed them. Exists only between the form and the bucket.
#[derive(serde::Deserialize)]
pub struct S3KeysInput {
    pub access_key_id: String,
    pub secret_access_key: String,
    /// Only temporary keys have one.
    pub session_token: Option<String>,
}

/// Written by hand so that a key cannot reach a log through `{:?}`.
impl std::fmt::Debug for S3KeysInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("S3KeysInput(hidden)")
    }
}

/// Request payload for replacing the keys of one Location and of those that share them.
#[derive(Debug, serde::Deserialize)]
pub struct ReplaceS3KeysRequest {
    /// Stable catalog id of the Location.
    pub location_id: i64,
    pub keys: S3KeysInput,
}

/// What a replacement changed.
#[derive(Debug, serde::Serialize)]
pub struct ReplaceS3KeysResult {
    /// Names of the Locations that use the new keys.
    pub location_names: Vec<String>,
    /// Names of those the new keys can read but not write, so a backup to them will fail.
    pub read_only: Vec<String>,
}

/// One set of S3 keys in use. It never holds a key.
#[derive(Debug, serde::Serialize)]
pub struct S3KeySetSummary {
    /// The name the keys are saved under.
    pub prefix: String,
    /// The Locations that use them, in the same order as `location_names`.
    pub location_ids: Vec<i64>,
    pub location_names: Vec<String>,
    /// `file`, `environment`, `missing` or `unusable`.
    pub source: String,
    /// The ends of the access key ID, when there are keys.
    pub masked_id: Option<String>,
    /// Why the keys cannot be used, when `source` is `unusable`.
    pub problem: Option<String>,
}

/// Request payload for testing or saving an S3-compatible Location.
#[derive(Debug, serde::Deserialize)]
pub struct S3LocationRequest {
    pub bucket: String,
    /// Absent or blank means AWS.
    pub endpoint: Option<String>,
    pub region: Option<String>,
    pub path_style: bool,
    /// Keys to try and save. Absent when the Location shares the keys of another.
    pub keys: Option<S3KeysInput>,
    /// Catalog id of the Location whose keys this one shares.
    pub keys_from: Option<i64>,
    /// The name to save it under. Absent or blank uses the bucket's name.
    pub name: Option<String>,
}

/// Request payload for renaming one Location.
#[derive(Debug, serde::Deserialize)]
pub struct UpdateLocationRequest {
    /// Stable catalog id of the Location.
    pub location_id: i64,
    /// The new name.
    pub name: String,
}

/// Request payload for changing one Flow. An absent field is left as it is.
#[derive(Debug, serde::Deserialize)]
pub struct UpdateFlowRequest {
    /// Stable catalog id of the Flow.
    pub flow_id: i64,
    /// The new name.
    pub name: Option<String>,
    /// The full new exclude list, replacing the old one.
    pub excludes: Option<Vec<String>>,
}

/// Request payload for checking a name while the user types it.
#[derive(Debug, serde::Deserialize)]
pub struct CheckNameRequest {
    /// The name to check.
    pub name: String,
    /// The row being renamed, so its own current name does not count as taken.
    pub except_id: Option<i64>,
}

/// Request payload for forgetting one Flow from the catalog.
#[derive(Debug, serde::Deserialize)]
pub struct ForgetFlowRequest {
    /// Stable catalog id of the Flow to forget.
    pub flow_id: i64,
}

/// Request payload for verifying one Flow backup from the desktop app.
#[derive(Debug, serde::Deserialize)]
pub struct RunVerifyRequest {
    /// Stable catalog id of the Flow to verify.
    pub flow_id: i64,
    /// Re-check already verified files, not only unchecked copied files.
    pub all: bool,
}

/// Request payload for restoring one Flow into a local folder from the desktop app.
#[derive(Debug, serde::Deserialize)]
pub struct RunRestoreRequest {
    /// Stable catalog id of the Flow to restore.
    pub flow_id: i64,
    /// Local folder where the restored tree will be written.
    pub target_path: String,
    /// Conflict policy: "skip" or "overwrite".
    pub on_conflict: String,
}

/// Request payload for previewing destination cleanup candidates for one Flow.
#[derive(Debug, serde::Deserialize)]
pub struct PreviewPruneRequest {
    /// Stable catalog id of the Flow to scan.
    pub flow_id: i64,
    /// Minimum age in days since the file was marked gone from source.
    pub older_than_days: u32,
}

/// Request payload for removing old destination copies for one Flow.
#[derive(Debug, serde::Deserialize)]
pub struct RunPruneRequest {
    /// Stable catalog id of the Flow to clean up.
    pub flow_id: i64,
    /// Minimum age in days since the file was marked gone from source.
    pub older_than_days: u32,
}

/// Request payload for listing operation history for one Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct ListFlowRunsRequest {
    /// Stable catalog id of the Flow whose history should be shown.
    pub flow_id: i64,
}

/// Request payload for the Dashboard's activity across every Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct ListRecentRunsRequest {
    /// How many days back to read every operation. Capped at 366.
    pub days: u32,
    /// The latest operations to return even when they are older than `days`.
    pub min_count: u32,
}

/// Request payload for browsing backed-up files.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct BrowseFilesRequest {
    /// Optional Flow id. `None` means all backed-up Flows.
    pub flow_id: Option<i64>,
    /// Optional relative path prefix inside one Flow.
    pub prefix: Option<String>,
    /// Optional case-insensitive path search.
    pub query: Option<String>,
    /// Optional entry kinds to include.
    pub kinds: Option<Vec<String>>,
    /// Optional file states to include.
    pub states: Option<Vec<String>>,
    /// Optional tag filters. All tags must match.
    pub tags: Option<Vec<String>>,
    /// Optional case-insensitive note text filter.
    pub note_query: Option<String>,
    /// Optional minimum byte size.
    pub min_size: Option<u64>,
    /// Optional maximum byte size.
    pub max_size: Option<u64>,
    /// Optional sort field.
    pub sort: Option<String>,
    /// Optional descending sort flag.
    pub descending: Option<bool>,
    /// Maximum number of entries to return.
    pub limit: Option<i64>,
}

/// One backed-up file entry prepared for desktop display.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BrowseFileEntry {
    pub id: i64,
    pub flow_id: i64,
    pub flow_name: String,
    /// Name of the flow's destination Location, so a result says which drive or bucket
    /// holds the copy, even when that drive is unplugged.
    pub destination_name: String,
    pub path: String,
    pub name: String,
    pub parent: String,
    pub kind: String,
    pub state: String,
    pub size: u64,
    pub modified_ms: i64,
    pub meta_offloaded: bool,
    pub error: Option<String>,
    pub state_changed_at: Option<String>,
    pub destination_path: Option<String>,
    pub destination_reachable: bool,
    pub tags: Vec<String>,
    pub note: Option<String>,
}

/// Capped browse result for the Files/Browse route.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BrowseFilesResult {
    pub scope: String,
    pub flow_id: Option<i64>,
    pub prefix: Option<String>,
    pub query: Option<String>,
    pub returned: usize,
    pub limit: i64,
    pub truncated: bool,
    pub entries: Vec<BrowseFileEntry>,
}

/// One tag mutation for a tracked file entry.
#[derive(Debug, serde::Deserialize)]
pub struct FileTagRequest {
    pub file_id: i64,
    pub tag: String,
}

/// One note mutation for a tracked file entry.
#[derive(Debug, serde::Deserialize)]
pub struct FileNoteRequest {
    pub file_id: i64,
    pub body: Option<String>,
}

/// Opens a backed-up file's destination path in the operating system file browser.
#[derive(Debug, serde::Deserialize)]
pub struct RevealFileRequest {
    pub file_id: i64,
}

/// What Open did with a tracked file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenFileOutcome {
    /// An app opened the file.
    Opened,
    /// No app opened the file, often because none is set for its type (`.DS_Store`),
    /// so the file manager shows it instead.
    Revealed,
}

/// One operation-history row for a Flow.
#[derive(Debug, Clone, serde::Serialize)]
pub struct FlowRunSummary {
    pub id: i64,
    pub flow_id: i64,
    pub kind: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub host: String,
    pub files: i64,
    pub bytes: i64,
    pub summary: Option<serde_json::Value>,
}

/// One Flow that can be included in an automatic plugged-in drive backup batch.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoBackupTarget {
    pub flow_id: i64,
    pub flow_name: String,
    pub source_name: String,
    pub destination_name: String,
    pub destination_type: String,
    pub destination_target: String,
    pub mount_path: String,
    pub volume_id_mismatch: bool,
    pub warnings: Vec<String>,
}

/// One Flow or mounted device that cannot be included in the automatic batch.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoBackupSkip {
    pub label: String,
    pub reason: String,
    pub target: Option<String>,
}

/// Read-only preview for backing up all currently plugged-in destination drives.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoBackupPreview {
    pub targets: Vec<AutoBackupTarget>,
    pub skipped: Vec<AutoBackupSkip>,
    pub mounted_devices: u64,
    pub runnable_flows: u64,
}

/// Terminal outcome for one Flow in an automatic backup batch.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoBackupFlowResult {
    pub flow_id: i64,
    pub flow_name: String,
    pub status: String,
    pub message: String,
    pub files_copied: u64,
    pub bytes_copied: u64,
    pub files_seen: u64,
    pub files_failed: u64,
    pub warnings: Vec<String>,
}

/// Terminal result for a plugged-in drive backup batch.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoBackupResult {
    pub operation_id: String,
    pub status: String,
    pub message: String,
    pub attempted: u64,
    pub succeeded: u64,
    pub skipped: u64,
    pub failed: u64,
    pub flows: Vec<AutoBackupFlowResult>,
}

/// Request payload for previewing one Flow backup without writes.
#[derive(Debug, serde::Deserialize)]
pub struct CheckChangesRequest {
    /// Stable catalog id of the Flow to preview.
    pub flow_id: i64,
}

/// Request payload for stopping one active operation.
#[derive(Debug, serde::Deserialize)]
pub struct StopOperationRequest {
    /// Stable operation identifier emitted when backup starts.
    pub operation_id: String,
}

/// Terminal backup result returned by the native operation bridge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BackupRunResult {
    pub operation_id: String,
    pub flow_id: i64,
    pub flow_name: String,
    pub status: String,
    pub message: String,
    pub files_copied: u64,
    pub bytes_copied: u64,
    pub files_seen: u64,
    pub files_failed: u64,
    pub failed_paths: Vec<String>,
    pub warnings: Vec<String>,
}

/// One verify issue surfaced by the native operation bridge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct VerifyIssue {
    pub path: String,
    pub kind: String,
    pub reason: String,
}

/// Terminal verify result returned by the native operation bridge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct VerifyRunResult {
    pub operation_id: String,
    pub flow_id: i64,
    pub flow_name: String,
    pub status: String,
    pub message: String,
    pub files_verified: u64,
    pub bytes_hashed: u64,
    pub files_checked: u64,
    pub mismatched: u64,
    pub missing: u64,
    pub failed_paths: Vec<VerifyIssue>,
    pub warnings: Vec<String>,
}

/// Terminal restore result returned by the native operation bridge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RestoreRunResult {
    pub operation_id: String,
    pub flow_id: i64,
    pub flow_name: String,
    pub status: String,
    pub message: String,
    pub target_path: String,
    pub restored: u64,
    pub bytes_restored: u64,
    pub skipped: u64,
    pub mismatched: u64,
    pub failed: u64,
    pub failed_paths: Vec<String>,
    pub warnings: Vec<String>,
}

/// One old deleted file that can be removed from the destination after confirmation.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PruneCandidate {
    pub path: String,
    pub bytes: u64,
}

/// Read-only preview for destination cleanup.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PrunePreview {
    pub flow_id: i64,
    pub flow_name: String,
    pub older_than_days: u32,
    pub candidate_count: u64,
    pub bytes_recoverable: u64,
    pub candidates: Vec<PruneCandidate>,
    pub truncated: bool,
    pub warnings: Vec<String>,
}

/// Terminal cleanup result returned by the native operation bridge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PruneRunResult {
    pub operation_id: String,
    pub flow_id: i64,
    pub flow_name: String,
    pub status: String,
    pub message: String,
    pub older_than_days: u32,
    pub pruned: u64,
    pub bytes_freed: u64,
    pub skipped_stale: u64,
    pub failed: u64,
    pub failed_paths: Vec<String>,
    pub warnings: Vec<String>,
}

/// Request payload for previewing source-deletion candidates for one Flow.
#[derive(Debug, serde::Deserialize)]
pub struct PreviewDeleteSourceRequest {
    /// Stable catalog id of the Flow to scan.
    pub flow_id: i64,
    /// Minimum age in days since the file became `Verified`.
    pub older_than_days: u32,
}

/// Request payload for removing verified source files for one Flow.
#[derive(Debug, serde::Deserialize)]
pub struct RunDeleteSourceRequest {
    /// Stable catalog id of the Flow to act on.
    pub flow_id: i64,
    /// Minimum age in days since the file became `Verified`.
    pub older_than_days: u32,
    /// "trash" or "permanent".
    pub mode: String,
}

/// One verified source file that can be removed after confirmation.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeleteSourceCandidate {
    pub path: String,
    pub bytes: u64,
}

/// Read-only preview for source deletion.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeleteSourcePreview {
    pub flow_id: i64,
    pub flow_name: String,
    pub older_than_days: u32,
    pub candidate_count: u64,
    pub bytes_recoverable: u64,
    pub candidates: Vec<DeleteSourceCandidate>,
    pub truncated: bool,
    /// Verified rows old enough, but skipped because the source changed since it was
    /// verified.
    pub skipped_changed: u64,
    /// Verified rows old enough, but skipped because the source is gone already.
    pub skipped_gone: u64,
    pub warnings: Vec<String>,
}

/// Terminal source-deletion result returned by the native operation bridge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeleteSourceRunResult {
    pub operation_id: String,
    pub flow_id: i64,
    pub flow_name: String,
    pub status: String,
    pub message: String,
    pub older_than_days: u32,
    pub mode: String,
    pub deleted: u64,
    pub bytes_freed: u64,
    pub skipped_stale: u64,
    /// Candidates kept because the destination copy was missing or changed on re-read.
    pub skipped_unsafe: u64,
    pub failed: u64,
    pub failed_paths: Vec<String>,
    /// Every source file the pass left in place on purpose, with the reason. Uncapped so
    /// the UI can give an honest count instead of folding them into free-text notes.
    pub kept: Vec<KeptFile>,
    pub warnings: Vec<String>,
}

/// One source file a delete-source pass deliberately did not remove.
#[derive(Debug, Clone, serde::Serialize)]
pub struct KeptFile {
    pub path: String,
    pub reason: String,
}

/// Request payload for previewing a flow's index rebuild before confirmation.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct PreviewReindexRequest {
    /// Stable catalog id of the Flow to rebuild.
    pub flow_id: i64,
}

/// Read-only preview for a catalog rebuild: what will be discarded before it happens.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ReindexPreview {
    pub flow_id: i64,
    pub flow_name: String,
    /// Rows currently tracked for this Flow that would be discarded and rebuilt.
    pub existing_rows: u64,
}

/// Request payload for rebuilding one Flow's index from its destination.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct RunReindexRequest {
    /// Stable catalog id of the Flow to rebuild.
    pub flow_id: i64,
    /// Reconstruct rows the source can't be re-read for, from destination + sidecar
    /// evidence only.
    pub allow_unreachable_source: bool,
}

/// Terminal index-rebuild result returned by the native operation bridge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ReindexRunResult {
    pub operation_id: String,
    pub flow_id: i64,
    pub flow_name: String,
    pub status: String,
    pub message: String,
    pub allow_unreachable_source: bool,
    pub seeded_from_snapshot: u64,
    pub reconstructed: u64,
    pub source_confirmed: u64,
    pub degraded: u64,
    pub skipped_foreign: u64,
    pub bytes_hashed: u64,
    pub failed: u64,
    pub failed_paths: Vec<String>,
    pub warnings: Vec<String>,
}

/// Request payload for reading `delete_source_days` at every scope reachable from one
/// Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetDeleteSourceDaysSettingsRequest {
    pub flow_id: i64,
}

/// Request payload for reading the `delete_source_days` override set directly on one
/// Location, independent of any Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetLocationDeleteSourceDaysRequest {
    pub location_id: i64,
}

/// `delete_source_days` as set at each scope, plus the effective value a run would
/// actually use.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeleteSourceDaysSettings {
    pub flow_override: Option<u32>,
    pub location_override: Option<u32>,
    pub global_value: Option<u32>,
    pub effective: Option<u32>,
    /// "flow" | "location" | "global" | "none".
    pub effective_source: String,
}

/// Request payload for setting `delete_source_days` at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct SetDeleteSourceDaysRequest {
    /// "flow" or "location".
    pub scope: String,
    /// The Flow or Location id the scope refers to.
    pub id: i64,
    pub days: u32,
}

/// Request payload for clearing a `delete_source_days` override at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct UnsetDeleteSourceDaysRequest {
    /// "flow" or "location".
    pub scope: String,
    /// The Flow or Location id the scope refers to.
    pub id: i64,
}

/// Request payload for reading `prune_days` at every scope reachable from one Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetPruneDaysSettingsRequest {
    pub flow_id: i64,
}

/// Request payload for reading the `prune_days` override set directly on one
/// Location, independent of any Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetLocationPruneDaysRequest {
    pub location_id: i64,
}

/// `prune_days` as set at each scope, plus the effective value a run would actually
/// use.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PruneDaysSettings {
    pub flow_override: Option<u32>,
    pub location_override: Option<u32>,
    pub global_value: Option<u32>,
    pub effective: Option<u32>,
    /// "flow" | "location" | "global" | "none".
    pub effective_source: String,
}

/// Request payload for replacing the global exclude list. An empty list clears it.
#[derive(Debug, serde::Deserialize)]
pub struct SetGlobalExcludesRequest {
    pub patterns: Vec<String>,
}

/// Request payload for reading the global exclude patterns one scope skips.
#[derive(Debug, serde::Deserialize)]
pub struct GetSkippedGlobalExcludesRequest {
    /// "location" or "flow".
    pub scope: String,
    pub id: i64,
}

/// Request payload for replacing the global exclude patterns one scope skips.
#[derive(Debug, serde::Deserialize)]
pub struct SetSkippedGlobalExcludesRequest {
    /// "location" or "flow".
    pub scope: String,
    pub id: i64,
    pub patterns: Vec<String>,
}

/// Request payload for setting `prune_days` at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct SetPruneDaysRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored (and may be omitted) when
    /// `scope` is "global".
    pub id: Option<i64>,
    pub days: u32,
}

/// Request payload for clearing a `prune_days` override at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct UnsetPruneDaysRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored (and may be omitted) when
    /// `scope` is "global".
    pub id: Option<i64>,
}

/// `verify_all_days` at each scope, the schedule a CLI backup would follow, and when
/// this Flow last passed a full verify. Overrides are the stored text: a day count or
/// `"off"`.
#[derive(Debug, Clone, serde::Serialize)]
pub struct VerifyAllSettings {
    pub flow_override: Option<String>,
    pub location_override: Option<String>,
    pub global_value: Option<String>,
    /// Days between scheduled full verifies, or `None` when the schedule is off.
    pub effective_days: Option<u32>,
    /// "flow" | "location" | "global" | "default".
    pub effective_source: String,
    /// RFC 3339 finish time of the last clean full verify, if any.
    pub last_full_verify_at: Option<String>,
    /// Whether a full verify is due under the effective schedule. Always false when off.
    pub due: bool,
}

/// Request payload for setting `verify_all_days` at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct SetVerifyAllDaysRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored when `scope` is "global".
    pub id: Option<i64>,
    /// A positive whole number of days, or `"off"`.
    pub value: String,
}

/// `backup_schedule` at each scope, the schedule that applies, and when this Flow runs
/// next. Overrides are the stored text, such as `"daily:21"` or `"off"`.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BackupScheduleSettings {
    pub flow_override: Option<String>,
    pub location_override: Option<String>,
    pub global_value: Option<String>,
    /// The canonical text of the schedule that applies, or `None` when it is off.
    pub effective: Option<String>,
    /// "flow" | "location" | "global" | "default".
    pub effective_source: String,
    /// RFC 3339 start time of the last backup attempt, if any.
    pub last_attempt_at: Option<String>,
    /// RFC 3339 time the next scheduled backup is due, or `None` when off.
    pub next_due_at: Option<String>,
    /// Whether the source and destination are there now.
    pub present: bool,
    /// The conditions this Flow's scheduled backups check, resolved the same way.
    pub conditions: ScheduleConditions,
    /// The conditions without the Flow's own values: what "use the default" gives.
    pub inherited_conditions: ScheduleConditions,
}

/// Request payload for saving a schedule and its conditions at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct SetBackupScheduleRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored when `scope` is "global".
    pub id: Option<i64>,
    /// Any `backup_schedule` form, such as `"weekly:mon,thu:21"`, or `"off"`.
    pub value: String,
    /// Stored at the same scope, so a schedule and its conditions always change together.
    pub conditions: ScheduleConditions,
}

/// The global default schedule and its conditions, for Flows that set neither.
#[derive(Debug, Clone, serde::Serialize)]
pub struct GlobalBackupSchedule {
    /// The canonical stored text, or `None` when no default is set (off).
    pub value: Option<String>,
    pub conditions: ScheduleConditions,
}

/// The conditions a scheduled backup checks before it starts.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct ScheduleConditions {
    /// Wait while the computer runs on battery.
    pub skip_on_battery: bool,
    /// Run a missed daily or weekly backup as soon as the computer is back on.
    pub catch_up: bool,
}

/// Request payload for reading `stop_behavior` at every scope reachable from one Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetStopBehaviorSettingsRequest {
    pub flow_id: i64,
}

/// Request payload for reading the `stop_behavior` override set directly on one
/// Location, independent of any Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetLocationStopBehaviorRequest {
    pub location_id: i64,
}

/// `stop_behavior` as set at each scope, plus the effective value a run would
/// actually use. Unlike `prune_days`, `stop_behavior` always has a real default to
/// fall back to, so `effective` is never absent.
#[derive(Debug, Clone, serde::Serialize)]
pub struct StopBehaviorSettings {
    pub flow_override: Option<String>,
    pub location_override: Option<String>,
    pub global_value: Option<String>,
    pub effective: String,
    /// "flow" | "location" | "global" | "default".
    pub effective_source: String,
}

/// Request payload for setting `stop_behavior` at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct SetStopBehaviorRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored (and may be omitted) when
    /// `scope` is "global".
    pub id: Option<i64>,
    pub value: String,
}

/// Request payload for clearing a `stop_behavior` override at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct UnsetStopBehaviorRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored (and may be omitted) when
    /// `scope` is "global".
    pub id: Option<i64>,
}

/// Request payload for reading all four advanced backup flags at every scope reachable
/// from one Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetAdvancedBackupSettingsRequest {
    pub flow_id: i64,
}

/// Request payload for reading the advanced backup flag overrides set directly on one
/// Location, independent of any Flow.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GetLocationAdvancedBackupOverridesRequest {
    pub location_id: i64,
}

/// One advanced backup flag's value as set at each scope, plus the effective value a
/// run would actually use. `writers` has no compiled default (an unset writers count
/// means "let the engine auto-tune," not a fixed number), so its `effective` is `None`
/// with source `"none"` when nothing is set anywhere; `files_cache`/`ignore_inode`/
/// `clone_files`/`durability` fall to a real default value with source `"default"` instead.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AdvancedSettingValue {
    pub flow_override: Option<String>,
    pub location_override: Option<String>,
    pub global_value: Option<String>,
    pub effective: Option<String>,
    /// "flow" | "location" | "global" | "default" | "none".
    pub effective_source: String,
}

/// All five advanced backup flags, each resolved at every scope reachable from one
/// Flow.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AdvancedBackupSettings {
    pub writers: AdvancedSettingValue,
    pub files_cache: AdvancedSettingValue,
    pub ignore_inode: AdvancedSettingValue,
    pub clone_files: AdvancedSettingValue,
    pub durability: AdvancedSettingValue,
}

/// The five advanced backup flags' raw values at one scope only, with no effective-value
/// computation — used by the Locations and Settings pages, which only show what is set
/// at that one scope.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AdvancedBackupOverrides {
    pub writers: Option<String>,
    pub files_cache: Option<String>,
    pub ignore_inode: Option<String>,
    pub clone_files: Option<String>,
    pub durability: Option<String>,
}

/// Request payload for setting one advanced backup flag at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct SetAdvancedBackupSettingRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored (and may be omitted) when
    /// `scope` is "global".
    pub id: Option<i64>,
    /// "writers" | "`files_cache`" | "`ignore_inode`" | "`clone_files`" | "`durability`".
    pub key: String,
    pub value: String,
}

/// Request payload for clearing one advanced backup flag override at one scope.
#[derive(Debug, serde::Deserialize)]
pub struct UnsetAdvancedBackupSettingRequest {
    /// "global", "location", or "flow".
    pub scope: String,
    /// The Flow or Location id the scope refers to. Ignored (and may be omitted) when
    /// `scope` is "global".
    pub id: Option<i64>,
    /// "writers" | "`files_cache`" | "`ignore_inode`" | "`clone_files`" | "`durability`".
    pub key: String,
}

/// Read-only preview for the next backup of a Flow.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CheckChangesPreview {
    pub flow_id: i64,
    pub flow_name: String,
    pub destination_available: bool,
    pub limited_reason: Option<String>,
    pub files_to_copy: u64,
    pub bytes_to_copy: u64,
    pub metadata_only: u64,
    pub gone_from_source: u64,
    pub unchanged: u64,
    pub failed: u64,
    pub groups: Vec<CheckChangesGroup>,
    pub warnings: Vec<String>,
}

/// One display group in the Check Changes preview.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CheckChangesGroup {
    pub action: String,
    pub label: String,
    pub count: u64,
    pub entries: Vec<CheckChangesEntry>,
}

/// One planned entry in a Check Changes preview.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CheckChangesEntry {
    pub path: String,
    pub kind: Option<String>,
    pub bytes: Option<u64>,
}

/// A probed local location that has not yet been written to the catalog.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LocalLocationPreview {
    /// The path selected in the native folder picker.
    pub path: String,
    /// The name that will be used if the user saves this location.
    pub name: String,
    /// Short capability summary for the confirmation step.
    pub capability_summary: String,
    /// Full capability explanation, including restore consequences.
    pub capability_report: Vec<String>,
    /// Timestamp of the capability probe.
    pub probed_at: Option<String>,
}

/// Catalog states are intentionally explicit so missing setup is not treated as a crash.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogStatus {
    Missing,
    Uninitialized,
    Ready,
    Error,
}

impl CatalogState {
    pub fn missing() -> Self {
        Self {
            status: CatalogStatus::Missing,
            message: "Your backup catalog has not been created yet.".to_owned(),
            details: None,
        }
    }

    pub fn uninitialized() -> Self {
        Self {
            status: CatalogStatus::Uninitialized,
            message: "Your backup catalog needs to be initialized.".to_owned(),
            details: None,
        }
    }

    pub fn ready() -> Self {
        Self {
            status: CatalogStatus::Ready,
            message: "Your backup catalog is ready.".to_owned(),
            details: None,
        }
    }

    pub fn error(message: String, path: Option<std::path::PathBuf>) -> Self {
        Self {
            status: CatalogStatus::Error,
            message: "nodh could not read the backup catalog.".to_owned(),
            details: Some(match path {
                Some(path) => format!("{}: {message}", path.display()),
                None => message,
            }),
        }
    }
}

/// A file count and a byte total.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct StatTotal {
    pub files: i64,
    pub bytes: i64,
}

impl From<nodh_engine::stats::Total> for StatTotal {
    fn from(total: nodh_engine::stats::Total) -> Self {
        Self {
            files: total.files,
            bytes: total.bytes,
        }
    }
}

/// The files of one Flow, split by state.
#[derive(Debug, Clone, serde::Serialize)]
pub struct FlowFileStats {
    pub flow_id: i64,
    pub verified: StatTotal,
    pub copied: StatTotal,
    pub pending: StatTotal,
    pub failed: StatTotal,
    pub deleted_from_source: StatTotal,
}

/// Protected files of one category, such as photos.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CategoryStats {
    pub category: &'static str,
    pub files: i64,
    pub bytes: i64,
}

/// Totals across the whole catalog, for the Dashboard.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CatalogStatsSummary {
    pub flows: Vec<FlowFileStats>,
    pub categories: Vec<CategoryStats>,
    pub last_verified_at: Option<String>,
}

impl From<nodh_engine::stats::CatalogStats> for CatalogStatsSummary {
    fn from(stats: nodh_engine::stats::CatalogStats) -> Self {
        Self {
            flows: stats
                .flows
                .into_iter()
                .map(|flow| FlowFileStats {
                    flow_id: flow.flow_id,
                    verified: flow.verified.into(),
                    copied: flow.copied.into(),
                    pending: flow.pending.into(),
                    failed: flow.failed.into(),
                    deleted_from_source: flow.deleted_from_source.into(),
                })
                .collect(),
            categories: stats
                .categories
                .into_iter()
                .map(|(category, total)| CategoryStats {
                    category: category.as_str(),
                    files: total.files,
                    bytes: total.bytes,
                })
                .collect(),
            last_verified_at: stats.last_verified_at,
        }
    }
}

/// The part of a drive one Flow's backup copies use.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DriveFlowUsage {
    pub flow_id: i64,
    pub bytes: i64,
}

/// One external drive: its size and free space, live when it is connected and the last
/// saved reading when it is not. Every Location on the drive counts once here.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DriveSpaceSummary {
    /// The drive's mount point, such as `/Volumes/HDD`. Unique in the list.
    pub key: String,
    /// The volume name: the last part of `key`.
    pub name: String,
    /// The Locations that are folders on this drive.
    pub location_ids: Vec<i64>,
    pub connected: bool,
    /// Bytes. `None` when the drive was never measured.
    pub total: Option<u64>,
    pub free: Option<u64>,
    /// When `total` and `free` were measured, RFC 3339.
    pub measured_at: Option<String>,
    /// Backup copies of each Flow that writes to this drive, through any of its Locations.
    pub flows: Vec<DriveFlowUsage>,
}
