import {
  appBootstrapSchema,
  catalogStateSchema,
  localLocationPreviewSchema,
  locationSummarySchema,
  flowSummarySchema,
  flowsSchema,
  locationsSchema,
  type AppBootstrap,
  type CatalogState,
  type LocationSummary,
  type FlowSummary,
} from "@/schemas/app-bootstrap";
import { replaceS3KeysResultSchema, s3KeySetsSchema } from "@/schemas/s3-keys";
import {
  advancedBackupOverridesSchema,
  advancedBackupSettingsSchema,
  autoBackupPreviewSchema,
  autoBackupResultSchema,
  backupRunResultSchema,
  checkChangesPreviewSchema,
  deleteSourceDaysSettingsSchema,
  deleteSourcePreviewSchema,
  deleteSourceRunResultSchema,
  pruneDaysSettingsSchema,
  verifyAllSettingsSchema,
  prunePreviewSchema,
  pruneRunResultSchema,
  reindexPreviewSchema,
  reindexRunResultSchema,
  restoreRunResultSchema,
  stopBehaviorSettingsSchema,
  verifyRunResultSchema,
  type AdvancedBackupOverrides,
  type AdvancedBackupSettings,
  type AutoBackupPreview,
  type AutoBackupResult,
  type BackupRunResult,
  type CheckChangesPreview,
  type DeleteSourceDaysSettings,
  type DeleteSourcePreview,
  type DeleteSourceRunResult,
  type PruneDaysSettings,
  type VerifyAllSettings,
  type PrunePreview,
  type PruneRunResult,
  type ReindexPreview,
  type ReindexRunResult,
  type RestoreRunResult,
  type StopBehaviorSettings,
  type VerifyRunResult,
} from "@/schemas/backup-operation";
import { browseFilesResultSchema, type BrowseFilesResult } from "@/schemas/files-browse";
import { lifecycleStateSchema, type LifecycleState } from "@/schemas/lifecycle";
import {
  flowRunsSchema,
  staleRunSweepSchema,
  type FlowRunSummary,
  type StaleRunSweep,
} from "@/schemas/flow-runs";
import { cliInstallStatusSchema, type CliInstallStatus } from "@/schemas/cli-install";
import {
  backupScheduleSettingsSchema,
  globalBackupScheduleSchema,
  scheduleJobStatusSchema,
  type BackupScheduleSettings,
  type GlobalBackupSchedule,
  type ScheduleConditions,
  type ScheduleJobStatus,
} from "@/schemas/backup-schedule";
import { platformSchema, type Platform } from "@/schemas/platform";
import { catalogStatsSchema, type CatalogStats } from "@/schemas/catalog-stats";
import { driveSpaceListSchema, type DriveSpace } from "@/schemas/drive-space";
import { invokeCommand } from "@/lib/tauri/command";
import { z } from "zod";

export function getAppBootstrap(): Promise<AppBootstrap> {
  return invokeCommand("get_app_bootstrap", appBootstrapSchema);
}

export function getCatalogState(): Promise<CatalogState> {
  return invokeCommand("get_catalog_state", catalogStateSchema);
}

export function initializeCatalog(): Promise<CatalogState> {
  return invokeCommand("initialize_catalog", catalogStateSchema);
}

export function listLocations(): Promise<LocationSummary[]> {
  return invokeCommand("list_locations", locationsSchema);
}

export function listFlows(): Promise<FlowSummary[]> {
  return invokeCommand("list_flows", flowsSchema);
}

/** Re-measures a Location's capabilities, for example after a drive is reformatted. */
export function probeLocation(locationId: number): Promise<LocationSummary> {
  return invokeCommand("probe_location", locationSummarySchema, {
    input: { location_id: locationId },
  });
}

/** Removes a Location from the catalog. The files at its path are not touched. */
export function forgetLocation(locationId: number): Promise<void> {
  return invokeCommand("forget_location", z.unknown(), {
    input: { location_id: locationId },
  }).then(() => undefined);
}

