import { useEffect, useId, useMemo, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Cloud,
  CloudOff,
  CircleCheck,
  Folder,
  FolderX,
  HardDrive,
  HardDriveDownload,
  KeyRound,
  LayoutGrid,
  List,
  RefreshCw,
} from "lucide-react";

import { PageHeader, InspectorLayout } from "@/app/page-shell";
import {
  useAddLocalLocation,
  useAddS3Location,
  useLocationAdvancedBackupOverrides,
  useLocationDeleteSourceDays,
  useLocationPruneDays,
  useLocationStopBehavior,
  useForgetLocation,
  useLocations,
  usePreviewLocalLocation,
  useProbeLocation,
  usePreviewS3Location,
  useSetAdvancedBackupSetting,
  useSetDeleteSourceDays,
  useSetPruneDays,
  useSetStopBehavior,
  useUnsetAdvancedBackupSetting,
  useUnsetDeleteSourceDays,
  useUnsetPruneDays,
  useUnsetStopBehavior,
} from "@/app/queries";
import type { AdvancedBackupKey } from "@/app/api";
import { Button } from "@/components/ui/button";
import { DataToolbar } from "@/components/ui/data-toolbar";
import { Disclosure } from "@/components/ui/disclosure";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { DisabledHint } from "@/components/ui/disabled-hint";
import { EmptyState } from "@/components/ui/empty-state";
import { FormField } from "@/components/ui/form-field";
import { DangerZone } from "@/components/ui/danger-zone";
import { InspectorPanel } from "@/components/ui/inspector-panel";
import { ViewSwitcher, type ViewOption } from "@/components/ui/view-switcher";
import { EditLocationDialog } from "@/features/locations/edit-location-dialog";
import { useCheckedName } from "@/features/naming/use-checked-name";
import { GlobalExcludeSkips } from "@/features/excludes/global-exclude-skips";
import { ChoiceSetting, NumberSetting, formatDays } from "@/features/settings/inheritable-setting";
import { AutoBackupControl } from "@/features/operations/auto-backup-control";
import { ForgetControl } from "@/features/operations/forget-control";
import { FilterMenu, matchesAny, toggleValue } from "@/components/ui/filter-menu";
import type { LocationSummary } from "@/schemas/app-bootstrap";
import {
  BOOLEAN_OPTIONS,
  DURABILITY_HINT,
  DURABILITY_OPTIONS,
  FILES_CACHE_OPTIONS,
  STOP_BEHAVIOR_OPTIONS,
  formatWriters,
} from "@/lib/advanced-backup-options";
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

function Reachability({
  value,
  type,
}: {
  value: LocationSummary["reachability"];
  type: LocationSummary["location_type"];
}) {
  const state =
    value === "reachable"
      ? { label: "Reachable", icon: CircleCheck, className: "location-status--safe" }
      : value === "missing_folder"
        ? { label: "Folder not found", icon: FolderX, className: "location-status--danger" }
        : value === "missing_drive"
          ? {
              label: "Drive not connected",
              icon: HardDriveDownload,
              className: "location-status--danger",
            }
          : {
              label: "Not reachable",
              icon: type === "s3" ? CloudOff : KeyRound,
              className: "location-status--warning",
            };
  const Icon = state.icon;

  return (
    <span className={`location-status ${state.className}`}>
      <Icon size={14} strokeWidth={2} aria-hidden="true" />
      <span>{state.label}</span>
    </span>
  );
}

function locationTypeLabel(type: LocationSummary["location_type"]) {
  return type === "external_drive" ? "External drive" : type === "s3" ? "S3" : "Folder";
}

function LocationIcon({ type }: { type: LocationSummary["location_type"] }) {
  const Icon = type === "external_drive" ? HardDrive : type === "s3" ? Cloud : Folder;
  return <Icon size={17} />;
}

function LocationTile({
  location,
  selected,
  onSelect,
}: {
  location: LocationSummary;
  selected: boolean;
  onSelect: () => void;
}) {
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
      <span className="location-tile__target" title={location.target}>
        {location.target}
      </span>
      <span className="location-tile__meta">
        <Reachability value={location.reachability} type={location.location_type} />
        <span>{location.in_use ? "Used by a Flow" : "Available"}</span>
      </span>
    </button>
  );
}

const LOCATION_RESET = "the global default";

type LocationView = "grid" | "list";

const LOCATION_VIEWS: ViewOption<LocationView>[] = [
  { value: "grid", label: "Grid", icon: LayoutGrid },
  { value: "list", label: "List", icon: List },
];

function asNumber(value: string | null | undefined) {
  return value ? Number(value) : null;
}

function locationValue(text: string | null) {
  return { own: text, effective: text };
}

