import {
  WEEKDAYS,
  type BackupSchedule,
  type BackupScheduleKind,
  type ScheduleConditions,
  type Weekday,
} from "@/schemas/backup-schedule";

export const DAY_NAMES: Record<Weekday, { short: string; long: string }> = {
  mon: { short: "Mon", long: "Monday" },
  tue: { short: "Tue", long: "Tuesday" },
  wed: { short: "Wed", long: "Wednesday" },
  thu: { short: "Thu", long: "Thursday" },
  fri: { short: "Fri", long: "Friday" },
  sat: { short: "Sat", long: "Saturday" },
  sun: { short: "Sun", long: "Sunday" },
};

export const WORKDAYS: Weekday[] = ["mon", "tue", "wed", "thu", "fri"];
export const WEEKEND: Weekday[] = ["sat", "sun"];

/** The names the schedule menu gives each kind. */
export const KIND_LABELS: Record<BackupScheduleKind, string> = {
  off: "Manually",
  every: "Every few hours",
  daily: "Every day",
  weekly: "On chosen days",
  connect: "When the drive connects",
};

/** "21:00" or "9:00 PM", as this computer's locale writes an hour. */
export function formatHourOfDay(hour: number) {
  return new Date(2000, 0, 1, hour).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });
}

/** "Every hour", "Every 6 hours", "Every 2 days". Counted from the last backup. */
export function intervalText(hours: number) {
  if (hours === 1) return "Every hour";
  if (hours >= 48 && hours % 24 === 0) return `Every ${hours / 24} days`;
  return `Every ${hours} hours`;
}

/** "Once an hour", "Once a day", "Once every 3 days": the shortest gap on connect. */
export function gapText(hours: number) {
  if (hours === 1) return "Once an hour";
  if (hours === 24) return "Once a day";
  if (hours === 168) return "Once a week";
  if (hours >= 48 && hours % 24 === 0) return `Once every ${hours / 24} days`;
  return `Once every ${hours} hours`;
}

function sameDays(days: Weekday[], set: Weekday[]) {
  return days.length === set.length && set.every((day) => days.includes(day));
}

/** "Weekdays", "Weekends", "Every day", or "Mon, Wed and Fri". */
export function daysText(days: Weekday[]) {
  if (days.length === 7) return "Every day";
  if (sameDays(days, WORKDAYS)) return "Weekdays";
  if (sameDays(days, WEEKEND)) return "Weekends";
  const picked = WEEKDAYS.filter((day) => days.includes(day));
  const [only] = picked;
  if (picked.length === 1 && only) return `${DAY_NAMES[only].long}s`;
  const names = picked.map((day) => DAY_NAMES[day].short);
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** The short name of a schedule, as a settings row shows it: "Weekdays at 21:00". */
export function scheduleText(schedule: BackupSchedule) {
  switch (schedule.kind) {
    case "off":
      return "Manually";
    case "every":
      return intervalText(schedule.hours);
    case "daily":
      return `Every day at ${formatHourOfDay(schedule.hour)}`;
    case "weekly":
      return `${daysText(schedule.days)} at ${formatHourOfDay(schedule.hour)}`;
    case "connect":
      return `When the drive connects, ${gapText(schedule.minGapHours).toLowerCase()} at most`;
  }
}

/**
 * The conditions that matter for this schedule, as short sentences. Catch-up only
 * changes a daily or weekly time, so other kinds do not mention it.
 */
export function conditionsText(schedule: BackupSchedule, conditions: ScheduleConditions) {
  if (schedule.kind === "off") return [];
  const lines = [
    conditions.skip_on_battery ? "Waits for power on battery." : "Also runs on battery.",
  ];
  if (schedule.kind === "daily" || schedule.kind === "weekly") {
    lines.push(
      conditions.catch_up
        ? "A missed time runs when the computer is on again."
        : "A missed time waits for the next one.",
    );
  }
  return lines;
}

const HOUR_MS = 3_600_000;

/** The next local whole hour at or after a time. Some time zones are not a whole hour from UTC. */
function startOfNextHour(time: number) {
  const date = new Date(time);
  date.setMinutes(0, 0, 0);
  return date.getTime() < time ? date.getTime() + HOUR_MS : date.getTime();
}

/** Monday is 0, as in {@link WEEKDAYS}. */
function weekdayOf(date: Date): Weekday {
  // The index is always 0 to 6, so the lookup always finds a day.
  return WEEKDAYS[(date.getDay() + 6) % 7] as Weekday;
}

/**
 * The next times a schedule starts a backup, in this computer's time zone.
 *
 * The scheduled job runs at the start of each hour, so an interval rounds up to the
 * next whole hour. A drive-connect or manual schedule has no fixed times.
 */
export function upcomingRuns(
  schedule: BackupSchedule,
  { now, lastAttempt }: { now: Date; lastAttempt: Date | null },
  count = 3,
): Date[] {
  switch (schedule.kind) {
    case "off":
    case "connect":
      return [];
    case "every": {
      const step = schedule.hours * HOUR_MS;
      const due = lastAttempt ? lastAttempt.getTime() + step : now.getTime();
      const first = startOfNextHour(Math.max(due, now.getTime()));
      return Array.from({ length: count }, (_, index) => new Date(first + index * step));
    }
    case "daily":
    case "weekly": {
      const days = schedule.kind === "weekly" ? schedule.days : WEEKDAYS;
      const runs: Date[] = [];
      for (let offset = 0; runs.length < count && offset < 15; offset += 1) {
        const slot = new Date(
          now.getFullYear(),
          now.getMonth(),
          now.getDate() + offset,
          schedule.hour,
        );
        if (slot > now && days.includes(weekdayOf(slot))) runs.push(slot);
      }
      return runs;
    }
  }
}

function dayDistance(from: Date, to: Date) {
  const start = new Date(from.getFullYear(), from.getMonth(), from.getDate());
  const end = new Date(to.getFullYear(), to.getMonth(), to.getDate());
  return Math.round((end.getTime() - start.getTime()) / (24 * HOUR_MS));
}

/** "Today, 21:00", "Tomorrow, 09:00" or "Mon 8 Dec, 21:00". */
export function runTimeText(run: Date, now: Date) {
  const time = run.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  const distance = dayDistance(now, run);
  if (distance === 0) return `Today, ${time}`;
  if (distance === 1) return `Tomorrow, ${time}`;
  const day = run.toLocaleDateString(undefined, {
    weekday: "short",
    day: "numeric",
    month: "short",
  });
  return `${day}, ${time}`;
}
