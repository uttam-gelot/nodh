import { z } from "zod";

export const backupProgressSchema = z.object({
  operation_id: z.string().min(1),
  flow_id: z.number().int(),
  phase: z.string().min(1),
  files_done: z.number().int().nonnegative(),
  files_known: z.number().int().nonnegative(),
  bytes_done: z.number().int().nonnegative(),
  bytes_known: z.number().int().nonnegative(),
  total_known: z.boolean(),
  percent: z.number().int().min(0).max(100).nullable(),
  current_path: z.string().nullable(),
});

export const backupRunResultSchema = z.object({
  operation_id: z.string().min(1),
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  status: z.enum(["complete", "no_changes", "partial_failure", "stopped", "failed", "diverged"]),
  message: z.string().min(1),
  files_copied: z.number().int().nonnegative(),
  bytes_copied: z.number().int().nonnegative(),
  files_seen: z.number().int().nonnegative(),
  files_failed: z.number().int().nonnegative(),
  failed_paths: z.array(z.string()),
  warnings: z.array(z.string()),
});

export type BackupProgress = z.infer<typeof backupProgressSchema>;
export type BackupRunResult = z.infer<typeof backupRunResultSchema>;

export const verifyIssueSchema = z.object({
  path: z.string(),
  kind: z.enum(["mismatched", "missing", "unreadable"]),
  reason: z.string().min(1),
});

export const verifyRunResultSchema = z.object({
  operation_id: z.string().min(1),
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  status: z.enum(["passed", "failed", "partial", "stopped"]),
  message: z.string().min(1),
  files_verified: z.number().int().nonnegative(),
  bytes_hashed: z.number().int().nonnegative(),
  files_checked: z.number().int().nonnegative(),
  mismatched: z.number().int().nonnegative(),
  missing: z.number().int().nonnegative(),
  failed_paths: z.array(verifyIssueSchema),
  warnings: z.array(z.string()),
});

export type VerifyIssue = z.infer<typeof verifyIssueSchema>;
export type VerifyRunResult = z.infer<typeof verifyRunResultSchema>;

export const restoreRunResultSchema = z.object({
  operation_id: z.string().min(1),
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  status: z.enum(["complete", "partial_failure", "stopped", "failed"]),
  message: z.string().min(1),
  target_path: z.string().min(1),
  restored: z.number().int().nonnegative(),
  bytes_restored: z.number().int().nonnegative(),
  skipped: z.number().int().nonnegative(),
  mismatched: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
  failed_paths: z.array(z.string()),
  warnings: z.array(z.string()),
});

export type RestoreRunResult = z.infer<typeof restoreRunResultSchema>;

export const pruneCandidateSchema = z.object({
  path: z.string(),
  bytes: z.number().int().nonnegative(),
});

export const prunePreviewSchema = z.object({
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  older_than_days: z.number().int().positive(),
  candidate_count: z.number().int().nonnegative(),
  bytes_recoverable: z.number().int().nonnegative(),
  candidates: z.array(pruneCandidateSchema),
  truncated: z.boolean(),
  warnings: z.array(z.string()),
});

export const pruneRunResultSchema = z.object({
  operation_id: z.string().min(1),
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  status: z.enum(["complete", "partial_failure", "stopped", "failed"]),
  message: z.string().min(1),
  older_than_days: z.number().int().positive(),
  pruned: z.number().int().nonnegative(),
  bytes_freed: z.number().int().nonnegative(),
  skipped_stale: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
  failed_paths: z.array(z.string()),
  warnings: z.array(z.string()),
});

export type PruneCandidate = z.infer<typeof pruneCandidateSchema>;
export type PrunePreview = z.infer<typeof prunePreviewSchema>;
export type PruneRunResult = z.infer<typeof pruneRunResultSchema>;

export const deleteSourceCandidateSchema = z.object({
  path: z.string(),
  bytes: z.number().int().nonnegative(),
});

export const deleteSourcePreviewSchema = z.object({
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  older_than_days: z.number().int().positive(),
  candidate_count: z.number().int().nonnegative(),
  bytes_recoverable: z.number().int().nonnegative(),
  candidates: z.array(deleteSourceCandidateSchema),
  truncated: z.boolean(),
  skipped_changed: z.number().int().nonnegative(),
  skipped_gone: z.number().int().nonnegative(),
  warnings: z.array(z.string()),
});

