import { useMemo, useState } from "react";
import { ArrowRight, ChevronDown, TriangleAlert } from "lucide-react";

import { useAddFlow, useLocations } from "@/app/queries";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Disclosure } from "@/components/ui/disclosure";
import { FormField } from "@/components/ui/form-field";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@/components/ui/menu";
import { PathText } from "@/components/ui/path-text";
import { LocationIcon, locationTypeLabel, reachabilityCopy } from "@/features/flows/flow-location";
import { getUserFacingMessage } from "@/lib/errors";
import type { LocationSummary } from "@/schemas/app-bootstrap";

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

/** Locations to start the form with, as when Home creates a Flow from one card to another. */
export type CreateFlowPrefill = { sourceId?: number; destinationId?: number };

/**
 * The Create Flow window. Flows and Home both open it; Home passes the two Locations
 * the user picked or dragged between.
 */
export function CreateFlowDialog({
  open,
  prefill,
  onClose,
  onCreated,
}: {
  open: boolean;
  prefill?: CreateFlowPrefill;
  onClose: () => void;
  onCreated?: () => void;
}) {
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      {/* Mounted only while open, so each opening starts from the given prefill. */}
      {open ? <CreateFlowForm prefill={prefill} onClose={onClose} onCreated={onCreated} /> : null}
    </Dialog>
  );
}

function CreateFlowForm({
  prefill,
  onClose,
  onCreated,
}: {
  prefill?: CreateFlowPrefill;
  onClose: () => void;
  onCreated?: () => void;
}) {
  const locations = useLocations();
  const addFlow = useAddFlow();
  const [name, setName] = useState("");
  const [sourceId, setSourceId] = useState(() =>
    prefill?.sourceId === undefined ? "" : String(prefill.sourceId),
  );
  const [destinationId, setDestinationId] = useState(() =>
    prefill?.destinationId === undefined ? "" : String(prefill.destinationId),
  );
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
  const availableLocations = useMemo(() => locations.data ?? [], [locations.data]);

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
          onClose();
          onCreated?.();
        },
      },
    );
  };

  return (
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
          hint={
            destination?.kind === "s3"
              ? "Stored directly in the bucket. You cannot change it later."
              : "Stored under the Destination's backup data folder. You cannot change it later."
          }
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
        <Button type="button" variant="ghost" onClick={onClose}>
          Cancel
        </Button>
        <Button type="button" onClick={createFlow} disabled={!canSave || addFlow.isPending}>
          {addFlow.isPending ? "Creating…" : "Create Flow"}
        </Button>
      </div>
    </DialogContent>
  );
}
