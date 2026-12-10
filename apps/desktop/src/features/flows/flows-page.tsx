import { PathText } from "@/components/ui/path-text";
import { useMemo, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { ArrowRight, Plus, Workflow } from "lucide-react";

import { PageHeader } from "@/app/page-shell";
import { useFlowsWithLiveRuns } from "@/app/backup-operations";
import { useCatalogStats, useDriveSpace, useFlows } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { CardStats, type CardStat } from "@/components/ui/card-stats";
import { StatusBadge } from "@/components/ui/status-badge";
import { CreateFlowDialog } from "@/features/flows/create-flow-dialog";
import { flowNumbers, type FlowNumbers } from "@/features/flows/flow-stats";
import { driveReading } from "@/features/locations/drive-space";
import { formatPercent } from "@/features/dashboard/catalog-summary";
import { formatBytes } from "@/lib/format";
import type { DriveSpace } from "@/schemas/drive-space";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import { getUserFacingMessage } from "@/lib/errors";
import { LocationIcon, locationTypeLabel } from "@/features/flows/flow-location";
import { getFlowStatus } from "@/features/flows/flow-status";
import { RelativeTime } from "@/features/flows/relative-time";
import { SkeletonList } from "@/components/ui/skeleton";

function FlowEndpoint({
  label,
  location,
  folder,
}: {
  label: string;
  location: LocationSummary;
  /** The Flow's own folder on the destination, under the Location's path. */
  folder?: string;
}) {
  return (
    <div className="flow-endpoint">
      <span className="flow-endpoint__label">{label}</span>
      <span className="flow-endpoint__name">
        <span className="flow-endpoint__icon">
          <LocationIcon location={location} />
        </span>
        <strong title={location.name}>{location.name}</strong>
        <em>{locationTypeLabel(location)}</em>
      </span>
      <PathText className="flow-endpoint__target" path={location.target} />
      {folder !== undefined ? (
        <span className="flow-endpoint__folder" title={folder || undefined}>
          {folder ? (
            <>
              Into folder <strong>{folder}</strong>
            </>
          ) : (
            "Into the whole Location"
          )}
        </span>
      ) : null}
    </div>
  );
}

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

/** What the Flow has backed up, how much is checked, and room left where it writes. */
function flowStats(
  flow: FlowSummary,
  numbers: FlowNumbers | null,
  drive: DriveSpace | undefined,
): CardStat[] {
  const stats: CardStat[] = [
    {
      label: "Backed up",
      value: numbers
        ? `${plural(numbers.protected.files, "file")} · ${formatBytes(numbers.protected.bytes)}`
        : "Nothing yet",
    },
    {
      label: "Verified",
      value:
        numbers?.verifiedPercent === null || !numbers
          ? "Not yet"
          : formatPercent(numbers.verifiedPercent),
    },
    { label: "On destination", value: formatBytes(numbers?.storedBytes ?? 0) },
  ];
  const reading = drive ? driveReading(drive) : null;
  if (reading) {
    stats.push({
      label: reading.live ? "Free on drive" : "Free when last seen",
      value: `${formatBytes(reading.free)} of ${formatBytes(reading.total)}`,
    });
  }
  stats.push({
    label: "Last run",
    value: flow.last_run_at ? <RelativeTime value={flow.last_run_at} /> : "Never",
  });
  return stats;
}

/** Stable empty list, so the live-run overlay does not recompute on every render. */
const NO_FLOWS: FlowSummary[] = [];

function FlowTile({
  flow,
  numbers,
  drive,
}: {
  flow: FlowSummary;
  numbers: FlowNumbers | null;
  /** Space on the destination drive, for an external drive only. */
  drive: DriveSpace | undefined;
}) {
  const status = getFlowStatus(flow);
  return (
    <Link to={`/flows/${flow.id}`} className="flow-tile">
      <span className="flow-tile__header">
        <span className="flow-tile__title">
          <Workflow size={17} aria-hidden="true" />
          <strong title={flow.name}>{flow.name}</strong>
          <em>Flow</em>
        </span>
        <StatusBadge tone={status.tone}>{status.label}</StatusBadge>
      </span>
      <span className="flow-tile__route">
        <FlowEndpoint label="Source" location={flow.source} />
        <ArrowRight className="flow-tile__arrow" size={18} aria-hidden="true" />
        <FlowEndpoint
          label="Destination"
          location={flow.destination}
          folder={flow.destination_prefix}
        />
      </span>
      <CardStats className="flow-tile__stats" stats={flowStats(flow, numbers, drive)} />
    </Link>
  );
}

export function FlowsPage() {
  const flows = useFlows();
  const liveFlows = useFlowsWithLiveRuns(flows.data ?? NO_FLOWS);
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  // Setup guide deep link: /flows?create=1&returnTo=dashboard.
  const returnToDashboard = searchParams.get("returnTo") === "dashboard";
  const [dialogOpen, setDialogOpen] = useState(() => searchParams.get("create") === "1");
  const catalogStats = useCatalogStats();
  const driveSpace = useDriveSpace();
  const driveByLocation = useMemo(
    () =>
      new Map(
        (driveSpace.data ?? []).flatMap((drive) => drive.location_ids.map((id) => [id, drive])),
      ),
    [driveSpace.data],
  );

  return (
    <main className="page" id="main-content">
      <PageHeader
        eyebrow="Workspace"
        title="Flows"
        description="Connect a Source to a Destination and keep each backup relationship easy to review."
        action={
          <Button type="button" onClick={() => setDialogOpen(true)}>
            <Plus size={16} aria-hidden="true" /> Create Flow
          </Button>
        }
      />
      {flows.isError ? (
        <section className="inline-state inline-state--error" role="alert">
          <h2>Flows are unavailable</h2>
          <p>{getUserFacingMessage(flows.error)}</p>
        </section>
      ) : flows.isPending ? (
        <SkeletonList label="Loading Flows" variant="card" count={4} />
      ) : flows.data.length === 0 ? (
        <EmptyState
          title="No Flows yet"
          description="A Flow connects one saved Source Location to one Destination Location."
          action={
            <Button type="button" onClick={() => setDialogOpen(true)}>
              <Plus size={16} aria-hidden="true" /> Create Flow
            </Button>
          }
        />
      ) : (
        <div className="flow-grid" role="list" aria-label="Saved Flows">
          {liveFlows.map((flow) => (
            <div role="listitem" key={flow.id}>
              <FlowTile
                flow={flow}
                numbers={catalogStats.data ? flowNumbers(catalogStats.data, flow.id) : null}
                drive={driveByLocation.get(flow.destination.id)}
              />
            </div>
          ))}
        </div>
      )}
      <CreateFlowDialog
        open={dialogOpen}
        onClose={() => setDialogOpen(false)}
        onCreated={returnToDashboard ? () => navigate("/") : undefined}
      />
    </main>
  );
}