/** Removes a Flow and its history from the catalog. Destination files stay in place. */
export function forgetFlow(flowId: number): Promise<void> {
  return invokeCommand("forget_flow", z.unknown(), {
    input: { flow_id: flowId },
  }).then(() => undefined);
}

/**
 * Renames a Location. Settings, run history and the drive manifest are keyed by id,
 * so nothing on disk changes.
 */
export function updateLocation(input: {
  locationId: number;
  name: string;
}): Promise<LocationSummary> {
  return invokeCommand("update_location", locationSummarySchema, {
    input: { location_id: input.locationId, name: input.name },
  });
}

/**
 * Renames a Flow and/or replaces its exclude list. A field left out stays as it is.
 * The destination folder keeps its current path, so existing backups stay where they are.
 */
export function updateFlow(input: {
  flowId: number;
  name?: string;
  excludes?: string[];
}): Promise<FlowSummary> {
  return invokeCommand("update_flow", flowSummarySchema, {
    input: { flow_id: input.flowId, name: input.name ?? null, excludes: input.excludes ?? null },
  });
}

/** What a name check asks: the candidate, and the row whose own name does not count as taken. */
export type NameCheckInput = { name: string; exceptId?: number };

/** Rejects with the reason when the name is not valid or another Location already uses it. */
export function checkLocationName(input: NameCheckInput): Promise<void> {
  return invokeCommand("check_location_name", z.unknown(), {
    input: { name: input.name, except_id: input.exceptId ?? null },
  }).then(() => undefined);
}

/** Rejects with the reason when the name is not valid or another Flow already uses it. */
export function checkFlowName(input: NameCheckInput): Promise<void> {
  return invokeCommand("check_flow_name", z.unknown(), {
    input: { name: input.name, except_id: input.exceptId ?? null },
  }).then(() => undefined);
}

/**
 * Operations of every Flow from the last `days` days, newest first, and at least the
 * latest `minCount` even when they are older.
 */
export function listRecentRuns(days: number, minCount: number): Promise<FlowRunSummary[]> {
  return invokeCommand("list_recent_runs", flowRunsSchema, {
    input: { days, min_count: minCount },
  });
}

/** File totals across the whole catalog: by Flow and state, and by file type. */
export function getCatalogStats(): Promise<CatalogStats> {
  return invokeCommand("get_catalog_stats", catalogStatsSchema);
}

/**
 * Size and free space of every external drive Location. A connected drive is measured
 * now. An unplugged one returns its last saved reading.
 */
export function getDriveSpace(): Promise<DriveSpace[]> {
  return invokeCommand("get_drive_space", driveSpaceListSchema);
}

export function listFlowRuns(flowId: number): Promise<FlowRunSummary[]> {
  return invokeCommand("list_flow_runs", flowRunsSchema, { input: { flow_id: flowId } });
}

/**
 * Closes run rows that a killed app left marked `running`, for every Flow whose run
 * lock is free. A row whose lock is held belongs to a live run and stays open.
 */
export function reclaimStaleRuns(): Promise<StaleRunSweep> {
  return invokeCommand("reclaim_stale_runs", staleRunSweepSchema);
}

export type BrowseFilesInput = {
  flow_id?: number;
  prefix?: string;
  query?: string;
  kinds?: string[];
  states?: string[];
  tags?: string[];
  note_query?: string;
  min_size?: number;
  max_size?: number;
  sort?: string;
  descending?: boolean;
  limit?: number;
};

export function browseFiles(input: BrowseFilesInput): Promise<BrowseFilesResult> {
  return invokeCommand("browse_files", browseFilesResultSchema, { input });
}

export function addFileTag(fileId: number, tag: string): Promise<void> {
  return invokeCommand("add_file_tag", z.unknown(), { input: { file_id: fileId, tag } }).then(
    () => undefined,
  );
}

