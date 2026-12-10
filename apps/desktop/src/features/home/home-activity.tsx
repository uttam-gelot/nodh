import type { CSSProperties } from "react";

import { useBackupOperationStore } from "@/app/backup-operations";
import { useRecentRuns } from "@/app/queries";
import { RelativeTime } from "@/features/flows/relative-time";
import { dailyRuns, latestBackup, liveCopies } from "@/features/home/home-map";
import { cn } from "@/lib/utils";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/** Days of history to ask for, the fewest runs to ask for, and how many days the rhythm spans. */
const ACTIVITY_DAYS = 30;
const MIN_RUNS = 5;
const RHYTHM_DAYS = 14;

function flowName(flows: FlowSummary[], flowId: number) {
  return flows.find((flow) => flow.id === flowId)?.name ?? "Removed Flow";
}

/**
 * What is happening now: the copy in progress with its count and bar, or, when nothing
 * runs, when the last copy finished. It answers "is it working?" without leaving Home.
 */
export function HomeNow({ flows }: { flows: FlowSummary[] }) {
  const activeByFlow = useBackupOperationStore((state) => state.activeByFlow);
  const runs = useRecentRuns(ACTIVITY_DAYS, MIN_RUNS);
  const copies = liveCopies(activeByFlow);
  const first = copies[0];

  if (first) {
    const counted = first.total_known
      ? `${first.files_done.toLocaleString()} of ${first.files_known.toLocaleString()} files`
      : `${first.files_done.toLocaleString()} files so far`;
    const more = copies.length > 1 ? ` · ${copies.length - 1} more waiting` : "";
    return (
      <div className="home-now home-now--live" role="status">
        <strong>Copying {flowName(flows, first.flow_id)}</strong>
        <small>
          {counted}
          {more}
        </small>
        <div
          className="home-now__bar"
          role="progressbar"
          aria-label={`Copying ${flowName(flows, first.flow_id)}`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={first.percent ?? undefined}
        >
          <span
            className={first.percent === null ? "home-now__fill--unknown" : undefined}
            style={first.percent === null ? undefined : { width: `${first.percent}%` }}
          />
        </div>
      </div>
    );
  }

  const last = latestBackup(runs.data ?? []);
  if (!last) return null;
  return (
    <div className="home-now">
      <strong>
        Last copy <RelativeTime value={last.finished_at ?? last.started_at} />
      </strong>
      <small>{flowName(flows, last.flow_id)}</small>
    </div>
  );
}

function dayLabel(date: Date) {
  return date.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
}

/**
 * Runs per day over the last two weeks, as bars. A day without a run shows as a gap, so a
 * week nothing was copied is easy to see. A panel beside the hub; it hides when Home is short.
 */
export function HomeRhythm() {
  const runs = useRecentRuns(ACTIVITY_DAYS, MIN_RUNS);
  if (!runs.data || runs.data.length === 0) return null;
  const days = dailyRuns(runs.data, RHYTHM_DAYS, new Date());
  const tallest = Math.max(1, ...days.map((day) => day.ok + day.trouble));
  const total = days.reduce((sum, day) => sum + day.ok + day.trouble, 0);
  const trouble = days.reduce((sum, day) => sum + day.trouble, 0);
  const quiet = days.filter((day) => day.ok + day.trouble === 0).length;

  return (
    <section className="home-panel home-rhythm" aria-label={`Runs in the last ${RHYTHM_DAYS} days`}>
      <header className="home-panel__head">
        <h2>Last {RHYTHM_DAYS} days</h2>
        <small>
          {total.toLocaleString()} {total === 1 ? "run" : "runs"}
          {trouble > 0 ? ` · ${trouble.toLocaleString()} did not finish` : null}
          {quiet > 0 ? ` · ${quiet} quiet ${quiet === 1 ? "day" : "days"}` : null}
        </small>
      </header>
      <ol className="home-rhythm__days">
        {days.map((day, index) => {
          const count = day.ok + day.trouble;
          const today = index === days.length - 1;
          const label = `${today ? "Today" : dayLabel(day.date)}: ${
            count === 0 ? "no runs" : `${count} ${count === 1 ? "run" : "runs"}`
          }${day.trouble > 0 ? `, ${day.trouble} did not finish` : ""}`;
          return (
            <li
              key={day.date.toDateString()}
              className={cn("home-rhythm__day", today && "is-today", count === 0 && "is-quiet")}
              title={label}
              aria-label={label}
            >
              <span
                className="home-rhythm__bar"
                style={{ "--share": count / tallest } as CSSProperties}
              >
                {day.trouble > 0 ? (
                  <span
                    className="home-rhythm__trouble"
                    style={{ height: `${(day.trouble / count) * 100}%` }}
                  />
                ) : null}
              </span>
              <span className="home-rhythm__label" aria-hidden="true">
                {day.date.toLocaleDateString(undefined, { weekday: "narrow" })}
              </span>
            </li>
          );
        })}
      </ol>
    </section>
  );
}
