import { useUpdateLocation } from "@/app/queries";
import { InlineRenameForm } from "@/features/naming/inline-rename-form";
import { getUserFacingMessage } from "@/lib/errors";
import type { LocationSummary } from "@/schemas/app-bootstrap";

/**
 * Renames a Location where its name shows. Only the name can change: the path is what
 * the Location is, so a different path is a different Location and is added as a new one.
 */
export function RenameLocationForm({
  location,
  onDone,
}: {
  location: LocationSummary;
  onDone: () => void;
}) {
  const update = useUpdateLocation();

  return (
    <InlineRenameForm
      kind="location"
      id={location.id}
      currentName={location.name}
      hint="Flows keep working. Scripts that use the nodh CLI must use the new name."
      isPending={update.isPending}
      saveError={update.isError ? getUserFacingMessage(update.error) : undefined}
      onSave={(name) => update.mutate({ locationId: location.id, name }, { onSuccess: onDone })}
      onDone={onDone}
    />
  );
}