export function removeFileTag(fileId: number, tag: string): Promise<void> {
  return invokeCommand("remove_file_tag", z.unknown(), { input: { file_id: fileId, tag } }).then(
    () => undefined,
  );
}

export function saveFileNote(fileId: number, body: string): Promise<void> {
  return invokeCommand("save_file_note", z.unknown(), {
    input: { file_id: fileId, body },
  }).then(() => undefined);
}

export function revealFileInDestination(fileId: number): Promise<void> {
  return invokeCommand("reveal_file_in_destination", z.unknown(), {
    input: { file_id: fileId },
  }).then(() => undefined);
}

/**
 * What Open did: `opened` in an app, or `revealed` in the file manager because no app
 * is set to open that type of file.
 */
export const openFileOutcomeSchema = z.enum(["opened", "revealed"]);
export type OpenFileOutcome = z.infer<typeof openFileOutcomeSchema>;

/** Opens a tracked file: the original on this computer first, else the backup copy. */
export function openFileInDestination(fileId: number): Promise<OpenFileOutcome> {
  return invokeCommand("open_file_in_destination", openFileOutcomeSchema, {
    input: { file_id: fileId },
  });
}

export type FlowInput = {
  name?: string;
  source: string;
  destination: string;
  prefix?: string;
  excludes: string[];
};

export function addFlow(input: FlowInput): Promise<FlowSummary> {
  return invokeCommand("add_flow", flowSummarySchema, input);
}

export function runBackup(flowId: number): Promise<BackupRunResult> {
  return invokeCommand("run_backup", backupRunResultSchema, { input: { flow_id: flowId } });
}

export function runVerify(flowId: number, all: boolean): Promise<VerifyRunResult> {
  return invokeCommand("run_verify", verifyRunResultSchema, { input: { flow_id: flowId, all } });
}

export type RestoreConflictPolicy = "skip" | "overwrite";

export function runRestore(
  flowId: number,
  targetPath: string,
  onConflict: RestoreConflictPolicy,
): Promise<RestoreRunResult> {
  return invokeCommand("run_restore", restoreRunResultSchema, {
    input: { flow_id: flowId, target_path: targetPath, on_conflict: onConflict },
  });
}

export function previewPrune(flowId: number, olderThanDays: number): Promise<PrunePreview> {
  return invokeCommand("preview_prune", prunePreviewSchema, {
    input: { flow_id: flowId, older_than_days: olderThanDays },
  });
}

export function runPrune(flowId: number, olderThanDays: number): Promise<PruneRunResult> {
  return invokeCommand("run_prune", pruneRunResultSchema, {
    input: { flow_id: flowId, older_than_days: olderThanDays },
  });
}

export type DeleteSourceMode = "trash" | "permanent";

export function previewDeleteSource(
  flowId: number,
  olderThanDays: number,
): Promise<DeleteSourcePreview> {
  return invokeCommand("preview_delete_source", deleteSourcePreviewSchema, {
    input: { flow_id: flowId, older_than_days: olderThanDays },
  });
}

export function runDeleteSource(
  flowId: number,
  olderThanDays: number,
  mode: DeleteSourceMode,
): Promise<DeleteSourceRunResult> {
  return invokeCommand("run_delete_source", deleteSourceRunResultSchema, {
    input: { flow_id: flowId, older_than_days: olderThanDays, mode },
  });
}

export function previewReindex(flowId: number): Promise<ReindexPreview> {
  return invokeCommand("preview_reindex", reindexPreviewSchema, {
    input: { flow_id: flowId },
  });
}

export function runReindex(
  flowId: number,
  allowUnreachableSource: boolean,
): Promise<ReindexRunResult> {
  return invokeCommand("run_reindex", reindexRunResultSchema, {
    input: { flow_id: flowId, allow_unreachable_source: allowUnreachableSource },
  });
}

