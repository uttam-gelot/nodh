import { useEffect, useRef, useState } from "react";

import { getDeleteSourceDaysSettings, previewDeleteSource } from "@/app/api";
import { useBackupOperationStore } from "@/app/backup-operations";
import { useFlows } from "@/app/queries";
import { DeleteSourceDialog } from "@/features/operations/delete-source-control";
import type { BackupRunResult } from "@/schemas/backup-operation";

/**
 * Backup outcomes worth offering source deletion after. Excludes `failed` (nothing
 * trustworthy was verified this run) and `stopped` (the operator interrupted it on
 * purpose, and asking about a destructive follow-up right after is the wrong moment).
 */
const OFFER_ELIGIBLE_STATUSES = new Set<BackupRunResult["status"]>([
  "complete",
  "no_changes",
  "partial_failure",
]);

/**
 * Headless, app-shell-mounted controller for the post-backup "delete source" popup.
 *
 * Watches every Flow's backup result (not delete-source's own result, which would be
 * circular) for a fresh, non-failed completion, and if `delete_source_days` resolves
 * to a value for that Flow and at least one file clears it, queues the same
 * {@link DeleteSourceDialog} the Danger Zone entry uses in Flow Detail, auto-opened.
 *
 * Mounted once regardless of route (Dashboard or Flow Detail), since a backup can be
 * launched from either surface and the popup is meant to grab attention wherever the
 * user is. See the design conversation this shipped from. Never fires for the
 * `--auto` batch flow: `useRunAutoBackup` *does* write a result into `resultByFlow`
 * for each flow it touches, but every one of those shares the batch's single fixed
 * `operation_id` (`"auto-backup"`), unlike a manual single-Flow run's
 * `backup-flow-${id}`. That is the signal this filters on, not merely "a result
 * exists."
 */
export function DeleteSourceOfferHost() {
  const flows = useFlows();
  const [queue, setQueue] = useState<number[]>([]);
  const lastSeenResult = useRef<Record<number, BackupRunResult | undefined>>({});

  useEffect(() => {
    const considerOffering = async (flowId: number) => {
      try {
        const settings = await getDeleteSourceDaysSettings(flowId);
        if (!settings.effective) return;
        const preview = await previewDeleteSource(flowId, settings.effective);
        if (preview.candidate_count > 0) {
          setQueue((current) => (current.includes(flowId) ? current : [...current, flowId]));
        }
      } catch {
        // A Flow that can't be previewed (e.g. its source just went unreachable) is
        // not worth surfacing a popup error for. The Danger Zone entry still exists
        // for a deliberate attempt, which will show the real error there.
      }
    };

    return useBackupOperationStore.subscribe((state) => {
      for (const [key, result] of Object.entries(state.resultByFlow)) {
        const flowId = Number(key);
        if (!result || lastSeenResult.current[flowId] === result) continue;
        lastSeenResult.current[flowId] = result;
        const isSingleFlowRun = result.operation_id.startsWith("backup-flow-");
        if (isSingleFlowRun && OFFER_ELIGIBLE_STATUSES.has(result.status)) {
          void considerOffering(flowId);
        }
      }
    });
  }, []);

  const currentFlowId = queue[0];
  const currentFlow = flows.data?.find((flow) => flow.id === currentFlowId);

  if (!currentFlow) return null;

  return (
    <DeleteSourceDialog
      flow={currentFlow}
      open
      onOpenChange={(open) => {
        if (!open) setQueue((current) => current.slice(1));
      }}
    />
  );
}