/**
 * Location-scope defaults. A Flow uses these unless it sets its own value. A Location
 * has no single Flow, so each row shows only what is stored here; when nothing is,
 * Flows fall back to the global default.
 *
 * Delete-source applies when this Location is a Flow's source. The rest apply when it
 * is a Flow's destination. The groups say so, so the rows don't need to.
 */
function LocationDefaults({ location }: { location: LocationSummary }) {
  const deleteDays = useLocationDeleteSourceDays(location.id);
  const pruneDays = useLocationPruneDays(location.id);
  const stopBehavior = useLocationStopBehavior(location.id);
  const overrides = useLocationAdvancedBackupOverrides(location.id);
  const setDelete = useSetDeleteSourceDays();
  const unsetDelete = useUnsetDeleteSourceDays();
  const setPrune = useSetPruneDays();
  const unsetPrune = useUnsetPruneDays();
  const setStop = useSetStopBehavior();
  const unsetStop = useUnsetStopBehavior();
  const setAdvanced = useSetAdvancedBackupSetting();
  const unsetAdvanced = useUnsetAdvancedBackupSetting();
  const advancedPending = setAdvanced.isPending || unsetAdvanced.isPending;
  const scope = { scope: "location" as const, id: location.id };
  const deleteOwn = deleteDays.data ?? null;
  const pruneOwn = pruneDays.data ?? null;
  const writers = asNumber(overrides.data?.writers);

  const setKey = (key: AdvancedBackupKey, value: string) =>
    setAdvanced.mutateAsync({ ...scope, key, value });
  const unsetKey = (key: AdvancedBackupKey) => unsetAdvanced.mutateAsync({ ...scope, key });

  return (
    <section className="inspector-section" aria-labelledby="location-defaults-title">
      <h3 id="location-defaults-title">Defaults for Flows using this Location</h3>
      <p className="inspector-section__summary">
        A Flow can set its own value. Reset uses the global default from Settings.
      </p>

      <h4 className="inspector-section__group">When this is the source</h4>
      <dl className="flow-detail-settings__list">
        <NumberSetting
          label="Delete source after backup"
          value={locationValue(deleteOwn === null ? null : formatDays(deleteOwn))}
          initial={deleteOwn}
          unsetText="Not set. Flows use the global default, or stay off."
          min={1}
          max={3650}
          unit="days"
          resetTo={LOCATION_RESET}
          isPending={setDelete.isPending || unsetDelete.isPending}
          onSave={(days) => setDelete.mutateAsync({ ...scope, days })}
          onReset={() => unsetDelete.mutateAsync(scope)}
        />
      </dl>
      <p className="inspector-section__summary">
        Global exclude rules. Skip a rule to back up those paths in every Flow from this Location.
      </p>
      <GlobalExcludeSkips target={scope} />

      <h4 className="inspector-section__group">When this is the destination</h4>
      <dl className="flow-detail-settings__list">
        <NumberSetting
          label="Clean up old deleted files"
          value={locationValue(pruneOwn === null ? null : formatDays(pruneOwn))}
          initial={pruneOwn}
          unsetText="Not set. Flows use the global default."
          min={1}
          max={3650}
          unit="days"
          resetTo={LOCATION_RESET}
          isPending={setPrune.isPending || unsetPrune.isPending}
          onSave={(days) => setPrune.mutateAsync({ ...scope, days })}
          onReset={() => unsetPrune.mutateAsync(scope)}
        />
        <ChoiceSetting
          label="Stop behavior"
          value={locationValue(stopBehavior.data ?? null)}
          options={STOP_BEHAVIOR_OPTIONS}
          unsetText="Not set. Flows use the global default."
          inheritLabel="Global"
          isPending={setStop.isPending || unsetStop.isPending}
          onSelect={() => setStop.mutateAsync({ ...scope, value: "after_current_file" })}
          onReset={() => unsetStop.mutateAsync(scope)}
        />
      </dl>

      <h4 className="inspector-section__group">Advanced</h4>
      <dl className="flow-detail-settings__list">
        <NumberSetting
          label="Writer threads"
          value={locationValue(writers === null ? null : formatWriters(writers))}
          initial={writers}
          unsetText="Not set. Flows use the global default."
          min={1}
          max={64}
          unit="writers"
          resetTo={LOCATION_RESET}
          isPending={advancedPending}
          onSave={(value) => setKey("writers", String(value))}
          onReset={() => unsetKey("writers")}
        />
        {LOCATION_ADVANCED_CHOICES.map((choice) => (
          <ChoiceSetting
            key={choice.key}
            label={choice.label}
            value={locationValue(overrides.data?.[choice.key] ?? null)}
            options={choice.options}
            unsetText="Not set. Flows use the global default."
            inheritLabel="Global"
            isPending={advancedPending}
            onSelect={(value) => setKey(choice.key, value)}
            onReset={() => unsetKey(choice.key)}
            hint={choice.hint}
          />
        ))}
      </dl>
    </section>
  );
}