/** A source file a delete-source pass left in place on purpose, and why. */
export const deleteSourceKeptFileSchema = z.object({
  path: z.string(),
  reason: z.string(),
});

export const deleteSourceRunResultSchema = z.object({
  operation_id: z.string().min(1),
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  status: z.enum(["complete", "partial_failure", "stopped", "failed"]),
  message: z.string().min(1),
  older_than_days: z.number().int().positive(),
  mode: z.enum(["trash", "permanent"]),
  deleted: z.number().int().nonnegative(),
  bytes_freed: z.number().int().nonnegative(),
  skipped_stale: z.number().int().nonnegative(),
  skipped_unsafe: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
  failed_paths: z.array(z.string()),
  kept: z.array(deleteSourceKeptFileSchema),
  warnings: z.array(z.string()),
});

export const deleteSourceDaysSettingsSchema = z.object({
  flow_override: z.number().int().positive().nullable(),
  location_override: z.number().int().positive().nullable(),
  global_value: z.number().int().positive().nullable(),
  effective: z.number().int().positive().nullable(),
  effective_source: z.enum(["flow", "location", "global", "none"]),
});

export type DeleteSourceCandidate = z.infer<typeof deleteSourceCandidateSchema>;
export type DeleteSourcePreview = z.infer<typeof deleteSourcePreviewSchema>;
export type DeleteSourceRunResult = z.infer<typeof deleteSourceRunResultSchema>;
export type DeleteSourceDaysSettings = z.infer<typeof deleteSourceDaysSettingsSchema>;

export const pruneDaysSettingsSchema = z.object({
  flow_override: z.number().int().positive().nullable(),
  location_override: z.number().int().positive().nullable(),
  global_value: z.number().int().positive().nullable(),
  effective: z.number().int().positive().nullable(),
  effective_source: z.enum(["flow", "location", "global", "none"]),
});

export type PruneDaysSettings = z.infer<typeof pruneDaysSettingsSchema>;

export const stopBehaviorSettingsSchema = z.object({
  flow_override: z.enum(["after_current_file"]).nullable(),
  location_override: z.enum(["after_current_file"]).nullable(),
  global_value: z.enum(["after_current_file"]).nullable(),
  effective: z.enum(["after_current_file"]),
  effective_source: z.enum(["flow", "location", "global", "default"]),
});

export type StopBehaviorSettings = z.infer<typeof stopBehaviorSettingsSchema>;

export const advancedSettingValueSchema = z.object({
  flow_override: z.string().nullable(),
  location_override: z.string().nullable(),
  global_value: z.string().nullable(),
  effective: z.string().nullable(),
  effective_source: z.enum(["flow", "location", "global", "default", "none"]),
});

export type AdvancedSettingValue = z.infer<typeof advancedSettingValueSchema>;

export const advancedBackupSettingsSchema = z.object({
  writers: advancedSettingValueSchema,
  files_cache: advancedSettingValueSchema,
  ignore_inode: advancedSettingValueSchema,
  clone_files: advancedSettingValueSchema,
  durability: advancedSettingValueSchema,
});

export type AdvancedBackupSettings = z.infer<typeof advancedBackupSettingsSchema>;

export const advancedBackupOverridesSchema = z.object({
  writers: z.string().nullable(),
  files_cache: z.string().nullable(),
  ignore_inode: z.string().nullable(),
  clone_files: z.string().nullable(),
  durability: z.string().nullable(),
});

export type AdvancedBackupOverrides = z.infer<typeof advancedBackupOverridesSchema>;

export const reindexPreviewSchema = z.object({
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  existing_rows: z.number().int().nonnegative(),
});

export const reindexRunResultSchema = z.object({
  operation_id: z.string().min(1),
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  status: z.enum(["complete", "partial_failure", "stopped", "failed"]),
  message: z.string().min(1),
  allow_unreachable_source: z.boolean(),
  seeded_from_snapshot: z.number().int().nonnegative(),
  reconstructed: z.number().int().nonnegative(),
  source_confirmed: z.number().int().nonnegative(),
  degraded: z.number().int().nonnegative(),
  skipped_foreign: z.number().int().nonnegative(),
  bytes_hashed: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
  failed_paths: z.array(z.string()),
  warnings: z.array(z.string()),
});