export function getDeleteSourceDaysSettings(flowId: number): Promise<DeleteSourceDaysSettings> {
  return invokeCommand("get_delete_source_days_settings", deleteSourceDaysSettingsSchema, {
    input: { flow_id: flowId },
  });
}

export function getLocationDeleteSourceDays(locationId: number): Promise<number | null> {
  return invokeCommand("get_location_delete_source_days", z.number().int().positive().nullable(), {
    input: { location_id: locationId },
  });
}

export type DeleteSourceDaysScope = "flow" | "location";

export function setDeleteSourceDays(
  scope: DeleteSourceDaysScope,
  id: number,
  days: number,
): Promise<void> {
  return invokeCommand("set_delete_source_days", z.unknown(), {
    input: { scope, id, days },
  }).then(() => undefined);
}

export function unsetDeleteSourceDays(scope: DeleteSourceDaysScope, id: number): Promise<void> {
  return invokeCommand("unset_delete_source_days", z.unknown(), {
    input: { scope, id },
  }).then(() => undefined);
}

export function getPruneDaysSettings(flowId: number): Promise<PruneDaysSettings> {
  return invokeCommand("get_prune_days_settings", pruneDaysSettingsSchema, {
    input: { flow_id: flowId },
  });
}

export function getLocationPruneDays(locationId: number): Promise<number | null> {
  return invokeCommand("get_location_prune_days", z.number().int().positive().nullable(), {
    input: { location_id: locationId },
  });
}

export function getGlobalPruneDays(): Promise<number | null> {
  return invokeCommand("get_global_prune_days", z.number().int().positive().nullable());
}

/** Glob patterns every backup run skips, on top of each Flow's own list. */
export function getGlobalExcludes(): Promise<string[]> {
  return invokeCommand("get_global_excludes", z.array(z.string()));
}

/** Replaces the global exclude list. An empty list clears it. */
export function setGlobalExcludes(patterns: string[]): Promise<void> {
  return invokeCommand("set_global_excludes", z.unknown(), {
    input: { patterns },
  }).then(() => undefined);
}

/** A Location or a Flow: the scopes that can skip a global exclude pattern. */
export type SkipScope = { scope: "location" | "flow"; id: number };

/** The global exclude patterns that one Location or Flow does not apply. */
export function getSkippedGlobalExcludes(input: SkipScope): Promise<string[]> {
  return invokeCommand("get_skipped_global_excludes", z.array(z.string()), { input });
}

/** Replaces the skipped global patterns for one scope. An empty list clears it. */
export function setSkippedGlobalExcludes(input: SkipScope & { patterns: string[] }): Promise<void> {
  return invokeCommand("set_skipped_global_excludes", z.unknown(), { input }).then(() => undefined);
}

export type PruneDaysScope = "global" | "location" | "flow";

export function setPruneDays(
  scope: PruneDaysScope,
  id: number | null,
  days: number,
): Promise<void> {
  return invokeCommand("set_prune_days", z.unknown(), {
    input: { scope, id, days },
  }).then(() => undefined);
}

export function unsetPruneDays(scope: PruneDaysScope, id: number | null): Promise<void> {
  return invokeCommand("unset_prune_days", z.unknown(), {
    input: { scope, id },
  }).then(() => undefined);
}

export function getVerifyAllSettings(flowId: number): Promise<VerifyAllSettings> {
  return invokeCommand("get_verify_all_settings", verifyAllSettingsSchema, {
    input: { flow_id: flowId },
  });
}

/** `value` is a positive whole number of days, or `"off"`. */
export function setVerifyAllDays(
  scope: PruneDaysScope,
  id: number | null,
  value: string,
): Promise<void> {
  return invokeCommand("set_verify_all_days", z.unknown(), {
    input: { scope, id, value },
  }).then(() => undefined);
}

export function unsetVerifyAllDays(scope: PruneDaysScope, id: number | null): Promise<void> {
  return invokeCommand("unset_verify_all_days", z.unknown(), {
    input: { scope, id },
  }).then(() => undefined);
}

