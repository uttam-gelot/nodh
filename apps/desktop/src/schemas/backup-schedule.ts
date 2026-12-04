import { z } from "zod";

/** The most hours an interval allows: one leap year, as `nodh` checks it. */
export const MAX_SCHEDULE_HOURS = 8784;

/** Weekday names in `backup_schedule` text, Monday first, as `nodh` writes them. */
export const WEEKDAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] as const;
export type Weekday = (typeof WEEKDAYS)[number];

/**
 * When a Flow backs up on its own: the parsed `backup_schedule` setting.
 *
 * Hours of the day are whole hours, local time. The operating-system job starts at the
 * start of each hour, so minutes could not be kept more closely than that.
 */
export type BackupSchedule =
  | { kind: "off" }
  | { kind: "every"; hours: number }
  | { kind: "daily"; hour: number }
  | { kind: "weekly"; days: Weekday[]; hour: number }
  | { kind: "connect"; minGapHours: number };

export type BackupScheduleKind = BackupSchedule["kind"];

function parseHours(text: string): number | null {
  if (!/^\d+$/.test(text)) return null;
  const hours = Number(text);
  return hours >= 1 && hours <= MAX_SCHEDULE_HOURS ? hours : null;
}

function parseHour(text: string): number | null {
  if (!/^\d{1,2}$/.test(text)) return null;
  const hour = Number(text);
  return hour <= 23 ? hour : null;
}

function parseDays(text: string): Weekday[] | null {
  const names = text.split(",");
  if (!names.every((name): name is Weekday => (WEEKDAYS as readonly string[]).includes(name))) {
    return null;
  }
  return WEEKDAYS.filter((day) => names.includes(day));
}

/**
 * Reads `backup_schedule` text the same way `nodh` does. Returns null for text `nodh`
 * would reject, so a hand-edited catalog cannot crash the screen.
 */
export function parseBackupSchedule(text: string): BackupSchedule | null {
  if (text === "off") return { kind: "off" };
  const parts = text.split(":");
  const [kind, first = "", second = ""] = parts;
  const rest = parts.slice(1);
  if (kind === "every" && rest.length === 1) {
    const hours = parseHours(first);
    return hours === null ? null : { kind, hours };
  }
  if (kind === "daily" && rest.length === 1) {
    const hour = parseHour(first);
    return hour === null ? null : { kind, hour };
  }
  if (kind === "weekly" && rest.length === 2) {
    const days = parseDays(first);
    const hour = parseHour(second);
    return days === null || days.length === 0 || hour === null ? null : { kind, days, hour };
  }
  if (kind === "connect" && rest.length === 1) {
    const minGapHours = parseHours(first);
    return minGapHours === null ? null : { kind, minGapHours };
  }
  return null;
}

/** The canonical text `nodh` stores, the inverse of {@link parseBackupSchedule}. */
export function formatBackupSchedule(schedule: BackupSchedule): string {
  switch (schedule.kind) {
    case "off":
      return "off";
    case "every":
      return `every:${schedule.hours}`;
    case "daily":
      return `daily:${schedule.hour}`;
    case "weekly":
      return `weekly:${WEEKDAYS.filter((day) => schedule.days.includes(day)).join(",")}:${schedule.hour}`;
    case "connect":
      return `connect:${schedule.minGapHours}`;
  }
}

/**
 * The conditions a scheduled backup checks before it starts. Unset everywhere means
 * back up on battery, and catch up on a missed daily or weekly time.
 */
export const scheduleConditionsSchema = z.object({
  skip_on_battery: z.boolean(),
  catch_up: z.boolean(),
});

/** What a schedule uses when nothing sets the conditions. */
export const DEFAULT_SCHEDULE_CONDITIONS: ScheduleConditions = {
  skip_on_battery: false,
  catch_up: true,
};

/**
 * `backup_schedule` at each scope, the schedule that applies, and when this Flow runs
 * next. A missing value everywhere means the schedule is off, so `effective` is null
 * and `effective_source` is `default`. `conditions` are the ones that apply.
 */
export const backupScheduleSettingsSchema = z.object({
  flow_override: z.string().nullable(),
  location_override: z.string().nullable(),
  global_value: z.string().nullable(),
  effective: z.string().nullable(),
  effective_source: z.enum(["flow", "location", "global", "default"]),
  last_attempt_at: z.string().nullable(),
  next_due_at: z.string().nullable(),
  present: z.boolean(),
  conditions: scheduleConditionsSchema,
  /** The conditions without the Flow's own values: what "use the default" gives. */
  inherited_conditions: scheduleConditionsSchema,
});

/** The default schedule in Settings. `value` is null when none is set: off. */
export const globalBackupScheduleSchema = z.object({
  value: z.string().nullable(),
  conditions: scheduleConditionsSchema,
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
export type ScheduleConditions = z.infer<typeof scheduleConditionsSchema>;
export type GlobalBackupSchedule = z.infer<typeof globalBackupScheduleSchema>;
export type ScheduleJobState = z.infer<typeof scheduleJobStateSchema>;
export type ScheduleJobStatus = z.infer<typeof scheduleJobStatusSchema>;
