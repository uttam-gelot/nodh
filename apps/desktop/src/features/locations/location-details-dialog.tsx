import { PathText } from "@/components/ui/path-text";
import { useId, useState } from "react";
import { Pencil, RefreshCw, X } from "lucide-react";

import {
  useForgetLocation,
  useLocationAdvancedBackupOverrides,
  useLocationDeleteSourceDays,
  useLocationPruneDays,
  useProbeLocation,
  useSetAdvancedBackupSetting,
  useSetDeleteSourceDays,
  useSetPruneDays,
  useUnsetAdvancedBackupSetting,
  useUnsetDeleteSourceDays,
  useUnsetPruneDays,
} from "@/app/queries";
import type { AdvancedBackupKey } from "@/app/api";
import { Button } from "@/components/ui/button";
import { AccessKeysRow } from "@/features/locations/access-keys-row";
import { DangerZone } from "@/components/ui/danger-zone";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { DisabledHint } from "@/components/ui/disabled-hint";
import { IconButton } from "@/components/ui/icon-button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { GlobalExcludeSkips } from "@/features/excludes/global-exclude-skips";
import { RelativeTime } from "@/features/flows/relative-time";
import {
  LocationIcon,
  Reachability,
  locationTypeLabel,
} from "@/features/locations/location-display";
import { ForgetControl } from "@/features/operations/forget-control";
import { RenameLocationForm } from "@/features/locations/rename-location-form";
import { ChoiceSetting, NumberSetting, formatDays } from "@/features/settings/inheritable-setting";
import {
  WRITERS_HINT,
  WRITERS_LABEL,
  advancedChoices,
  formatWriters,
} from "@/lib/advanced-backup-options";
import { getUserFacingMessage } from "@/lib/errors";
import type { LocationSummary } from "@/schemas/app-bootstrap";

type DetailsTab = "overview" | "defaults";

/** What Reset falls back to on a Location row. */
const LOCATION_RESET = "the global default";

function asNumber(value: string | null | undefined) {
  return value ? Number(value) : null;
}

/** A Location row shows only what is stored here. It has no single Flow to resolve for. */
function locationValue(text: string | null) {
  return { own: text, effective: text };
}

/**
 * Everything about one Location in one window: what it is, whether nodh can reach it,
 * and the defaults it gives the Flows that use it. A modal gives the defaults the
 * width of a settings page, so their rows match Settings › Backups and Flow Settings.
 */
export function LocationDetailsDialog({
  location,
  onClose,
}: {
  location: LocationSummary;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<DetailsTab>("overview");
  const [renaming, setRenaming] = useState(false);

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        className="location-details"
        aria-describedby={renaming ? undefined : "location-details-description"}
        // Focus the window, not the first button. Rename is not the likely first action.
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          (event.currentTarget as HTMLElement).focus();
        }}
      >
        <header className="location-details__header">
          <span className="location-details__icon" aria-hidden="true">
            <LocationIcon type={location.location_type} size={20} />
          </span>
          <div className="location-details__title">
            {/* The title stays in the tree while renaming, so the window keeps its name. */}
            <DialogTitle className={renaming ? "sr-only" : undefined}>{location.name}</DialogTitle>
            {renaming ? (
              <RenameLocationForm location={location} onDone={() => setRenaming(false)} />
            ) : (
              <DialogDescription id="location-details-description">
                {locationTypeLabel(location.location_type)} Location
              </DialogDescription>
            )}
          </div>
          <div className="location-details__header-actions">
            {renaming ? null : (
              <IconButton
                label={`Rename ${location.name}`}
                type="button"
                onClick={() => setRenaming(true)}
              >
                <Pencil size={15} aria-hidden="true" />
              </IconButton>
            )}
            <DialogClose asChild>
              <IconButton label="Close" type="button">
                <X size={16} aria-hidden="true" />
              </IconButton>
            </DialogClose>
          </div>
        </header>

        <Tabs
          value={tab}
          onValueChange={(value) => setTab(value as DetailsTab)}
          className="location-details__tabs"
        >
          <TabsList aria-label="Location sections">
            <TabsTrigger value="overview">Overview</TabsTrigger>
            <TabsTrigger value="defaults">Defaults for Flows</TabsTrigger>
          </TabsList>
          <div className="location-details__body">
            <TabsContent value="overview">
              <OverviewTab location={location} onForgotten={onClose} />
            </TabsContent>
            <TabsContent value="defaults">
              <DefaultsTab location={location} />
            </TabsContent>
          </div>
        </Tabs>
      </DialogContent>
    </Dialog>
  );
}

