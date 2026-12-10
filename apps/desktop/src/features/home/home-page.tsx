import { Search } from "lucide-react";

import { useBackupOperationEvents, useFlowsWithLiveRuns } from "@/app/backup-operations";
import {
  useAppBootstrap,
  useCatalogState,
  useFlows,
  useInitializeCatalog,
  useLocations,
} from "@/app/queries";
import { SkeletonList } from "@/components/ui/skeleton";
import { DashboardEmptyState } from "@/features/dashboard/dashboard-empty-state";
import { SetupGuide, isSetupComplete } from "@/features/dashboard/setup-guide";
import { HomeBoard } from "@/features/home/home-board";
import { openQuickSearch } from "@/features/search/quick-search";
import { getUserFacingMessage } from "@/lib/errors";
import { searchShortcutLabel } from "@/lib/platform";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/** Stable empty list, so the live-run overlay does not recompute on every render. */
const NO_FLOWS: FlowSummary[] = [];

/**
 * Home: folders on the desk, the places that keep copies on the shelf, and a line for
 * each Flow. It reuses the data and windows of Flows and Locations; no new state.
 */
export function HomePage() {
  useBackupOperationEvents();
  const bootstrap = useAppBootstrap();
  const catalog = useCatalogState();
  const flows = useFlows();
  const locations = useLocations();
  const initializeCatalog = useInitializeCatalog();
  const liveFlows = useFlowsWithLiveRuns(flows.data ?? NO_FLOWS);
  const catalogState = catalog.data ?? bootstrap.data?.catalog;
  const ready = catalogState?.status === "ready";
  const initialize = () => {
    void initializeCatalog.mutateAsync();
  };
  const hasBoard = ready && flows.isSuccess && locations.isSuccess && locations.data.length > 0;

  return (
    <main className="page home-page" id="main-content">
      <header className="home-top" data-tauri-drag-region>
        <h1 className="sr-only">Home</h1>
        <button type="button" className="home-pill" onClick={openQuickSearch}>
          <Search size={14} aria-hidden="true" /> Search every drive
          <kbd>{searchShortcutLabel()}</kbd>
        </button>
      </header>

      {hasBoard ? (
        <>
          {isSetupComplete(catalogState, liveFlows) ? null : (
            <SetupGuide
              catalog={catalogState}
              flows={liveFlows}
              initialize={initialize}
              isInitializing={initializeCatalog.isPending}
              initializationError={initializeCatalog.error}
            />
          )}
          <HomeBoard locations={locations.data} flows={liveFlows} />
        </>
      ) : ready && (flows.isError || locations.isError) ? (
        <section className="inline-state inline-state--error" role="alert">
          <h2>Locations and Flows are unavailable</h2>
          <p>{getUserFacingMessage(flows.error ?? locations.error)}</p>
        </section>
      ) : ready && (flows.isPending || locations.isPending) ? (
        <SkeletonList label="Loading Locations" variant="card" count={3} />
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
    </main>
  );
}
