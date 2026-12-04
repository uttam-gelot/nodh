import { useId, useState } from "react";
import { ListFilter } from "lucide-react";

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
import { GlobalExcludeSkips } from "@/features/excludes/global-exclude-skips";
import { PatternListEditor } from "@/features/excludes/pattern-list-editor";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";

function sameList(a: string[], b: string[]) {
  return a.length === b.length && a.every((item, index) => item === b[index]);
}

/**
 * Every exclude rule that applies to this Flow, in one place: the Flow's own rules,
 * then the global rules from Settings, each of which this Flow can skip.
 */
export function FlowExcludesSection({ flow }: { flow: FlowSummary }) {
  const headingId = useId();
  const [open, setOpen] = useState(false);

  return (
    <section className="flow-detail-section" aria-labelledby={headingId}>
      <div className="flow-detail-section__header">
        <div>
          <h2 id={headingId}>Exclude rules</h2>
          <p>Files and folders that this Flow does not back up.</p>
        </div>
        <Dialog open={open} onOpenChange={setOpen}>
          <DialogTrigger asChild>
            <Button type="button" variant="secondary">
              <ListFilter size={15} aria-hidden="true" /> Edit rules
            </Button>
          </DialogTrigger>
          {open ? <ExcludeRulesForm flow={flow} onDone={() => setOpen(false)} /> : null}
        </Dialog>
      </div>

      <div className="exclude-rules__group">
        <h3>This Flow</h3>
        {flow.excludes.length ? (
          <div className="global-skips">
            <ul aria-label="This Flow's exclude rules">
              {flow.excludes.map((pattern) => (
                <li key={pattern}>
                  <code>{pattern}</code>
                </li>
              ))}
            </ul>
          </div>
        ) : (
          <p className="pattern-list__note">No rules of its own.</p>
        )}
      </div>

      <div className="exclude-rules__group">
        <h3>From Settings</h3>
        <GlobalExcludeSkips
          target={{ scope: "flow", id: flow.id }}
          source={{ id: flow.source.id, name: flow.source.name }}
        />
      </div>
    </section>
  );
}

function ExcludeRulesForm({ flow, onDone }: { flow: FlowSummary; onDone: () => void }) {
  const update = useUpdateFlow();
  const [excludes, setExcludes] = useState(flow.excludes);

  const save = () => {
    if (sameList(excludes, flow.excludes)) return onDone();
    update.mutate({ flowId: flow.id, excludes }, { onSuccess: onDone });
  };

  return (
    <DialogContent aria-describedby="flow-excludes-description">
      <DialogHeader>
        <DialogTitle>Exclude rules</DialogTitle>
        <DialogDescription id="flow-excludes-description">
          Rules for {flow.name} only. The global rules from Settings also apply.
        </DialogDescription>
      </DialogHeader>
      <div className="edit-dialog__body">
        <PatternListEditor
          id="flow-exclude"
          title="Always exclude"
          description={
            <>
              Glob patterns. A name such as <code>*.tmp</code> or <code>node_modules</code> matches
              at any depth. A path such as <code>src/build</code> matches from the top of the
              source. Start it with <code>*/</code> to match at any depth.
            </>
          }
          patterns={excludes}
          emptyText="No rules of its own. Only the global rules apply."
          onAdd={(pattern) => {
            setExcludes((current) => [...current, pattern]);
            return true;
          }}
          onRemove={(pattern) =>
            setExcludes((current) => current.filter((item) => item !== pattern))
          }
        />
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
        <Button type="button" onClick={save} disabled={update.isPending}>
          {update.isPending ? "Saving…" : "Save"}
        </Button>
      </div>
    </DialogContent>
  );
}
