import type { CSSProperties } from "react";

import { Tooltip } from "@/components/ui/tooltip";
import type { ActivityDay } from "@/features/dashboard/activity";
import { formatBytes } from "@/lib/format";

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

function dayLabel(date: Date) {
  return date.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" });
}

function dayText(day: ActivityDay) {
  if (day.backups === 0 && day.failed === 0) return "No backup";
  const parts = [`${plural(day.backups, "backup")}, ${formatBytes(day.bytes)} copied`];
  if (day.failed > 0) parts.push(`${plural(day.failed, "operation")} failed`);
  return parts.join(". ");
}

/** A bar with some height even for a backup that copied nothing, so the day reads "ran". */
const MIN_BAR_PERCENT = 4;

function barPercent(day: ActivityDay, max: number) {
  if (day.backups === 0) return 0;
  if (max === 0) return MIN_BAR_PERCENT;
  return Math.max((day.bytes / max) * 100, MIN_BAR_PERCENT);
}

/**
 * Data copied per day. A day without a backup has no bar, so a gap in the schedule shows
 * as a gap here. A failed day gets a red cap and a ✕, not only a color.
 *
 * The picture is `role="img"` with a one-sentence label. Screen readers get the same
 * numbers from a hidden table instead of 30 unlabeled bars.
 */
export function ActivityChart({ days, summary }: { days: ActivityDay[]; summary: string }) {
  const max = days.reduce((largest, day) => Math.max(largest, day.bytes), 0);
  const first = days[0];

  return (
    <figure className="activity-chart">
      <div className="activity-chart__plot" role="img" aria-label={summary}>
        <span className="activity-chart__max" aria-hidden="true">
          {max > 0 ? formatBytes(max) : ""}
        </span>
        <div className="activity-chart__bars">
          {days.map((day, index) => (
            <Tooltip
              key={day.key}
              content={
                <>
                  <strong>{dayLabel(day.date)}</strong>
                  <br />
                  {dayText(day)}
                </>
              }
            >
              <span
                className="activity-chart__day"
                data-failed={day.failed > 0 || undefined}
                style={
                  {
                    "--bar": `${barPercent(day, max)}%`,
                    "--i": index,
                  } as CSSProperties
                }
              >
                {day.failed > 0 ? (
                  <span className="activity-chart__fail" aria-hidden="true">
                    ✕
                  </span>
                ) : null}
                <span className="activity-chart__bar" />
              </span>
            </Tooltip>
          ))}
        </div>
      </div>
      <figcaption className="activity-chart__axis" aria-hidden="true">
        <span>{first ? dayLabel(first.date) : ""}</span>
        <span>Today</span>
      </figcaption>
      <table className="sr-only">
        <caption>Backups per day</caption>
        <thead>
          <tr>
            <th scope="col">Day</th>
            <th scope="col">Result</th>
          </tr>
        </thead>
        <tbody>
          {days.map((day) => (
            <tr key={day.key}>
              <th scope="row">{dayLabel(day.date)}</th>
              <td>{dayText(day)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}
