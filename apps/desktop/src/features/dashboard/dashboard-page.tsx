import {
  Activity,
  ArrowRight,
  CheckCircle2,
  File,
  Folder,
  Search,
  Trash2,
  TriangleAlert,
  Workflow,
} from "lucide-react";
import { useState, type ReactNode } from "react";
import { Link } from "react-router-dom";

import { useBackupOperationEvents } from "@/app/backup-operations";
import { PageHeader } from "@/app/page-shell";
import {
  useAppBootstrap,
  useBrowseFiles,
  useCatalogState,
  useFlows,
  useInitializeCatalog,
  usePruneEligibility,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { StatusBadge } from "@/components/ui/status-badge";
import { DashboardEmptyState } from "@/features/dashboard/dashboard-empty-state";
import { SetupGuide, isSetupComplete } from "@/features/dashboard/setup-guide";
import { LocationIcon, locationTypeLabel } from "@/features/flows/flow-location";
import { getFlowStatus, sortFlowsByAttention } from "@/features/flows/flow-status";
import { AutoBackupControl } from "@/features/operations/auto-backup-control";
import { BackupRunControl, LiveBackupProgress } from "@/features/operations/backup-run-control";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import { formatBytes } from "@/lib/format";
import { RelativeTime } from "@/features/flows/relative-time";
import { SkeletonList } from "@/components/ui/skeleton";

function pluralize(count: number, singular: string, plural = `${singular}s`) {
  return `${count} ${count === 1 ? singular : plural}`;
}

function LastRun({ flow }: { flow: FlowSummary }) {
  return flow.last_run_at ? <RelativeTime value={flow.last_run_at} /> : <>No backup yet</>;
}

function latestRunLabel(flows: FlowSummary[]) {
  const latest = flows
    .filter((flow) => flow.last_run_at)
    .sort(
      (left, right) =>
        new Date(right.last_run_at ?? 0).getTime() - new Date(left.last_run_at ?? 0).getTime(),
    )[0];

  return latest ? <LastRun flow={latest} /> : "Not yet run";
}

function DashboardSearchResults({ query }: { query: string }) {
  const files = useBrowseFiles({ query: query.trim() || undefined, limit: 6 });
  const entries = files.data?.entries ?? [];

  if (files.isPending) {
    return <p className="dashboard-search-dialog__state">Searching backed-up files...</p>;
  }

  if (files.isError) {
    return (
      <p className="dashboard-search-dialog__state dashboard-search-dialog__state--error">
        {getUserFacingMessage(files.error)}
      </p>
    );
  }

  if (entries.length === 0) {
    return (
      <p className="dashboard-search-dialog__state">
        {query.trim() ? "No matching files." : "Start typing to search paths, tags, and notes."}
      </p>
    );
  }

  return (
    <div className="dashboard-search-results" role="listbox" aria-label="Top backup results">
      {entries.map((entry) => {
        const Icon = entry.kind === "folder" ? Folder : File;
        return (
          <Link
            key={entry.id}
            className="dashboard-search-result"
            to={`/files?query=${encodeURIComponent(query.trim())}&flow=${entry.flow_id}`}
          >
            <span className="dashboard-search-result__icon">
              <Icon size={16} aria-hidden="true" />
            </span>
            <span>
              <strong>{entry.name || entry.path}</strong>
              <small>
                {entry.flow_name} / {entry.path}
              </small>
            </span>
          </Link>
        );
      })}
    </div>
  );
}

function DashboardSearchTrigger({ disabled }: { disabled: boolean }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <button type="button" className="dashboard-search-trigger" disabled={disabled}>
          <Search size={15} aria-hidden="true" />
          <span>Search backups</span>
        </button>
      </DialogTrigger>
      <DialogContent className="dashboard-search-dialog">
        <DialogHeader>
          <DialogTitle>Search backups</DialogTitle>
          <DialogDescription>
            Find backed-up paths. Tag and note matches appear when metadata exists.
          </DialogDescription>
        </DialogHeader>
        <label className="dashboard-search-dialog__input">
          <Search size={16} aria-hidden="true" />
          <span className="sr-only">Search backed-up files</span>
          <input
            autoFocus
            value={query}
            onChange={(event) => setQuery(event.currentTarget.value)}
            placeholder="Search by file, folder, tag, or note"
          />
        </label>
        {open ? <DashboardSearchResults query={query} /> : null}
        <div className="dashboard-search-dialog__footer">
          <span>Use Browse for filters, view modes, and inspectors.</span>
          <Button asChild variant="secondary" size="small">
            <Link to={`/files${query.trim() ? `?query=${encodeURIComponent(query.trim())}` : ""}`}>
              Open Browse
            </Link>
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}

function OverviewStrip({ flows }: { flows: FlowSummary[] }) {
  const safeCount = flows.filter((flow) => getFlowStatus(flow).tone === "safe").length;
  const runningCount = flows.filter((flow) => flow.last_run_status === "running").length;
  const attentionCount = flows.filter((flow) => getFlowStatus(flow).attentionRank >= 6).length;
  const nextStep =
    attentionCount > 0
      ? "Review attention items"
      : flows.length > 0
        ? "Open a Flow"
        : "Add a Location";

  return (
    <div className="overview-strip" role="status" aria-atomic="true">
      <div className="overview-item">
        <CheckCircle2 size={18} aria-hidden="true" />
        <span>
          <small>Safe</small>
          <strong>{pluralize(safeCount, "Flow")}</strong>
        </span>
      </div>
      <div className="overview-item overview-item--attention">
        <TriangleAlert size={18} aria-hidden="true" />
        <span>
          <small>Needs attention</small>
          <strong>{pluralize(attentionCount, "Flow")}</strong>
        </span>
      </div>
      <div className="overview-item overview-item--muted">
        <Activity size={18} aria-hidden="true" />
        <span>
          <small>{runningCount > 0 ? "Running now" : "Last backup"}</small>
          <strong>
            {runningCount > 0 ? pluralize(runningCount, "Flow") : latestRunLabel(flows)}
          </strong>
        </span>
      </div>
      <div className="overview-item overview-item--muted">
        <ArrowRight size={18} aria-hidden="true" />
        <span>
          <small>Next step</small>
          <strong>{nextStep}</strong>
        </span>
      </div>
    </div>
  );
}

function AttentionPanel({ flows }: { flows: FlowSummary[] }) {
  const attentionFlows = sortFlowsByAttention(flows).filter(
    (flow) => getFlowStatus(flow).attentionRank >= 6,
  );

  if (attentionFlows.length === 0) {
    return (
      <section className="dashboard-attention dashboard-attention--quiet">
        <CheckCircle2 size={17} aria-hidden="true" />
        <div>
          <h2>Nothing needs attention</h2>
          <p>All saved Flows are reachable and the latest completed backups look clean.</p>
        </div>
      </section>
    );
  }

  return (
    <section className="dashboard-attention" aria-labelledby="dashboard-attention-heading">
      <div className="dashboard-attention__header">
        <TriangleAlert size={17} aria-hidden="true" />
        <div>
          <h2 id="dashboard-attention-heading">Needs attention</h2>
          <p>Fix Location availability before starting another backup.</p>
        </div>
      </div>
      <div className="dashboard-attention__list" role="list">
        {attentionFlows.slice(0, 3).map((flow) => {
          const status = getFlowStatus(flow);
          return (
            <Link
              key={flow.id}
              to={`/flows/${flow.id}`}
              className="dashboard-attention__item"
              role="listitem"
            >
              <span>
                <strong>{flow.name}</strong>
                <small>{status.reason}</small>
              </span>
              <StatusBadge tone={status.tone}>{status.label}</StatusBadge>
            </Link>
          );
        })}
      </div>
    </section>
  );
}

function CleanupSuggestionsPanel({ flows }: { flows: FlowSummary[] }) {
  const eligible = usePruneEligibility(flows);

  if (eligible.length === 0) return null;

  return (
    <section className="dashboard-cleanup" aria-labelledby="dashboard-cleanup-heading" role="list">
      <div className="dashboard-cleanup__header">
        <Trash2 size={17} aria-hidden="true" />
        <div>
          <h2 id="dashboard-cleanup-heading">Cleanup suggestions</h2>
          <p>
            Old deleted destination files are ready to review. Nothing is removed until you confirm.
          </p>
        </div>
      </div>
      <div className="dashboard-cleanup__list">
        {eligible.slice(0, 3).map(({ flow, preview, olderThanDays }) => (
          <Link
            key={flow.id}
            to={`/flows/${flow.id}?tab=settings`}
            className="dashboard-cleanup__item"
            role="listitem"
          >
            <span>
              <strong>{flow.name}</strong>
              <small>
                {pluralize(preview.candidate_count, "deleted file")} older than{" "}
                {pluralize(olderThanDays, "day")} · {formatBytes(preview.bytes_recoverable)}{" "}
                recoverable
              </small>
            </span>
            <ArrowRight size={15} aria-hidden="true" />
          </Link>
        ))}
      </div>
    </section>
  );
}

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

function DashboardFlowCard({ flow }: { flow: FlowSummary }) {
  const status = getFlowStatus(flow);
  const shouldReviewLocation = status.tone === "missing";

  return (
    <article className="dashboard-flow-card">
      <div className="dashboard-flow-card__main">
        <div className="dashboard-flow-card__title-row">
          <span className="dashboard-flow-card__title">
            <Workflow size={16} aria-hidden="true" />
            <Link to={`/flows/${flow.id}`}>{flow.name}</Link>
          </span>
          <StatusBadge tone={status.tone}>{status.label}</StatusBadge>
        </div>
        <div className="dashboard-flow-card__route">
          <span>
            <LocationIcon location={flow.source} />
            <strong>{flow.source.name}</strong>
            <em>{locationTypeLabel(flow.source)}</em>
          </span>
          <ArrowRight size={16} aria-hidden="true" />
          <span>
            <LocationIcon location={flow.destination} />
            <strong>{flow.destination.name}</strong>
            <em>{locationTypeLabel(flow.destination)}</em>
          </span>
        </div>
        <dl className="dashboard-flow-card__meta">
          <div>
            <dt>Destination folder</dt>
            <dd>{flow.destination_prefix}</dd>
          </div>
          <div>
            <dt>Last run</dt>
            <dd>
              <LastRun flow={flow} />
            </dd>
          </div>
        </dl>
      </div>
      <div className="dashboard-flow-card__action">
        {shouldReviewLocation ? (
          <Button asChild variant="secondary">
            <Link to="/locations">Review Location</Link>
          </Button>
        ) : (
          <BackupRunControl flow={flow} surface="card" />
        )}
      </div>
    </article>
  );
}

function DashboardNormalState({
  flows,
  setupGuide,
}: {
  flows: FlowSummary[];
  setupGuide: ReactNode;
}) {
  const sortedFlows = sortFlowsByAttention(flows);

  return (
    <>
      {setupGuide}
      <div className="dashboard-toolbar">
        <DashboardSearchTrigger disabled={false} />
        <span>{pluralize(flows.length, "Flow")}</span>
      </div>
      <AutoBackupControl variant="banner" />
      <RunningPanel flows={flows} />
      {/* The Flows come first: they are what the user opens the app to check, and each
          card already shows its own problem. The attention list follows as the summary. */}
      <section className="dashboard-flow-list" aria-label="Backup Flows">
        {sortedFlows.map((flow) => (
          <DashboardFlowCard key={flow.id} flow={flow} />
        ))}
      </section>
      <AttentionPanel flows={flows} />
      {/* Cleanup is optional housekeeping, so it waits below the Flows. */}
      <CleanupSuggestionsPanel flows={flows} />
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
        description="Know what is protected, what changed, and what needs attention."
      />

      <section className="dashboard-grid" aria-label="Backup overview">
        <OverviewStrip flows={hasNormalDashboard ? flowData : []} />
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
