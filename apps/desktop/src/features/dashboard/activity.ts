import type { FlowRunSummary } from "@/schemas/flow-runs";

/** One day of the activity chart. */
export type ActivityDay = {
  /** Local calendar date, "YYYY-MM-DD". Stable across refreshes, so it is the React key. */
  key: string;
  date: Date;
  /** Bytes copied by backups that started on this day. */
  bytes: number;
  backups: number;
  /** Operations of any kind that failed on this day. */
  failed: number;
};

function localDayKey(date: Date) {
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

/**
 * Splits operations into the last `days` calendar days in the local time zone, oldest
 * first, today last. A day with no backup has `backups: 0`, so a gap in the schedule
 * shows as a gap in the chart. Operations older than the first day are ignored.
 */
export function bucketRunsByDay(runs: FlowRunSummary[], now: Date, days = 30): ActivityDay[] {
  const buckets: ActivityDay[] = [];
  const index = new Map<string, ActivityDay>();
  for (let offset = days - 1; offset >= 0; offset -= 1) {
    const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() - offset);
    const day: ActivityDay = { key: localDayKey(date), date, bytes: 0, backups: 0, failed: 0 };
    buckets.push(day);
    index.set(day.key, day);
  }

  for (const run of runs) {
    const started = new Date(run.started_at);
    if (Number.isNaN(started.getTime())) continue;
    const day = index.get(localDayKey(started));
    if (!day) continue;
    if (run.kind === "backup") {
      day.backups += 1;
      day.bytes += Math.max(run.bytes, 0);
    }
    if (run.status === "failed") day.failed += 1;
  }

  return buckets;
}

/** Totals for the chart's one-sentence summary and the "Last 30 days" tile. */
export function summarizeActivity(days: ActivityDay[]) {
  return days.reduce(
    (total, day) => ({
      bytes: total.bytes + day.bytes,
      backups: total.backups + day.backups,
      failed: total.failed + day.failed,
      daysWithBackup: total.daysWithBackup + (day.backups > 0 ? 1 : 0),
    }),
    { bytes: 0, backups: 0, failed: 0, daysWithBackup: 0 },
  );
}
