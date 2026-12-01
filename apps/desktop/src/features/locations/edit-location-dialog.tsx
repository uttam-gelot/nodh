import { useState } from "react";
import { Pencil } from "lucide-react";

import { useUpdateLocation } from "@/app/queries";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { FormField } from "@/components/ui/form-field";
import { IconButton } from "@/components/ui/icon-button";
import { useCheckedName } from "@/features/naming/use-checked-name";
import { getUserFacingMessage } from "@/lib/errors";
import type { LocationSummary } from "@/schemas/app-bootstrap";

/**
 * Renames a Location. Only the name can change: the path is what the Location is, so
 * a different path is a different Location and is added as a new one.
 */
export function EditLocationDialog({ location }: { location: LocationSummary }) {
  const [open, setOpen] = useState(false);

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <IconButton label={`Rename ${location.name}`} type="button">
          <Pencil size={15} aria-hidden="true" />
        </IconButton>
      </DialogTrigger>
      {open ? <EditLocationForm location={location} onDone={() => setOpen(false)} /> : null}
    </Dialog>
  );
}

function EditLocationForm({ location, onDone }: { location: LocationSummary; onDone: () => void }) {
  const update = useUpdateLocation();
  const [name, setName] = useState(location.name);
  const checked = useCheckedName("location", name, location.id);
  const trimmed = name.trim();
  const unchanged = trimmed === location.name;
  const emptyError = trimmed === "" ? "Enter a name." : undefined;
  const nameError = emptyError ?? (unchanged ? undefined : checked.error);

  const save = () => {
    if (unchanged) return onDone();
    update.mutate({ locationId: location.id, name: trimmed }, { onSuccess: onDone });
  };

  return (
    <DialogContent aria-describedby="edit-location-description">
      <DialogHeader>
        <DialogTitle>Rename Location</DialogTitle>
        <DialogDescription id="edit-location-description">
          Flows that use this Location keep working. Backups stay where they are.
        </DialogDescription>
      </DialogHeader>
      <form
        className="edit-dialog__body"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <FormField
          id="edit-location-name"
          label="Name"
          value={name}
          autoFocus
          onChange={(event) => setName(event.target.value)}
          error={nameError}
          hint={nameError ? undefined : "Scripts that use the nodh CLI must use the new name."}
        />
        <dl className="edit-dialog__fixed">
          <div>
            <dt>Path</dt>
            <dd>{location.target}</dd>
          </div>
        </dl>
        <p className="edit-dialog__note">To use a different path, add it as a new Location.</p>
        {update.isError ? (
          <p className="form-field__error" role="alert">
            {getUserFacingMessage(update.error)}
          </p>
        ) : null}
        <div className="dialog__actions">
          <Button type="button" variant="ghost" onClick={onDone} disabled={update.isPending}>
            Cancel
          </Button>
          <Button
            type="submit"
            disabled={!!nameError || (!unchanged && checked.checking) || update.isPending}
          >
            {update.isPending ? "Saving…" : "Save"}
          </Button>
        </div>
      </form>
    </DialogContent>
  );
}