function OverviewTab({
  location,
  onForgotten,
}: {
  location: LocationSummary;
  onForgotten: () => void;
}) {
  const probe = useProbeLocation();
  const forget = useForgetLocation();
  const forgetHintId = useId();
  const capabilitiesId = useId();

  return (
    <div className="location-details__stack">
      <dl className="location-details__facts">
        <div>
          <dt>Status</dt>
          <dd className="location-details__status">
            <Reachability value={location.reachability} type={location.location_type} />
            <Button
              type="button"
              variant="accent"
              size="small"
              disabled={probe.isPending}
              onClick={() => probe.mutate(location.id)}
            >
              <RefreshCw size={14} aria-hidden="true" />
              {probe.isPending ? "Checking…" : "Check Again"}
            </Button>
          </dd>
        </div>
        {probe.isError ? (
          <div>
            <dt className="sr-only">Check error</dt>
            <dd className="setting-row__error" role="alert">
              {getUserFacingMessage(probe.error)}
            </dd>
          </div>
        ) : null}
        <div>
          <dt>Last checked</dt>
          <dd>{location.probed_at ? <RelativeTime value={location.probed_at} /> : "Never"}</dd>
        </div>
        <div>
          <dt>{location.location_type === "s3" ? "Bucket" : "Path"}</dt>
          <dd className="location-details__target">
            <PathText path={location.target} />
          </dd>
        </div>
        {location.kind === "s3" ? <AccessKeysRow locationId={location.id} /> : null}
        <div>
          <dt>Used by</dt>
          <dd>{location.in_use ? "A Flow" : "No Flow yet"}</dd>
        </div>
      </dl>

      <section className="location-details__section" aria-labelledby={capabilitiesId}>
        <h3 id={capabilitiesId}>Capabilities</h3>
        <p>{location.capability_summary}</p>
        {location.capability_report.length > 0 ? (
          <ul className="location-details__report">
            {location.capability_report.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        ) : null}
      </section>

      <DangerZone
        inline
        title="Forget this Location"
        description="Forgetting removes the saved record only. It never deletes files."
        action={
          <DisabledHint
            id={forgetHintId}
            reason={
              location.in_use ? "A Flow uses this Location. Forget that Flow first." : undefined
            }
          >
            <ForgetControl
              label="Forget Location"
              title={`Forget ${location.name}?`}
              description={`nodh stops tracking this Location. The files at ${location.target} are not touched.`}
              disabled={location.in_use}
              describedBy={location.in_use ? forgetHintId : undefined}
              isPending={forget.isPending}
              onConfirm={() => forget.mutateAsync(location.id)}
              onDone={onForgotten}
            />
          </DisabledHint>
        }
      />
    </div>
  );
}

/**
 * Location-scope defaults. A Flow uses these unless it sets its own value. Each row
 * saves at once, the same as on Settings › Backups and in Flow Settings.
 *
 * Delete-source applies when this Location is a Flow's source. The rest apply when it
 * is a Flow's destination. The section titles say so, so the rows don't need to.
 */
function DefaultsTab({ location }: { location: LocationSummary }) {
  const deleteDays = useLocationDeleteSourceDays(location.id);
  const pruneDays = useLocationPruneDays(location.id);
  const overrides = useLocationAdvancedBackupOverrides(location.id);
  const setDelete = useSetDeleteSourceDays();
  const unsetDelete = useUnsetDeleteSourceDays();
  const setPrune = useSetPruneDays();
  const unsetPrune = useUnsetPruneDays();
  const setAdvanced = useSetAdvancedBackupSetting();
  const unsetAdvanced = useUnsetAdvancedBackupSetting();
  const advancedPending = setAdvanced.isPending || unsetAdvanced.isPending;
  const scope = { scope: "location" as const, id: location.id };
  const deleteOwn = deleteDays.data ?? null;
  const pruneOwn = pruneDays.data ?? null;
  const writers = asNumber(overrides.data?.writers);
  const sourceId = useId();
  const destinationId = useId();
  const advancedId = useId();

  const setKey = (key: AdvancedBackupKey, value: string) =>
    setAdvanced.mutateAsync({ ...scope, key, value });
  const unsetKey = (key: AdvancedBackupKey) => unsetAdvanced.mutateAsync({ ...scope, key });

  return (
    <div className="location-details__stack">
      <p className="location-details__note">
        For every Flow that uses {location.name}. A Flow can still set its own value. Reset uses the
        default from Settings.
      </p>

      <section className="location-details__section" aria-labelledby={sourceId}>
        <h3 id={sourceId}>When this is the source</h3>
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
        <h4>Global exclude rules</h4>
        <p>Skip a rule to back up those paths in every Flow from this Location.</p>
        <GlobalExcludeSkips target={scope} />
      </section>

      <section className="location-details__section" aria-labelledby={destinationId}>
        <h3 id={destinationId}>When this is the destination</h3>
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
        </dl>
      </section>

      <section className="location-details__section" aria-labelledby={advancedId}>
        <h3 id={advancedId}>Advanced</h3>
        <dl className="flow-detail-settings__list">
          <NumberSetting
            label={WRITERS_LABEL}
            value={locationValue(writers === null ? null : formatWriters(writers))}
            initial={writers}
            unsetText="Not set. Flows use the global default."
            min={1}
            max={64}
            unit="at once"
            resetTo={LOCATION_RESET}
            isPending={advancedPending}
            onSave={(value) => setKey("writers", String(value))}
            onReset={() => unsetKey("writers")}
            hint={WRITERS_HINT}
          />
          {advancedChoices().map((choice) => (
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
    </div>
  );
}
