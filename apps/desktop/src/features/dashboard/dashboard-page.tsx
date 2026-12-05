import { type ReactNode } from "react";

import { useBackupOperationEvents } from "@/app/backup-operations";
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

function RunningPanel({ flows }: { flows: FlowSummary[] }) {
  const runningFlows = flows.filter((flow) => flow.last_run_status === "running");
  if (runningFlows.length === 0) return null;

  return (
    <section className="dashboard-running" aria-labelledby="dashboard-running-heading">
      <div>
        <h2 id="dashboard-running-heading">Running now</h2>
        <p>Open a Flow to see its run history and results.</p>
      </div>
      <div className="dashboard-running__rows">
        {runningFlows.map((flow) => (
          <LiveBackupProgress key={flow.id} flow={flow} />
        ))}
      </div>
    </section>
  );
}

function DashboardNormalState({
  flows,
  setupGuide,
}: {
  flows: FlowSummary[];
  setupGuide: ReactNode;
}) {
  const attention = useAttentionItems(flows);
  return (
    <>
      {setupGuide}
      <StatusHero flows={flows} items={attention} />
      <AutoBackupControl variant="banner" />
      <RunningPanel flows={flows} />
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