const LOCATION_ADVANCED_CHOICES: {
  key: Exclude<AdvancedBackupKey, "writers">;
  label: string;
  options: { value: string; label: string }[];
  hint?: string;
}[] = [
  { key: "files_cache", label: "Change-detection cache", options: FILES_CACHE_OPTIONS },
  { key: "ignore_inode", label: "Ignore inode on change checks", options: BOOLEAN_OPTIONS },
  { key: "clone_files", label: "Clone files on destination", options: BOOLEAN_OPTIONS },
  { key: "durability", label: "Durability", options: DURABILITY_OPTIONS, hint: DURABILITY_HINT },
];

export function LocationsPage() {
  const locations = useLocations();
  const preview = usePreviewLocalLocation();
  const addLocation = useAddLocalLocation();
  const s3Preview = usePreviewS3Location();
  const s3Location = useAddS3Location();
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
  const forgetLocationHintId = useId();
  const probeLocation = useProbeLocation();
  const forgetLocation = useForgetLocation();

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
      <InspectorLayout
        inspector={
          selectedLocation ? (
            <InspectorPanel
              title={selectedLocation.name}
              description={`${locationTypeLabel(selectedLocation.location_type)} Location`}
              onClose={() => setSelectedId(undefined)}
              actions={<EditLocationDialog location={selectedLocation} />}
            >
              <div className="inspector-detail-list">
                <div>
                  <dt>Reachability</dt>
                  <dd>
                    <Reachability
                      value={selectedLocation.reachability}
                      type={selectedLocation.location_type}
                    />
                  </dd>
                </div>
                <div>
                  <dt>Target</dt>
                  <dd className="inspector-detail-list__target">{selectedLocation.target}</dd>
                </div>
                <div>
                  <dt>Flow usage</dt>
                  <dd>{selectedLocation.in_use ? "Referenced by a Flow" : "Not in use"}</dd>
                </div>
              </div>
              <section className="inspector-section" aria-labelledby="capability-title">
                <h3 id="capability-title">Capabilities</h3>
                <p className="inspector-section__summary">{selectedLocation.capability_summary}</p>
                {selectedLocation.capability_report.length > 0 ? (
                  <Disclosure title="Show capability report">
                    <ul className="inspector-section__report">
                      {selectedLocation.capability_report.map((line) => (
                        <li key={line}>{line}</li>
                      ))}
                    </ul>
                  </Disclosure>
                ) : null}
              </section>
              <LocationDefaults location={selectedLocation} />
              <div className="inspector-actions">
                <Button
                  type="button"
                  variant="secondary"
                  size="small"
                  disabled={probeLocation.isPending}
                  onClick={() => probeLocation.mutate(selectedLocation.id)}
                >
                  <RefreshCw size={14} aria-hidden="true" />
                  {probeLocation.isPending ? "Checking…" : "Check Again"}
                </Button>
                {probeLocation.isError ? (
                  <p className="setting-row__error" role="alert">
                    {getUserFacingMessage(probeLocation.error)}
                  </p>
                ) : null}
              </div>
              <DangerZone
                title="Forget this Location"
                description="Forgetting removes the saved record only. It never deletes files."
                action={
                  <DisabledHint
                    id={forgetLocationHintId}
                    reason={
                      selectedLocation.in_use
                        ? "A Flow uses this Location. Forget that Flow first."
                        : undefined
                    }
                  >
                    <ForgetControl
                      label="Forget Location"
                      title={`Forget ${selectedLocation.name}?`}
                      description={`nodh stops tracking this Location. The files at ${selectedLocation.target} are not touched.`}
                      disabled={selectedLocation.in_use}
                      describedBy={selectedLocation.in_use ? forgetLocationHintId : undefined}
                      isPending={forgetLocation.isPending}
                      onConfirm={() => forgetLocation.mutateAsync(selectedLocation.id)}
                      onDone={() => setSelectedId(undefined)}
                    />
                  </DisabledHint>
                }
              />
            </InspectorPanel>
          ) : null
        }
      >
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
                  selected={String(location.id) === selectedId}
                  onSelect={() => setSelectedId(String(location.id))}
                />
              </div>
            ))}
          </div>
        )}
      </InspectorLayout>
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
                  hint="nodh reads ${prefix}_ACCESS_KEY_ID and ${prefix}_SECRET_ACCESS_KEY."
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
                <span>Checking folder capabilities…</span>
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
