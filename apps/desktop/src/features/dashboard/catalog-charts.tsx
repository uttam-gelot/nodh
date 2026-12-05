import { RefreshCw } from "lucide-react";

import { useCatalogStats } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { SegmentBar, type Segment } from "@/components/ui/segment-bar";
import { Skeleton } from "@/components/ui/skeleton";
import { CATEGORY_LABELS, totalByState } from "@/features/dashboard/catalog-summary";
import { getUserFacingMessage } from "@/lib/errors";
import { formatBytes } from "@/lib/format";
import type { CatalogStats, FileCategory, StatTotal } from "@/schemas/catalog-stats";

function detail({ files, bytes }: StatTotal) {
  return `${files.toLocaleString()} ${files === 1 ? "file" : "files"} · ${formatBytes(bytes)}`;
}

/**
 * C3: every file by state. State colors mean the same here as everywhere in the app.
 * Each part that Browse can filter links to Browse with that filter.
 */
function healthSegments(stats: CatalogStats): Segment[] {
  const totals = totalByState(stats);
  return [
    { key: "verified", label: "Verified", total: totals.verified, color: "var(--success)" },
    {
      key: "copied",
      label: "Copied, not yet verified",
      total: totals.copied,
      color: "var(--running)",
    },
    {
      key: "pending",
      label: "Waiting to copy",
      total: totals.pending,
      color: "var(--border-strong)",
      to: "/files?state=in_progress&view=list",
    },
    {
      key: "failed",
      label: "Failed",
      total: totals.failed,
      color: "var(--danger)",
      to: "/files?state=failed&view=list",
    },
    {
      key: "gone",
      label: "Gone from source, copy kept",
      total: totals.deletedFromSource,
      color: "var(--muted-foreground)",
      to: "/files?state=deleted_from_source&view=list",
    },
  ].map(({ total, ...segment }) => ({ ...segment, value: total.files, detail: detail(total) }));
}

/** C4 colors, in fixed order. "Other" is neutral, so it never reads as a category. */
const CATEGORY_COLORS: Record<FileCategory, string> = {
  photos: "var(--chart-1)",
  videos: "var(--chart-2)",
  documents: "var(--chart-3)",
  music: "var(--chart-4)",
  code: "var(--chart-5)",
  archives: "var(--chart-6)",
  other: "var(--border-strong)",
};

function typeSegments(stats: CatalogStats): Segment[] {
  return stats.categories.map((category) => ({
    key: category.category,
    label: CATEGORY_LABELS[category.category],
    value: category.bytes,
    color: CATEGORY_COLORS[category.category],
    detail: detail(category),
  }));
}

/** C3 and C4: what state the backed-up files are in, and what kind of files they are. */
export function CatalogCharts() {
  const stats = useCatalogStats();

  return (
    <section className="dashboard-section" aria-labelledby="dashboard-files-heading">
      <div className="dashboard-section__header">
        <h2 id="dashboard-files-heading">What is backed up</h2>
        <p>Read from the catalog. Works with the drives unplugged.</p>
      </div>
      {stats.isPending ? (
        <div className="dashboard-panel" aria-busy="true">
          <Skeleton className="catalog-charts__skeleton" />
          <Skeleton className="catalog-charts__skeleton" />
        </div>
      ) : stats.isError ? (
        <div className="dashboard-activity__error" role="alert">
          <p>{getUserFacingMessage(stats.error)}</p>
          <Button
            type="button"
            variant="secondary"
            size="small"
            onClick={() => void stats.refetch()}
          >
            <RefreshCw size={14} aria-hidden="true" /> Try Again
          </Button>
        </div>
      ) : stats.data.categories.length === 0 ? (
        <p className="dashboard-panel dashboard-activity__empty">
          Totals show here after the first backup copies files.
        </p>
      ) : (
        <div className="dashboard-panel catalog-charts">
          <div className="catalog-charts__chart">
            <h3>Health</h3>
            <SegmentBar label="Files by state" segments={healthSegments(stats.data)} />
          </div>
          <div className="catalog-charts__chart">
            <h3>By type</h3>
            <SegmentBar label="Protected files by type" segments={typeSegments(stats.data)} />
          </div>
        </div>
      )}
    </section>
  );
}
