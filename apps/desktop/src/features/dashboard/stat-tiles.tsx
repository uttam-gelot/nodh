import { useMemo } from "react";

import { useCatalogStats, useRecentRuns } from "@/app/queries";
import { Skeleton } from "@/components/ui/skeleton";
import { ACTIVITY_DAYS, RECENT_ROWS } from "@/features/dashboard/activity-section";
import { bucketRunsByDay, summarizeActivity } from "@/features/dashboard/activity";
import {
  destinationDrives,
  formatPercent,
  totalByState,
  verifiedPercent,
} from "@/features/dashboard/catalog-summary";
import { RelativeTime } from "@/features/flows/relative-time";
import { formatBytes } from "@/lib/format";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { ReactNode } from "react";

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

function Tile({ label, value, detail }: { label: string; value: ReactNode; detail: ReactNode }) {
  return (
    <div className="stat-tiles__tile">
      <dt>{label}</dt>
      <dd>
        <span className="stat-tiles__value">{value}</span>
        <span className="stat-tiles__detail">{detail}</span>
      </dd>
    </div>
  );
}

/**
 * Four numbers: how much is protected, how much of it was checked, whether the drives
 * are here, and whether backups keep running. One bordered row split by dividers, not
 * four cards.
 */
export function StatTiles({ flows }: { flows: FlowSummary[] }) {
  const stats = useCatalogStats();
  const runs = useRecentRuns(ACTIVITY_DAYS, RECENT_ROWS);
  const activity = useMemo(
    () => summarizeActivity(bucketRunsByDay(runs.data ?? [], new Date(), ACTIVITY_DAYS)),
    [runs.data],
  );
  const drives = destinationDrives(flows);

  if (stats.isPending) {
    return <Skeleton className="stat-tiles stat-tiles--loading" />;
  }

  const totals = stats.data ? totalByState(stats.data) : null;
  const verified = stats.data ? verifiedPercent(stats.data) : null;
  const unavailable = "Not available";

  return (
    <dl className="stat-tiles" aria-label="Backup totals">
      <Tile
        label="Protected"
        value={totals ? plural(totals.protected.files, "file") : "–"}
        detail={totals ? formatBytes(totals.protected.bytes) : unavailable}
      />
      <Tile
        label="Verified"
        value={verified === null ? "–" : formatPercent(verified)}
        detail={
          stats.data?.last_verified_at ? (
            <>
              Last check <RelativeTime value={stats.data.last_verified_at} />
            </>
          ) : stats.data ? (
            "Never checked"
          ) : (
            unavailable
          )
        }
      />
      <Tile
        label="Drives"
        value={`${drives.connected} of ${drives.total} connected`}
        detail={
          drives.missing.length === 0
            ? "All connected"
            : `Not connected: ${drives.missing.map((drive) => drive.name).join(", ")}`
        }
      />
      <Tile
        label={`Last ${ACTIVITY_DAYS} days`}
        value={runs.data ? plural(activity.backups, "backup") : "–"}
        detail={runs.data ? `${formatBytes(activity.bytes)} copied` : unavailable}
      />
    </dl>
  );
}
