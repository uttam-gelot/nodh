import { useId, useState } from "react";

import { useUpdateLocation } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { useCheckedName } from "@/features/naming/use-checked-name";
import { getUserFacingMessage } from "@/lib/errors";
import type { LocationSummary } from "@/schemas/app-bootstrap";

/**
 * Renames a Location in place, where its name shows. Only the name can change: the
 * path is what the Location is, so a different path is a different Location and is
 * added as a new one. Enter saves and Escape cancels.
 */
export function RenameLocationForm({
  location,
  onDone,
}: {
  location: LocationSummary;
  onDone: () => void;
}) {
  const inputId = useId();
  const messageId = useId();
  const update = useUpdateLocation();
  const [name, setName] = useState(location.name);
  const checked = useCheckedName("location", name, location.id);
  const trimmed = name.trim();
  const unchanged = trimmed === location.name;
  const emptyError = trimmed === "" ? "Enter a name." : undefined;
  const nameError = emptyError ?? (unchanged ? undefined : checked.error);
  const error = nameError ?? (update.isError ? getUserFacingMessage(update.error) : undefined);

  const save = () => {
    if (unchanged) return onDone();
    update.mutate({ locationId: location.id, name: trimmed }, { onSuccess: onDone });
  };

  return (
    <form
      className="rename-location"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
      onKeyDown={(event) => {
        // Escape leaves the editor, not the window around it.
        if (event.key === "Escape") {
          event.stopPropagation();
          onDone();
        }
      }}
    >
      <div className="rename-location__row">
        <label htmlFor={inputId} className="sr-only">
          Name
        </label>
        <input
          id={inputId}
          className="rename-location__input"
          value={name}
          autoFocus
          aria-invalid={!!nameError}
          aria-describedby={messageId}
          onChange={(event) => setName(event.target.value)}
        />
        <Button
          type="submit"
          disabled={!!nameError || (!unchanged && checked.checking) || update.isPending}
        >
          {update.isPending ? "Saving…" : "Save"}
        </Button>
        <Button type="button" variant="ghost" disabled={update.isPending} onClick={onDone}>
          Cancel
        </Button>
      </div>
      <p
        id={messageId}
        className={error ? "rename-location__error" : "rename-location__hint"}
        role={error ? "alert" : undefined}
      >
        {error ?? "Flows keep working. Scripts that use the nodh CLI must use the new name."}
      </p>
    </form>
  );
}
