import { PathText } from "@/components/ui/path-text";
import { useMemo, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { ArrowRight, ChevronDown, Plus, TriangleAlert, Workflow } from "lucide-react";

import { PageHeader } from "@/app/page-shell";
import { useFlowsWithLiveRuns } from "@/app/backup-operations";
import { useAddFlow, useCatalogStats, useDriveSpace, useFlows, useLocations } from "@/app/queries";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { FormField } from "@/components/ui/form-field";
import { Disclosure } from "@/components/ui/disclosure";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@/components/ui/menu";
import { CardStats, type CardStat } from "@/components/ui/card-stats";
import { StatusBadge } from "@/components/ui/status-badge";
import { flowNumbers, type FlowNumbers } from "@/features/flows/flow-stats";
import { driveReading } from "@/features/locations/drive-space";
import { formatPercent } from "@/features/dashboard/catalog-summary";
import { formatBytes } from "@/lib/format";
import type { DriveSpace } from "@/schemas/drive-space";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import { getUserFacingMessage } from "@/lib/errors";
import { LocationIcon, locationTypeLabel, reachabilityCopy } from "@/features/flows/flow-location";
import { getFlowStatus } from "@/features/flows/flow-status";
import { RelativeTime } from "@/features/flows/relative-time";
import { SkeletonList } from "@/components/ui/skeleton";

function LocationPicker({
  label,
  value,
  locations,
  onChange,
  align = "start",
}: {
  label: string;
  value: string;
  locations: LocationSummary[];
  onChange: (id: string) => void;
  align?: "start" | "center" | "end";
}) {
  const selected = locations.find((location) => String(location.id) === value);

  return (
    <div className="flow-select-field">
      <span className="flow-select-field__label">{label}</span>
      <Menu>
        <MenuTrigger asChild>
          <button
            type="button"
            className="flow-select-trigger"
            role="combobox"
            aria-label={label}
            aria-expanded="false"
          >
            {selected ? (
              <span className="flow-select-trigger__selected">
                <LocationIcon location={selected} />
                <span>
                  <span className="flow-select-trigger__name">
                    <strong>{selected.name}</strong>
                    <em>{locationTypeLabel(selected)}</em>
                  </span>
                  <small>
                    <PathText path={selected.target} />
                  </small>
                </span>
              </span>
            ) : (
              <span className="flow-select-trigger__placeholder">Choose {label.toLowerCase()}</span>
            )}
            <ChevronDown size={16} aria-hidden="true" />
          </button>
        </MenuTrigger>
        <MenuContent className="flow-select-menu" align={align} sideOffset={6}>
          {locations.map((location) => (
            <MenuItem
              key={location.id}
              className="flow-select-menu__item"
              onSelect={() => onChange(String(location.id))}
            >
              <LocationIcon location={location} />
              <span>
                <span className="flow-select-menu__name">
                  <strong>{location.name}</strong>
                  <em>{locationTypeLabel(location)}</em>
                </span>
                <small>
                  <PathText path={location.target} />
                </small>
              </span>
            </MenuItem>
          ))}
        </MenuContent>
      </Menu>
    </div>
  );
}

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

export function validateFlowPair(
  source: LocationSummary | undefined,
  destination: LocationSummary | undefined,
) {
  if (!source || !destination) return "Choose both a Source and a Destination Location.";
  if (source.id === destination.id) return "Source and Destination must be different Locations.";
  if (source.kind === "local" && destination.kind === "local") {
    const sourcePath = source.target.replace(/[\\/]$/, "");
    const destinationPath = destination.target.replace(/[\\/]$/, "");
    if (
      destinationPath.startsWith(`${sourcePath}/`) ||
      destinationPath.startsWith(`${sourcePath}\\`)
    ) {
      return "The Destination is inside the Source. Choose a separate Location.";
    }
    if (
      sourcePath.startsWith(`${destinationPath}/`) ||
      sourcePath.startsWith(`${destinationPath}\\`)
    ) {
      return "The Source is inside the Destination. Choose a separate Location.";
    }
  }
  return undefined;
}

function locationWarning(location: LocationSummary | undefined) {
  if (!location || location.reachability === "reachable") return undefined;
  return `${location.name} is ${reachabilityCopy(location).toLowerCase()}. You can create this Flow now, but it cannot run until the Location is available.`;
}

export function FlowsPage() {
  const flows = useFlows();
  const liveFlows = useFlowsWithLiveRuns(flows.data ?? NO_FLOWS);
  const locations = useLocations();
  const addFlow = useAddFlow();
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  // Setup guide deep link: /flows?create=1&returnTo=dashboard.
  const returnToDashboard = searchParams.get("returnTo") === "dashboard";
  const [dialogOpen, setDialogOpen] = useState(() => searchParams.get("create") === "1");
  const [name, setName] = useState("");
  const [sourceId, setSourceId] = useState("");
  const [destinationId, setDestinationId] = useState("");
  const [prefix, setPrefix] = useState("");
  const [excludes, setExcludes] = useState("");
  const [acknowledgedWarning, setAcknowledgedWarning] = useState(false);

  const source = locations.data?.find((location) => String(location.id) === sourceId);
  const destination = locations.data?.find((location) => String(location.id) === destinationId);
  const pairingError = validateFlowPair(source, destination);
  const warning = locationWarning(source) ?? locationWarning(destination);
  const suggestedName = source && destination ? `${source.name} to ${destination.name}` : "";
  const effectiveName = name.trim() || suggestedName;
  const canSave = Boolean(
    effectiveName && source && destination && !pairingError && (!warning || acknowledgedWarning),
  );

  const reset = () => {
    setDialogOpen(false);
    setName("");
    setSourceId("");
    setDestinationId("");
    setPrefix("");
    setExcludes("");
    setAcknowledgedWarning(false);
    addFlow.reset();
  };

  const createFlow = () => {
    if (!canSave || !source || !destination) return;
    addFlow.mutate(
      {
        name: effectiveName,
        source: source.name,
        destination: destination.name,
        prefix: prefix.trim() || undefined,
        excludes: excludes
          .split("\n")
          .map((item) => item.trim())
          .filter(Boolean),
      },
      {
        onSuccess: () => {
          reset();
          if (returnToDashboard) navigate("/");
        },
      },
    );
  };

  const availableLocations = useMemo(() => locations.data ?? [], [locations.data]);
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
      <Dialog open={dialogOpen} onOpenChange={(open) => !open && reset()}>
        <DialogContent aria-describedby="create-flow-description" className="flow-dialog">
          <DialogHeader>
            <DialogTitle>Create Flow</DialogTitle>
            <DialogDescription id="create-flow-description">
              Choose saved Locations and define the relationship nodh will use for backups.
            </DialogDescription>
          </DialogHeader>
          <div className="flow-dialog__body">
            <div className="flow-route-form" aria-label="Flow relationship">
              <LocationPicker
                label="Source"
                value={sourceId}
                locations={availableLocations}
                onChange={(id) => {
                  setSourceId(id);
                  setAcknowledgedWarning(false);
                }}
              />
              <ArrowRight className="flow-route-form__arrow" size={20} aria-hidden="true" />
              <LocationPicker
                label="Destination"
                value={destinationId}
                locations={availableLocations}
                onChange={(id) => {
                  setDestinationId(id);
                  setAcknowledgedWarning(false);
                }}
                align="end"
              />
            </div>
            {pairingError && (sourceId || destinationId) ? (
              <p className="flow-form-message flow-form-message--error" role="alert">
                {pairingError}
              </p>
            ) : null}
            {warning ? (
              <div className="flow-form-message flow-form-message--warning" role="alert">
                <TriangleAlert size={16} aria-hidden="true" />
                <div>
                  <strong>Location unavailable</strong>
                  <p>{warning}</p>
                  <label>
                    <input
                      type="checkbox"
                      checked={acknowledgedWarning}
                      onChange={(event) => setAcknowledgedWarning(event.target.checked)}
                    />{" "}
                    I understand this Flow cannot run until the Location is available.
                  </label>
                </div>
              </div>
            ) : null}
            <FormField
              id="flow-name"
              label="Flow name"
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder={suggestedName || "A name you will recognize"}
              hint="Use a short name when you want something different from the suggested name."
            />
            <FormField
              id="flow-prefix"
              label="Destination folder"
              value={prefix}
              onChange={(event) => setPrefix(event.target.value)}
              placeholder={effectiveName || "Flow name"}
              hint="Stored under the Destination's backup data folder."
            />
            <div className="flow-advanced">
              <Disclosure title="Advanced options">
                <div className="flow-excludes">
                  <p className="flow-advanced__intro">
                    Optional rules for this Flow. These stay out of the way until you need them.
                  </p>
                  <label htmlFor="flow-excludes">Always exclude for this Flow</label>
                  <textarea
                    id="flow-excludes"
                    value={excludes}
                    onChange={(event) => setExcludes(event.target.value)}
                    placeholder="One glob pattern per line, for example: node_modules/**"
                    rows={3}
                  />
                  <p>These patterns apply to every backup for this Flow.</p>
                </div>
              </Disclosure>
            </div>
            {addFlow.isError ? (
              <p className="form-field__error" role="alert">
                {getUserFacingMessage(addFlow.error)}
              </p>
            ) : null}
          </div>
          <div className="dialog__actions">
            <Button type="button" variant="ghost" onClick={reset}>
              Cancel
            </Button>
            <Button type="button" onClick={createFlow} disabled={!canSave || addFlow.isPending}>
              {addFlow.isPending ? "Creating…" : "Create Flow"}
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </main>
  );
}
