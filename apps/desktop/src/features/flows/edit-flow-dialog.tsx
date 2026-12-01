import { useState } from "react";
import { Pencil } from "lucide-react";

import { useUpdateFlow } from "@/app/queries";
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
import { PatternListEditor } from "@/features/excludes/pattern-list-editor";
import { useCheckedName } from "@/features/naming/use-checked-name";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/**
 * Edits a Flow's name and exclude rules. Source, destination and destination folder
 * stay fixed: changing them would point the Flow at a different backup, so that is a
 * new Flow instead.
 */
export function EditFlowDialog({ flow }: { flow: FlowSummary }) {
  const [open, setOpen] = useState(false);

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button type="button" variant="secondary">
          <Pencil size={15} aria-hidden="true" /> Edit
        </Button>
      </DialogTrigger>
      {open ? <EditFlowForm flow={flow} onDone={() => setOpen(false)} /> : null}
    </Dialog>
  );
}

function sameList(a: string[], b: string[]) {
  return a.length === b.length && a.every((item, index) => item === b[index]);
}

function EditFlowForm({ flow, onDone }: { flow: FlowSummary; onDone: () => void }) {
  const update = useUpdateFlow();
  const [name, setName] = useState(flow.name);
  const [excludes, setExcludes] = useState(flow.excludes);
  const checked = useCheckedName("flow", name, flow.id);

  const trimmed = name.trim();
  const nameChanged = trimmed !== flow.name;
  const excludesChanged = !sameList(excludes, flow.excludes);
  const nameError = trimmed === "" ? "Enter a name." : nameChanged ? checked.error : undefined;
  const save = () => {
    if (!nameChanged && !excludesChanged) return onDone();
    update.mutate(
      {
        flowId: flow.id,
        name: nameChanged ? trimmed : undefined,
        excludes: excludesChanged ? excludes : undefined,
      },
      { onSuccess: onDone },
    );
  };

  return (
    <DialogContent aria-describedby="edit-flow-description">
      <DialogHeader>
        <DialogTitle>Edit Flow</DialogTitle>
        <DialogDescription id="edit-flow-description">
          Backups stay in the same destination folder, so nothing already backed up moves.
        </DialogDescription>
      </DialogHeader>
      <div className="edit-dialog__body">
        <FormField
          id="edit-flow-name"
          label="Name"
          value={name}
          autoFocus
          onChange={(event) => setName(event.target.value)}
          error={nameError}
          hint={nameError ? undefined : "Scripts that use the nodh CLI must use the new name."}
        />

        <PatternListEditor
          id="edit-flow-exclude"
          title="Always exclude"
          description={
            <>
              Glob patterns. A name such as <code>*.tmp</code> or <code>node_modules</code> matches
              at any depth. A path such as <code>src/build</code> matches from the top of the
              source. Start it with <code>*/</code> to match at any depth. Global rules from
              Settings also apply.
            </>
          }
          patterns={excludes}
          emptyText="No patterns of its own. Only the global rules apply."
          onAdd={(pattern) => {
            setExcludes((current) => [...current, pattern]);
            return true;
          }}
          onRemove={(pattern) =>
            setExcludes((current) => current.filter((item) => item !== pattern))
          }
        />

        <dl className="edit-dialog__fixed">
          <div>
            <dt>Source</dt>
            <dd>{flow.source.name}</dd>
          </div>
          <div>
            <dt>Destination</dt>
            <dd>
              {flow.destination.name} · {flow.destination_prefix}
            </dd>
          </div>
        </dl>
        <p className="edit-dialog__note">
          To back up a different source or to a different destination, create a new Flow.
        </p>

        {update.isError ? (
          <p className="form-field__error" role="alert">
            {getUserFacingMessage(update.error)}
          </p>
        ) : null}
      </div>
      <div className="dialog__actions">
        <Button type="button" variant="ghost" onClick={onDone} disabled={update.isPending}>
          Cancel
        </Button>
        <Button
          type="button"
          onClick={save}
          disabled={!!nameError || (nameChanged && checked.checking) || update.isPending}
        >
          {update.isPending ? "Saving…" : "Save"}
        </Button>
      </div>
    </DialogContent>
  );
}
