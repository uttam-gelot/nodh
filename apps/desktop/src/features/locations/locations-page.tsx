import { PathText } from "@/components/ui/path-text";
import { useEffect, useMemo, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { open } from "@tauri-apps/plugin-dialog";
import { Cloud, CircleCheck, Folder, FolderX, LayoutGrid, List, RefreshCw } from "lucide-react";

import { PageHeader, InspectorLayout } from "@/app/page-shell";
import {
  useAddLocalLocation,
  useAddS3Location,
  useLocations,
  usePreviewLocalLocation,
  usePreviewS3Location,
  useCatalogStats,
  useDriveSpace,
  useFlows,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { CardStats, type CardStat } from "@/components/ui/card-stats";
import { DataToolbar } from "@/components/ui/data-toolbar";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { FormField } from "@/components/ui/form-field";
import { ViewSwitcher, type ViewOption } from "@/components/ui/view-switcher";
import { useCheckedName } from "@/features/naming/use-checked-name";
import { DriveSpaceBar } from "@/features/locations/drive-space-row";
import { driveReading, type DriveReading } from "@/features/locations/drive-space";
import { LocationDetailsDialog } from "@/features/locations/location-details-dialog";
import {
  LocationIcon,
  Reachability,
  locationTypeLabel,
} from "@/features/locations/location-display";
import { AutoBackupControl } from "@/features/operations/auto-backup-control";
import { FilterMenu, matchesAny, toggleValue } from "@/components/ui/filter-menu";
import type { LocationSummary } from "@/schemas/app-bootstrap";
import type { DriveSpace } from "@/schemas/drive-space";
import { locationNumbers, type LocationNumbers } from "@/features/flows/flow-stats";
import { formatBytes } from "@/lib/format";
import { getUserFacingMessage } from "@/lib/errors";
import { SkeletonList } from "@/components/ui/skeleton";

type LocationKindFilter = LocationSummary["location_type"];
type LocationStatusFilter = "reachable" | "not_reachable" | "in_use";
type AddLocationKind = "local" | "s3";

const kindFilterLabels: Record<LocationKindFilter, string> = {
  folder: "Folder",
  external_drive: "External drive",
  s3: "S3",
};

const statusFilterLabels: Record<LocationStatusFilter, string> = {
  reachable: "Reachable",
  not_reachable: "Not reachable",
  in_use: "In use",
};

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

/**
 * What the Flows move through this Location: backed up from it, kept on it, and the
 * room left on an external drive. An unused Location says so, so every card ends in
 * the same strip and the grid stays even.
 */
function locationStats(
  numbers: LocationNumbers | null,
  reading: DriveReading | null,
  drive: DriveSpace | undefined,
): CardStat[] {
  const stats: CardStat[] = [];
  if (numbers && numbers.source.flows > 0) {
    stats.push({
      label: "Backed up from here",
      value: `${plural(numbers.source.protected.files, "file")} · ${formatBytes(numbers.source.protected.bytes)}`,
    });
  }
  if (numbers && numbers.destination.flows > 0) {
    stats.push({
      label: "Backups here",
      value: `${formatBytes(numbers.destination.storedBytes)} · ${plural(numbers.destination.flows, "Flow")}`,
    });
  }
  if (reading) {
    stats.push({
      label: reading.live ? "Free on drive" : "Free when last seen",
      value: `${reading.almostFull ? "Almost full · " : ""}${formatBytes(reading.free)} of ${formatBytes(reading.total)}`,
    });
  } else if (drive) {
    stats.push({ label: "Free on drive", value: "Not measured yet" });
  }
  if (numbers && stats.length === 0) stats.push({ label: "Flows", value: "Not in a Flow yet" });
  return stats;
}

function LocationTile({
  location,
  drive,
  numbers,
  selected,
  onSelect,
}: {
  location: LocationSummary;
  /** Space reading, for an external drive only. */
  drive: DriveSpace | undefined;
  /** Null while the catalog numbers load. */
  numbers: LocationNumbers | null;
  selected: boolean;
  onSelect: () => void;
}) {
  const reading = drive ? driveReading(drive) : null;
  return (
    <button
      type="button"
      className={`location-tile${selected ? " location-tile--selected" : ""}`}
      aria-pressed={selected}
      onClick={onSelect}
    >
      <span className="location-tile__topline">
        <span className="location-tile__identity">
          <span className="location-tile__icon" aria-hidden="true">
            <LocationIcon type={location.location_type} />
          </span>
          <strong title={location.name}>{location.name}</strong>
        </span>
        <span className="location-tile__kind">{locationTypeLabel(location.location_type)}</span>
      </span>
      <PathText className="location-tile__target" path={location.target} />
      <span className="location-tile__meta">
        <Reachability value={location.reachability} type={location.location_type} />
      </span>
      <span className="location-tile__footer">
        {/* On a drive, the used space draws the rule above the numbers. */}
        {reading ? <DriveSpaceBar reading={reading} /> : <span className="location-tile__rule" />}
        <CardStats stats={locationStats(numbers, reading, drive)} />
      </span>
    </button>
  );
}

type LocationView = "grid" | "list";

const LOCATION_VIEWS: ViewOption<LocationView>[] = [
  { value: "grid", label: "Grid", icon: LayoutGrid },
  { value: "list", label: "List", icon: List },
];

/** Where nodh looks for the keys of a bucket, with the names the typed prefix gives. */
function credentialHint(prefix: string) {
  const name = prefix.trim() || "NODH_S3_BACKUPS";
  return `Put ${name}_ACCESS_KEY_ID=… and ${name}_SECRET_ACCESS_KEY=… in a file named credentials.env, in the folder that holds the catalog.`;
}

export function LocationsPage() {
  const locations = useLocations();
  const preview = usePreviewLocalLocation();
  const addLocation = useAddLocalLocation();
  const s3Preview = usePreviewS3Location();
  const s3Location = useAddS3Location();
  const driveSpace = useDriveSpace();
  const catalogStats = useCatalogStats();
  const flows = useFlows();
  const driveById = useMemo(
    () =>
      new Map(
        (driveSpace.data ?? []).flatMap((drive) => drive.location_ids.map((id) => [id, drive])),
      ),
    [driveSpace.data],
  );
  const [query, setQuery] = useState("");
  const [kindFilters, setKindFilters] = useState<LocationKindFilter[]>([]);
  const [statusFilters, setStatusFilters] = useState<LocationStatusFilter[]>([]);
  const [selectedId, setSelectedId] = useState<string>();
  const [view, setView] = useState<LocationView>("grid");
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  // Setup guide deep link: /locations?add=1&returnTo=dashboard opens the dialog
  // straight away and returns to the guide once the Location is saved.
  const returnToDashboard = searchParams.get("returnTo") === "dashboard";
  const [addOpen, setAddOpen] = useState(() => searchParams.get("add") === "1");
  const [selectedPath, setSelectedPath] = useState("");
  const [locationName, setLocationName] = useState("");
  const [addKind, setAddKind] = useState<AddLocationKind>("local");
  const [s3Bucket, setS3Bucket] = useState("");
  const [s3Endpoint, setS3Endpoint] = useState("");
  const [s3Region, setS3Region] = useState("");
  const [s3CredentialEnv, setS3CredentialEnv] = useState("");
  const [s3PathStyle, setS3PathStyle] = useState(false);
  const checkedName = useCheckedName("location", locationName);
  const previewPath = preview.mutate;
  const resetPreview = preview.reset;

  const filteredLocations = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    return (locations.data ?? []).filter((location) => {
      const matchesQuery =
        !normalizedQuery ||
        [location.name, location.target, location.kind].some((value) =>
          value.toLowerCase().includes(normalizedQuery),
        );
      // A Location matches a status filter when any checked status is true for it.
      const matchesStatus =
        statusFilters.length === 0 ||
        statusFilters.some((filter) =>
          filter === "in_use"
            ? location.in_use
            : filter === "reachable"
              ? location.reachability === "reachable"
              : location.reachability !== "reachable",
        );
      const matchesFilters = matchesAny(kindFilters, location.location_type) && matchesStatus;
      return matchesQuery && matchesFilters;
    });
  }, [kindFilters, locations.data, query, statusFilters]);

  const selectedLocation = (locations.data ?? []).find(
    (location) => String(location.id) === selectedId,
  );

  const chooseFolder = async () => {
    const path = await open({ directory: true, multiple: false, title: "Choose a Location" });
    if (typeof path !== "string") return;

    setSelectedPath(path);
    setLocationName(path.split(/[\\/]/).filter(Boolean).at(-1) ?? "");
  };

  useEffect(() => {
    if (!addOpen || addKind !== "local") return;

    const path = selectedPath.trim();
    resetPreview();
    if (!path) return;

    const timer = window.setTimeout(() => {
      previewPath({ path });
    }, 350);

    return () => window.clearTimeout(timer);
  }, [addKind, addOpen, previewPath, resetPreview, selectedPath]);

  const closeAddDialog = () => {
    if (preview.isPending || addLocation.isPending || s3Preview.isPending || s3Location.isPending)
      return;
    setAddOpen(false);
    preview.reset();
    addLocation.reset();
    setSelectedPath("");
    setLocationName("");
    setAddKind("local");
    setS3Bucket("");
    setS3Endpoint("");
    setS3Region("");
    setS3CredentialEnv("");
    setS3PathStyle(false);
    s3Preview.reset();
    s3Location.reset();
  };

  const finishAdd = () => {
    closeAddDialog();
    if (returnToDashboard) navigate("/");
  };

  const saveLocation = () => {
    if (addKind === "local") {
      if (!selectedPath || !preview.data) return;
      addLocation.mutate(
        { path: selectedPath, name: locationName.trim() || preview.data.name },
        { onSuccess: finishAdd },
      );
      return;
    }

    if (!s3Preview.data) return;
    s3Location.mutate(
      {
        bucket: s3Bucket,
        endpoint: s3Endpoint,
        region: s3Region,
        path_style: s3PathStyle,
        credential_env: s3CredentialEnv,
        name: locationName.trim() || s3Preview.data.name,
      },
      { onSuccess: finishAdd },
    );
  };

  const probeS3 = () => {
    s3Preview.reset();
    s3Location.reset();
    s3Preview.mutate({
      bucket: s3Bucket,
      endpoint: s3Endpoint,
      region: s3Region,
      path_style: s3PathStyle,
      credential_env: s3CredentialEnv,
      name: locationName,
    });
  };

  return (
    <main className="page" id="main-content">
      <PageHeader
        eyebrow="Workspace"
        title="Locations"
        description="Review the places nodh can read from or write to."
        action={
          <div className="location-page-actions">
            <AutoBackupControl variant="button" />
            <Button type="button" onClick={() => setAddOpen(true)}>
              <Folder size={16} aria-hidden="true" />
              Add Location
            </Button>
          </div>
        }
      />
      <InspectorLayout>
        <DataToolbar
          label="Locations tools"
          search={{
            label: "Search Locations",
            value: query,
            onChange: (event) => setQuery(event.target.value),
            placeholder: "Search by name, path, or bucket",
          }}
          filterCount={kindFilters.length + statusFilters.length}
          filterMenu={
            <FilterMenu
              label="Location filters"
              onClear={() => {
                setKindFilters([]);
                setStatusFilters([]);
              }}
              sections={[
                {
                  title: "Kind",
                  options: (Object.keys(kindFilterLabels) as LocationKindFilter[]).map((kind) => ({
                    value: kind,
                    label: kindFilterLabels[kind],
                  })),
                  selected: kindFilters,
                  onToggle: (value) =>
                    setKindFilters((current) => toggleValue(current, value as LocationKindFilter)),
                },
                {
                  title: "Status",
                  options: (Object.keys(statusFilterLabels) as LocationStatusFilter[]).map(
                    (status) => ({ value: status, label: statusFilterLabels[status] }),
                  ),
                  selected: statusFilters,
                  onToggle: (value) =>
                    setStatusFilters((current) =>
                      toggleValue(current, value as LocationStatusFilter),
                    ),
                },
              ]}
            />
          }
        >
          <span className="data-toolbar__summary" aria-live="polite">
            {filteredLocations.length} {filteredLocations.length === 1 ? "Location" : "Locations"}
          </span>
          <ViewSwitcher
            label="Location view mode"
            value={view}
            options={LOCATION_VIEWS}
            onChange={setView}
          />
        </DataToolbar>
        {locations.isError ? (
          <section className="inline-state inline-state--error" role="alert">
            <h2>Locations are unavailable</h2>
            <p>nodh could not read the saved Locations from the local catalog.</p>
            <Button type="button" variant="secondary" onClick={() => void locations.refetch()}>
              <RefreshCw size={15} aria-hidden="true" />
              Try again
            </Button>
          </section>
        ) : locations.isSuccess && filteredLocations.length === 0 ? (
          <EmptyState
            title={
              query || kindFilters.length + statusFilters.length
                ? "No matching Locations"
                : "No Locations yet"
            }
            description={
              query || kindFilters.length + statusFilters.length
                ? "Try a different search or clear the active filters."
                : "Add a source or destination Location before creating a Flow."
            }
          />
        ) : locations.isPending ? (
          <SkeletonList label="Loading Locations" variant="card" count={4} />
        ) : (
          <div
            className={`location-grid${view === "list" ? " location-grid--list" : ""}`}
            role="list"
            aria-label="Saved Locations"
          >
            {filteredLocations.map((location) => (
              <div key={location.id} role="listitem">
                <LocationTile
                  location={location}
                  drive={driveById.get(location.id)}
                  numbers={
                    catalogStats.data && flows.data
                      ? locationNumbers(catalogStats.data, flows.data, location.id)
                      : null
                  }
                  selected={String(location.id) === selectedId}
                  onSelect={() => setSelectedId(String(location.id))}
                />
              </div>
            ))}
          </div>
        )}
      </InspectorLayout>
      {selectedLocation ? (
        <LocationDetailsDialog
          location={selectedLocation}
          onClose={() => setSelectedId(undefined)}
        />
      ) : null}
      <Dialog open={addOpen} onOpenChange={(open) => !open && closeAddDialog()}>
        <DialogContent aria-describedby="add-location-description" className="location-dialog">
          <DialogHeader>
            <DialogTitle>Add Location</DialogTitle>
            <DialogDescription id="add-location-description">
              Add a folder, mounted drive, or S3-compatible bucket. nodh checks access before
              saving.
            </DialogDescription>
          </DialogHeader>
          <div className="location-dialog__body">
            <div className="location-kind-switch" role="radiogroup" aria-label="Location type">
              <button
                type="button"
                role="radio"
                aria-checked={addKind === "local"}
                className={`location-kind-option${addKind === "local" ? " location-kind-option--active" : ""}`}
                onClick={() => setAddKind("local")}
              >
                <Folder size={16} aria-hidden="true" />
                <span>
                  <strong>Folder or drive</strong>
                  <small>This device</small>
                </span>
              </button>
              <button
                type="button"
                role="radio"
                aria-checked={addKind === "s3"}
                className={`location-kind-option${addKind === "s3" ? " location-kind-option--active" : ""}`}
                onClick={() => setAddKind("s3")}
              >
                <Cloud size={16} aria-hidden="true" />
                <span>
                  <strong>S3-compatible</strong>
                  <small>Bucket storage</small>
                </span>
              </button>
            </div>
            <FormField
              id="location-name"
              label="Location name"
              value={locationName}
              onChange={(event) => setLocationName(event.target.value)}
              placeholder="A name you will recognize"
              hint={checkedName.error ? undefined : "Flows show this name."}
              error={checkedName.error}
            />
            {addKind === "local" ? (
              <div className="location-picker-row">
                <FormField
                  id="location-path"
                  label="Folder or drive"
                  value={selectedPath}
                  placeholder="Choose a folder"
                  onChange={(event) => {
                    setSelectedPath(event.target.value);
                  }}
                  hint="nodh checks the path in the background as you type."
                />
                <Button type="button" variant="primary" onClick={() => void chooseFolder()}>
                  <Folder size={15} aria-hidden="true" /> Browse
                </Button>
              </div>
            ) : (
              <div className="location-form-grid">
                <FormField
                  id="s3-bucket"
                  label="Bucket"
                  value={s3Bucket}
                  onChange={(event) => setS3Bucket(event.target.value)}
                  placeholder="my-backups"
                />
                <FormField
                  id="s3-region"
                  label="Region"
                  value={s3Region}
                  onChange={(event) => setS3Region(event.target.value)}
                  placeholder="us-east-1"
                />
                <FormField
                  id="s3-endpoint"
                  label="Endpoint (optional)"
                  value={s3Endpoint}
                  onChange={(event) => setS3Endpoint(event.target.value)}
                  placeholder="https://s3.example.com"
                />
                <FormField
                  id="s3-credential-env"
                  label="Credential prefix"
                  value={s3CredentialEnv}
                  onChange={(event) => setS3CredentialEnv(event.target.value)}
                  placeholder="NODH_S3_BACKUPS"
                  hint={credentialHint(s3CredentialEnv)}
                />
                <label className="location-checkbox">
                  <input
                    type="checkbox"
                    checked={s3PathStyle}
                    onChange={(event) => setS3PathStyle(event.target.checked)}
                  />{" "}
                  Use path-style addressing
                </label>
                <Button
                  type="button"
                  variant="primary"
                  onClick={probeS3}
                  disabled={!s3Bucket || !s3CredentialEnv || s3Preview.isPending}
                >
                  Test connection
                </Button>
              </div>
            )}
            {(addKind === "local" && preview.isPending) ||
            (addKind === "s3" && s3Preview.isPending) ? (
              <div className="location-probe-state" aria-live="polite">
                <RefreshCw size={15} className="catalog-state__spinner" aria-hidden="true" />
                <span>
                  {addKind === "local" ? "Checking folder capabilities…" : "Testing the bucket…"}
                </span>
              </div>
            ) : (addKind === "local" ? preview.isError : s3Preview.isError) ? (
              <div className="location-probe-state location-probe-state--error" role="alert">
                <FolderX size={16} aria-hidden="true" />
                <div>
                  <strong>
                    {addKind === "local" ? "Folder cannot be added" : "Bucket cannot be added"}
                  </strong>
                  <p>
                    {getUserFacingMessage(addKind === "local" ? preview.error : s3Preview.error)}
                  </p>
                </div>
              </div>
            ) : (addKind === "local" ? preview.data : s3Preview.data) ? (
              <div
                className="location-probe-state location-probe-state--success"
                aria-live="polite"
              >
                <CircleCheck size={16} aria-hidden="true" />
                <div>
                  <strong>Ready to save</strong>
                  <p>{(addKind === "local" ? preview.data : s3Preview.data)?.capability_summary}</p>
                </div>
              </div>
            ) : null}
            {addLocation.isError || s3Location.isError ? (
              <p className="form-field__error" role="alert">
                {getUserFacingMessage(addKind === "local" ? addLocation.error : s3Location.error)}
              </p>
            ) : null}
          </div>
          <div className="dialog__actions">
            <Button type="button" variant="ghost" onClick={closeAddDialog}>
              Cancel
            </Button>
            <Button
              type="button"
              onClick={saveLocation}
              disabled={
                !(addKind === "local" ? preview.data : s3Preview.data) ||
                !!checkedName.error ||
                checkedName.checking ||
                addLocation.isPending ||
                s3Location.isPending
              }
            >
              {addLocation.isPending || s3Location.isPending ? "Saving…" : "Save Location"}
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </main>
  );
}