export function getBackupScheduleSettings(flowId: number): Promise<BackupScheduleSettings> {
  return invokeCommand("get_backup_schedule_settings", backupScheduleSettingsSchema, {
    input: { flow_id: flowId },
  });
}

/**
 * Saves a schedule and its conditions at one scope. `value` is `backup_schedule` text,
 * such as `"daily:21"` or `"off"`.
 */
export function saveBackupSchedule(
  scope: PruneDaysScope,
  id: number | null,
  value: string,
  conditions: ScheduleConditions,
): Promise<void> {
  return invokeCommand("set_backup_schedule", z.unknown(), {
    input: { scope, id, value, conditions },
  }).then(() => undefined);
}

/** Clears the schedule and its conditions at one scope, so it follows the wider one. */
export function unsetBackupSchedule(scope: PruneDaysScope, id: number | null): Promise<void> {
  return invokeCommand("unset_backup_schedule", z.unknown(), {
    input: { scope, id },
  }).then(() => undefined);
}

export function getGlobalBackupSchedule(): Promise<GlobalBackupSchedule> {
  return invokeCommand("get_global_backup_schedule", globalBackupScheduleSchema);
}

export function getStopBehaviorSettings(flowId: number): Promise<StopBehaviorSettings> {
  return invokeCommand("get_stop_behavior_settings", stopBehaviorSettingsSchema, {
    input: { flow_id: flowId },
  });
}

export function getLocationStopBehavior(locationId: number): Promise<string | null> {
  return invokeCommand("get_location_stop_behavior", z.enum(["after_current_file"]).nullable(), {
    input: { location_id: locationId },
  });
}

export function getGlobalStopBehavior(): Promise<string | null> {
  return invokeCommand("get_global_stop_behavior", z.enum(["after_current_file"]).nullable());
}

export type StopBehaviorScope = "global" | "location" | "flow";

export function setStopBehavior(
  scope: StopBehaviorScope,
  id: number | null,
  value: string,
): Promise<void> {
  return invokeCommand("set_stop_behavior", z.unknown(), {
    input: { scope, id, value },
  }).then(() => undefined);
}

export function unsetStopBehavior(scope: StopBehaviorScope, id: number | null): Promise<void> {
  return invokeCommand("unset_stop_behavior", z.unknown(), {
    input: { scope, id },
  }).then(() => undefined);
}

export type AdvancedBackupKey =
  "writers" | "files_cache" | "ignore_inode" | "clone_files" | "durability";
export type AdvancedBackupScope = "global" | "location" | "flow";

export function getAdvancedBackupSettings(flowId: number): Promise<AdvancedBackupSettings> {
  return invokeCommand("get_advanced_backup_settings", advancedBackupSettingsSchema, {
    input: { flow_id: flowId },
  });
}

export function getLocationAdvancedBackupOverrides(
  locationId: number,
): Promise<AdvancedBackupOverrides> {
  return invokeCommand("get_location_advanced_backup_overrides", advancedBackupOverridesSchema, {
    input: { location_id: locationId },
  });
}

export function getGlobalAdvancedBackupOverrides(): Promise<AdvancedBackupOverrides> {
  return invokeCommand("get_global_advanced_backup_overrides", advancedBackupOverridesSchema);
}

export function setAdvancedBackupSetting(
  scope: AdvancedBackupScope,
  id: number | null,
  key: AdvancedBackupKey,
  value: string,
): Promise<void> {
  return invokeCommand("set_advanced_backup_setting", z.unknown(), {
    input: { scope, id, key, value },
  }).then(() => undefined);
}

export function unsetAdvancedBackupSetting(
  scope: AdvancedBackupScope,
  id: number | null,
  key: AdvancedBackupKey,
): Promise<void> {
  return invokeCommand("unset_advanced_backup_setting", z.unknown(), {
    input: { scope, id, key },
  }).then(() => undefined);
}

