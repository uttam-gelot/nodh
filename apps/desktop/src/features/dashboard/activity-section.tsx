import { RefreshCw } from "lucide-react";
import { useMemo } from "react";

import { useRecentRuns } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { Skeleton, SkeletonList } from "@/components/ui/skeleton";
import { bucketRunsByDay, summarizeActivity } from "@/features/dashboard/activity";
import { ActivityChart } from "@/features/dashboard/activity-chart";
import { RecentRuns } from "@/features/dashboard/recent-runs";
import { formatBytes } from "@/lib/format";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";

export const ACTIVITY_DAYS = 30;
export const RECENT_ROWS = 8;

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

/** Backup activity: data copied per day for 30 days, and the latest operations. */
export function ActivitySection({ flows }: { flows: FlowSummary[] }) {
  const runs = useRecentRuns(ACTIVITY_DAYS, RECENT_ROWS);
  const days = useMemo(() => bucketRunsByDay(runs.data ?? [], new Date()), [runs.data]);
  const totals = summarizeActivity(days);
  const summary =
    totals.backups === 0
      ? `No backups in the last ${ACTIVITY_DAYS} days.`
      : `${plural(totals.backups, "backup")} on ${plural(totals.daysWithBackup, "day")}, ${formatBytes(totals.bytes)} copied in the last ${ACTIVITY_DAYS} days.` +
        (totals.failed > 0 ? ` ${plural(totals.failed, "operation")} failed.` : "");

  return (
    <section className="dashboard-section" aria-labelledby="dashboard-activity-heading">
      <div className="dashboard-section__header">
        <h2 id="dashboard-activity-heading">Backup activity</h2>
        {runs.isSuccess ? <p>{summary}</p> : null}
      </div>
      {runs.isPending ? (
        <div className="dashboard-panel dashboard-activity" aria-busy="true">
          <Skeleton className="activity-chart__skeleton" />
          <SkeletonList label="Loading recent operations" count={4} />
        </div>
      ) : runs.isError ? (
        <div className="dashboard-activity__error" role="alert">
          <p>{getUserFacingMessage(runs.error)}</p>
          <Button
            type="button"
            variant="secondary"
            size="small"
            onClick={() => void runs.refetch()}
          >
            <RefreshCw size={14} aria-hidden="true" /> Try Again
          </Button>
        </div>
      ) : (
        <div className="dashboard-panel dashboard-activity">
          <ActivityChart days={days} summary={summary} />
          {runs.data.length === 0 ? (
            <p className="dashboard-activity__empty">
              Operations show here after the first backup.
            </p>
          ) : (
            <RecentRuns runs={runs.data.slice(0, RECENT_ROWS)} flows={flows} />
          )}
        </div>
      )}
    </section>
  );
}
