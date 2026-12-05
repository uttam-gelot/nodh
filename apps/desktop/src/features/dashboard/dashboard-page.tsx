import { type ReactNode } from "react";
import { Link } from "react-router-dom";
import { RefreshCw } from "lucide-react";

import { useBackupOperationEvents, useFlowsWithLiveRuns } from "@/app/backup-operations";
import { PageHeader } from "@/app/page-shell";
import { useAppBootstrap, useCatalogState, useFlows, useInitializeCatalog } from "@/app/queries";
import { SkeletonList } from "@/components/ui/skeleton";
import { ActivitySection } from "@/features/dashboard/activity-section";
import { useAttentionItems } from "@/features/dashboard/attention-list";
import { CatalogCharts } from "@/features/dashboard/catalog-charts";
import { DrivesSection } from "@/features/dashboard/drives-section";
import { DashboardEmptyState } from "@/features/dashboard/dashboard-empty-state";
import { SetupGuide, isSetupComplete } from "@/features/dashboard/setup-guide";
import { StatTiles } from "@/features/dashboard/stat-tiles";
import { StatusHero } from "@/features/dashboard/status-hero";
import { AutoBackupControl } from "@/features/operations/auto-backup-control";
import { LiveBackupProgress } from "@/features/operations/backup-run-control";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/**
 * Live backups, first on the page and in their own card, because a run in progress is
 * the one thing on the Dashboard that changes while you watch. Each row opens its Flow.
 */
function RunningPanel({ flows }: { flows: FlowSummary[] }) {
  const runningFlows = flows.filter((flow) => flow.last_run_status === "running");
  if (runningFlows.length === 0) return null;

  return (
    <section className="dashboard-running" aria-labelledby="dashboard-running-heading">
      <header className="dashboard-running__header">
        <RefreshCw className="dashboard-running__icon" size={16} aria-hidden="true" />
        <h2 id="dashboard-running-heading">Running now</h2>
        {runningFlows.length > 1 ? (
          <span className="dashboard-running__count">{runningFlows.length} Flows</span>
        ) : null}
      </header>
      <div className="dashboard-running__rows">
        {runningFlows.map((flow) => (
          <Link key={flow.id} className="dashboard-running__row" to={`/flows/${flow.id}`}>
            <LiveBackupProgress flow={flow} />
          </Link>
        ))}
      </div>
    </section>
  );
}

function DashboardNormalState({
  flows: savedFlows,
  setupGuide,
}: {
  flows: FlowSummary[];
  setupGuide: ReactNode;
}) {
  const flows = useFlowsWithLiveRuns(savedFlows);
  const attention = useAttentionItems(flows);
  return (
    <>
      <RunningPanel flows={flows} />
      {setupGuide}
      <StatusHero flows={flows} items={attention} />
      <AutoBackupControl variant="banner" />
      <StatTiles flows={flows} />
      <CatalogCharts />
      <DrivesSection flows={flows} />
      <ActivitySection flows={flows} />
    </>
  );
}

export function DashboardPage() {
  useBackupOperationEvents();
  const bootstrap = useAppBootstrap();
  const catalog = useCatalogState();
  const flows = useFlows();
  const initializeCatalog = useInitializeCatalog();
  const catalogState = catalog.data ?? bootstrap.data?.catalog;
  const flowData = flows.data ?? [];
  const initialize = () => {
    void initializeCatalog.mutateAsync();
  };
  const hasNormalDashboard =
    catalogState?.status === "ready" && !flows.isPending && !flows.isError && flowData.length > 0;

  return (
    <main className="page" id="main-content">
      <PageHeader
        eyebrow="Overview"
        title="Dashboard"
        description="What is backed up, what changed, and what needs you."
      />

      <section className="dashboard-grid" aria-label="Backup overview">
        {hasNormalDashboard ? (
          <DashboardNormalState
            flows={flowData}
            setupGuide={
              isSetupComplete(catalogState, flowData) ? null : (
                <SetupGuide
                  catalog={catalogState}
                  flows={flowData}
                  initialize={initialize}
                  isInitializing={initializeCatalog.isPending}
                  initializationError={initializeCatalog.error}
                />
              )
            }
          />
        ) : flows.isError && catalogState?.status === "ready" ? (
          <section className="inline-state inline-state--error" role="alert">
            <h2>Flows are unavailable</h2>
            <p>{getUserFacingMessage(flows.error)}</p>
          </section>
        ) : flows.isPending && catalogState?.status === "ready" ? (
          <SkeletonList label="Loading saved Flows" variant="card" count={3} />
        ) : (
          <DashboardEmptyState
            catalog={catalogState}
            isLoading={catalog.isPending || bootstrap.isPending}
            error={catalog.error}
            initialize={initialize}
            isInitializing={initializeCatalog.isPending}
            initializationError={initializeCatalog.error}
          />
        )}
      </section>
    </main>
  );
}