export type ReindexPreview = z.infer<typeof reindexPreviewSchema>;
export type ReindexRunResult = z.infer<typeof reindexRunResultSchema>;

export const autoBackupTargetSchema = z.object({
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  source_name: z.string().min(1),
  destination_name: z.string().min(1),
  destination_type: z.enum(["folder", "external_drive", "s3"]),
  destination_target: z.string().min(1),
  mount_path: z.string().min(1),
  volume_id_mismatch: z.boolean(),
  warnings: z.array(z.string()),
});

export const autoBackupSkipSchema = z.object({
  label: z.string().min(1),
  reason: z.string().min(1),
  target: z.string().nullable(),
});

export const autoBackupPreviewSchema = z.object({
  targets: z.array(autoBackupTargetSchema),
  skipped: z.array(autoBackupSkipSchema),
  mounted_devices: z.number().int().nonnegative(),
  runnable_flows: z.number().int().nonnegative(),
});

export const autoBackupFlowResultSchema = z.object({
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  status: z.enum(["complete", "no_changes", "partial_failure", "stopped", "failed", "skipped"]),
  message: z.string().min(1),
  files_copied: z.number().int().nonnegative(),
  bytes_copied: z.number().int().nonnegative(),
  files_seen: z.number().int().nonnegative(),
  files_failed: z.number().int().nonnegative(),
  warnings: z.array(z.string()),
});

export const autoBackupResultSchema = z.object({
  operation_id: z.string().min(1),
  status: z.enum(["success", "partial_success", "failed", "skipped"]),
  message: z.string().min(1),
  attempted: z.number().int().nonnegative(),
  succeeded: z.number().int().nonnegative(),
  skipped: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
  flows: z.array(autoBackupFlowResultSchema),
});

export type AutoBackupTarget = z.infer<typeof autoBackupTargetSchema>;
export type AutoBackupSkip = z.infer<typeof autoBackupSkipSchema>;
export type AutoBackupPreview = z.infer<typeof autoBackupPreviewSchema>;
export type AutoBackupFlowResult = z.infer<typeof autoBackupFlowResultSchema>;
export type AutoBackupResult = z.infer<typeof autoBackupResultSchema>;

export const checkChangesEntrySchema = z.object({
  path: z.string(),
  kind: z.enum(["file", "folder", "symlink", "fifo", "socket", "device"]).nullable(),
  bytes: z.number().int().nonnegative().nullable(),
});

export const checkChangesGroupSchema = z.object({
  action: z.enum([
    "new",
    "changed",
    "replace",
    "metadata_only",
    "retry",
    "gone_from_source",
    "unchanged",
  ]),
  label: z.string().min(1),
  count: z.number().int().nonnegative(),
  entries: z.array(checkChangesEntrySchema),
});

export const checkChangesPreviewSchema = z.object({
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  destination_available: z.boolean(),
  limited_reason: z.string().nullable(),
  files_to_copy: z.number().int().nonnegative(),
  bytes_to_copy: z.number().int().nonnegative(),
  metadata_only: z.number().int().nonnegative(),
  gone_from_source: z.number().int().nonnegative(),
  unchanged: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
  groups: z.array(checkChangesGroupSchema),
  warnings: z.array(z.string()),
});

export type CheckChangesEntry = z.infer<typeof checkChangesEntrySchema>;
export type CheckChangesGroup = z.infer<typeof checkChangesGroupSchema>;
export type CheckChangesPreview = z.infer<typeof checkChangesPreviewSchema>;

/** `verify_all_days` at each scope, the schedule that applies, and the last full verify. */
export const verifyAllSettingsSchema = z.object({
  flow_override: z.string().nullable(),
  location_override: z.string().nullable(),
  global_value: z.string().nullable(),
  effective_days: z.number().int().positive().nullable(),
  effective_source: z.enum(["flow", "location", "global", "default"]),
  last_full_verify_at: z.string().nullable(),
  due: z.boolean(),
});

export type VerifyAllSettings = z.infer<typeof verifyAllSettingsSchema>;
