import { z } from "zod";

/** The most hours a schedule allows: one leap year, as `nodh` checks it. */
export const MAX_BACKUP_EVERY_HOURS = 8784;

/**
 * `backup_every_hours` at each scope, the schedule that applies, and when this Flow runs
 * next. A missing value everywhere means the schedule is off, so `effective_hours` is
 * null and `effective_source` is `default`.
 */
export const backupScheduleSettingsSchema = z.object({
  flow_override: z.string().nullable(),
  location_override: z.string().nullable(),
  global_value: z.string().nullable(),
  effective_hours: z.number().int().positive().max(MAX_BACKUP_EVERY_HOURS).nullable(),
  effective_source: z.enum(["flow", "location", "global", "default"]),
  last_attempt_at: z.string().nullable(),
  next_due_at: z.string().nullable(),
  present: z.boolean(),
});

/**
 * Whether the hourly job that runs scheduled backups is in place. `unavailable` means
 * this build has no bundled command-line tool for the job to start, or the OS has no
 * job yet (Windows).
 */
export const scheduleJobStateSchema = z.enum(["unavailable", "off", "on"]);

export const scheduleJobStatusSchema = z.object({
  state: scheduleJobStateSchema,
});

export type BackupScheduleSettings = z.infer<typeof backupScheduleSettingsSchema>;
export type ScheduleJobState = z.infer<typeof scheduleJobStateSchema>;
export type ScheduleJobStatus = z.infer<typeof scheduleJobStatusSchema>;