export function previewAutoBackup(): Promise<AutoBackupPreview> {
  return invokeCommand("preview_auto_backup", autoBackupPreviewSchema);
}

export function runAutoBackup(): Promise<AutoBackupResult> {
  return invokeCommand("run_auto_backup", autoBackupResultSchema);
}

export function checkChanges(flowId: number): Promise<CheckChangesPreview> {
  return invokeCommand("check_changes", checkChangesPreviewSchema, { input: { flow_id: flowId } });
}

export function requestStopOperation(operationId: string): Promise<LifecycleState> {
  return invokeCommand("request_stop_operation", lifecycleStateSchema, {
    input: { operation_id: operationId },
  });
}

export function previewLocalLocation(path: string, name?: string) {
  return invokeCommand("preview_local_location", localLocationPreviewSchema, { path, name });
}

export function addLocalLocation(path: string, name?: string) {
  return invokeCommand("add_local_location", locationSummarySchema, { path, name });
}

export type S3KeysInput = {
  access_key_id: string;
  secret_access_key: string;
  /** Only temporary keys have one. */
  session_token?: string;
};

export type S3LocationInput = {
  bucket: string;
  endpoint?: string;
  region?: string;
  path_style: boolean;
  keys?: S3KeysInput;
  /** Id of the Location whose keys the new one shares. */
  keys_from?: number;
  name?: string;
};

export function previewS3Location(input: S3LocationInput) {
  return invokeCommand("preview_s3_location", localLocationPreviewSchema, { input });
}

export function addS3Location(input: S3LocationInput) {
  return invokeCommand("add_s3_location", locationSummarySchema, { input });
}

/** Every set of S3 keys in use. The native side sends the ends of the ID, never a key. */
export function listS3Keys() {
  return invokeCommand("list_s3_keys", s3KeySetsSchema);
}

/** Replaces the keys of a Location and of all that share them, once every bucket took them. */
export function replaceS3Keys(input: { location_id: number; keys: S3KeysInput }) {
  return invokeCommand("replace_s3_keys", replaceS3KeysResultSchema, { input });
}

export function getLifecycleState(): Promise<LifecycleState> {
  return invokeCommand("get_lifecycle_state", lifecycleStateSchema);
}

export function confirmClose(): Promise<void> {
  return invokeCommand("confirm_close", z.unknown()).then(() => undefined);
}

/** The OS the app runs on, for per-OS layout and wording. */
export function getPlatform(): Promise<Platform> {
  return invokeCommand("get_platform", platformSchema);
}

/** Where the bundled `nodh` command-line tool is: linked onto `PATH`, or not. */
/** Whether the hourly job that runs scheduled backups is in place. */
export function getScheduleJobStatus(): Promise<ScheduleJobStatus> {
  return invokeCommand("get_schedule_job_status", scheduleJobStatusSchema);
}

/** Adds the hourly job. Returns the new status. */
export function installScheduleJob(): Promise<ScheduleJobStatus> {
  return invokeCommand("install_schedule_job", scheduleJobStatusSchema);
}

/** Removes the hourly job. Flow schedules stay. Returns the new status. */
export function removeScheduleJob(): Promise<ScheduleJobStatus> {
  return invokeCommand("remove_schedule_job", scheduleJobStatusSchema);
}

export function getCliInstallStatus(): Promise<CliInstallStatus> {
  return invokeCommand("get_cli_install_status", cliInstallStatusSchema);
}

/**
 * Puts the bundled tool on `PATH`: a link at `~/.local/bin/nodh`, or on Windows the app
 * folder in the user `PATH`. Never replaces a file it did not make.
 */
export function installCli(): Promise<CliInstallStatus> {
  return invokeCommand("install_cli", cliInstallStatusSchema);
}

/** Removes the link that `installCli` made. The bundled tool stays in the app. */
export function uninstallCli(): Promise<CliInstallStatus> {
  return invokeCommand("uninstall_cli", cliInstallStatusSchema);
}
