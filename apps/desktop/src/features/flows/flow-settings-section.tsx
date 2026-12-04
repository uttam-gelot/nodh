import { useState } from "react";
import { Pencil } from "lucide-react";

import { useUpdateFlow } from "@/app/queries";
import { IconButton } from "@/components/ui/icon-button";
import { InlineRenameForm } from "@/features/naming/inline-rename-form";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/**
 * What the Flow is: its name, source and destination. Only the name can change, in
 * place. Source, destination and destination folder stay fixed: changing them would
 * point the Flow at a different backup, so that is a new Flow instead.
 */
export function FlowSettingsSection({ flow }: { flow: FlowSummary }) {
  const update = useUpdateFlow();
  const [renaming, setRenaming] = useState(false);
  const stopRenaming = () => {
    update.reset();
    setRenaming(false);
  };

  return (
    <section className="flow-detail-section" aria-labelledby="flow-settings-heading">
      <div className="flow-detail-section__header">
        <div>
          <h2 id="flow-settings-heading">Flow settings</h2>
          <p className="flow-settings__note">
            Only the name can change. To back up a different source or to a different destination,
            create a new Flow.
          </p>
        </div>
      </div>
      <dl className="flow-settings__facts">
        <div>
          <dt>Name</dt>
          <dd>
            {renaming ? (
              <InlineRenameForm
                compact
                kind="flow"
                id={flow.id}
                currentName={flow.name}
                hint="Backups stay where they are. Scripts that use the nodh CLI must use the new name."
                isPending={update.isPending}
                saveError={update.isError ? getUserFacingMessage(update.error) : undefined}
                onSave={(name) =>
                  update.mutate({ flowId: flow.id, name }, { onSuccess: stopRenaming })
                }
                onDone={stopRenaming}
              />
            ) : (
              <span className="flow-settings__name">
                <span className="flow-settings__name-text">{flow.name}</span>
                <IconButton
                  label={`Rename ${flow.name}`}
                  type="button"
                  className="flow-settings__rename"
                  onClick={() => setRenaming(true)}
                >
                  <Pencil size={13} aria-hidden="true" />
                </IconButton>
              </span>
            )}
          </dd>
        </div>
        <div>
          <dt>Source</dt>
          <dd>{flow.source.name}</dd>
        </div>
        <div>
          <dt>Destination</dt>
          <dd>{flow.destination.name}</dd>
        </div>
        <div>
          <dt>Destination folder</dt>
          <dd>{flow.destination_prefix}</dd>
        </div>
      </dl>
    </section>
  );
}
