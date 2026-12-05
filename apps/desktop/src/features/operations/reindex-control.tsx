import { PathText } from "@/components/ui/path-text";
import { useId, useState } from "react";
import { CheckCircle2, RefreshCw, TriangleAlert, Wrench } from "lucide-react";

import { useBackupOperation } from "@/app/backup-operations";
import { useReindexPreview, useRequestStopOperation, useRunReindex } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { DisabledHint } from "@/components/ui/disabled-hint";
import { Disclosure } from "@/components/ui/disclosure";
import { ProgressRow } from "@/components/ui/progress-row";
import { StatusBadge, type StatusTone } from "@/components/ui/status-badge";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { ReindexRunResult } from "@/schemas/backup-operation";
import { formatBytes } from "@/lib/format";

function reindexResultTone(result: ReindexRunResult): StatusTone {
  if (result.status === "complete") return "safe";
  if (result.status === "partial_failure" || result.status === "stopped") return "needs-backup";
  return "failed";
}

function ReindexResultPanel({
  result,
  onDismiss,
}: {
  result: ReindexRunResult;
  onDismiss: () => void;
}) {
  const tone = reindexResultTone(result);

  return (
    <section className={`reindex-result reindex-result--${tone}`} role="status" aria-live="polite">
      <div className="reindex-result__header">
        {tone === "safe" ? (
          <CheckCircle2 size={17} aria-hidden="true" />
        ) : (
          <TriangleAlert size={17} aria-hidden="true" />
        )}
        <div>
          <h3>{result.flow_name}</h3>
          <p>{result.message}</p>
        </div>
        <button type="button" onClick={onDismiss}>
          Dismiss
        </button>
      </div>
      <dl className="reindex-result__metrics">
        <div>
          <dt>From snapshot</dt>
          <dd>{result.seeded_from_snapshot}</dd>
        </div>
        <div>
          <dt>Reconstructed</dt>
          <dd>{result.reconstructed}</dd>
        </div>
        <div>
          <dt>Data re-hashed</dt>
          <dd>{formatBytes(result.bytes_hashed)}</dd>
        </div>
        <div>
          <dt>Source-confirmed</dt>
          <dd>{result.source_confirmed}</dd>
        </div>
        <div>
          <dt>Destination-only</dt>
          <dd>{result.degraded}</dd>
        </div>
        <div>
          <dt>Failed</dt>
          <dd>{result.failed}</dd>
        </div>
      </dl>
      {result.failed_paths.length > 0 ? (
        <div className="reindex-result__issues">
          <strong>Could not be reconstructed</strong>
          <ul>
            {result.failed_paths.slice(0, 8).map((path) => (
              <li key={path}>
                <PathText path={path} />
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </section>
  );
}

/**
 * The full Rebuild Index flow as a controlled dialog: explanation, preview,
 * confirmation, progress, and result. No trigger of its own: a caller decides when it
 * opens, either the Flow Detail advanced repair entry or a diverged-catalog recovery
 * prompt surfaced from a failed Run Backup.
 */
export function ReindexDialog({
  flow,
  open,
  onOpenChange,
  divergedRecovery = false,
}: {
  flow: FlowSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /**
   * True when this dialog was opened to recover from a diverged catalog: another
   * machine backed up to this destination and this machine's catalog disagrees with
   * it. Shows copy naming the destination as the source of truth for the rebuild.
   */
  divergedRecovery?: boolean;
}) {
  const [allowUnreachableSource, setAllowUnreachableSource] = useState(false);
  const [acknowledged, setAcknowledged] = useState(false);

  const preview = useReindexPreview(flow.id, open);
  const runReindex = useRunReindex();
  const requestStop = useRequestStopOperation();
  const activeOperation = useBackupOperation(flow.id).active;
  const isReindexRunning = activeOperation?.operation_id.startsWith("reindex-flow-") ?? false;
  const isAnotherOperationRunning = Boolean(activeOperation && !isReindexRunning);

  const canRebuild = acknowledged && !runReindex.isPending && !activeOperation;
  const rebuildDisabledReason = canRebuild
    ? undefined
    : isAnotherOperationRunning
      ? "Another operation is running for this Flow. Finish it before rebuilding."
      : !acknowledged
        ? "Confirm the rebuild first."
        : undefined;
  const rebuildDisabledHintId = useId();

  const reset = () => {
    setAcknowledged(false);
    runReindex.reset();
  };

  const startRebuild = async () => {
    if (!canRebuild) return;
    await runReindex.mutateAsync({ flowId: flow.id, allowUnreachableSource });
    setAcknowledged(false);
  };

  const stopRebuild = () => {
    const operationId = activeOperation?.operation_id ?? `reindex-flow-${flow.id}`;
    void requestStop.mutateAsync(operationId);
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) reset();
        onOpenChange(next);
      }}
    >
      <DialogContent className="reindex-dialog" aria-describedby="reindex-dialog-description">
        <DialogHeader>
          <DialogTitle>Rebuild Index</DialogTitle>
          <DialogDescription id="reindex-dialog-description">
            Discards {flow.name}&apos;s local catalog rows and rebuilds them from what is on the
            destination. Use this when the catalog is lost, corrupted, or another machine has backed
            up to this destination without this one knowing.
          </DialogDescription>
        </DialogHeader>

        <div className="reindex-dialog__body">
          <Disclosure title="How the rebuild decides what to trust">
            <ul className="reindex-dialog__evidence">
              <li>
                A path still covered by the destination&apos;s own end-of-run snapshot is trusted
                verbatim. It is a tested export of a real run, not a guess.
              </li>
              <li>
                Everything else is rebuilt by walking the destination and re-hashing its bytes. If
                the source is still reachable, re-reading it confirms the row as Verified, with the
                same evidence a normal verify produces.
              </li>
              <li>
                If the source can&apos;t be reached, the row can optionally be reconstructed from
                the destination and its metadata alone, landing as Copied, never Verified. It will
                not be eligible for Delete Source until a real backup confirms it.
              </li>
            </ul>
          </Disclosure>

          <section className="reindex-dialog__option">
            <label>
              <Checkbox
                checked={allowUnreachableSource}
                onCheckedChange={(checked) => setAllowUnreachableSource(checked === true)}
              />
              <span>
                Reconstruct rows even when the source can&apos;t be reached, from destination
                evidence only.
              </span>
            </label>
          </section>

          {preview.isPending ? (
            <section className="reindex-dialog__state" aria-busy="true">
              <RefreshCw size={17} aria-hidden="true" />
              <div>
                <h3>Reading the catalog</h3>
                <p>Nothing is discarded yet.</p>
              </div>
            </section>
          ) : null}

          {preview.isError ? (
            <section className="reindex-dialog__state reindex-dialog__state--error" role="alert">
              <TriangleAlert size={17} aria-hidden="true" />
              <div>
                <h3>Could not read the current catalog</h3>
                <p>{getUserFacingMessage(preview.error)}</p>
              </div>
              <Button type="button" variant="secondary" onClick={() => void preview.refetch()}>
                <RefreshCw size={15} aria-hidden="true" /> Try Again
              </Button>
            </section>
          ) : null}

          {preview.data ? (
            <section className="reindex-confirm" aria-labelledby="reindex-confirm-heading">
              <h3 id="reindex-confirm-heading">Confirm rebuild</h3>
              {divergedRecovery ? (
                <p>
                  Another machine has backed up to {flow.destination.name} since this catalog last
                  agreed with it. This rebuild treats what is actually on {flow.destination.name} as
                  the source of truth and discards this machine&apos;s disagreeing local catalog
                  rows.
                </p>
              ) : null}
              <p>
                This discards <strong>{preview.data.existing_rows}</strong> local catalog row(s)
                currently tracked for {flow.name} and rebuilds them from the destination. No files
                on the destination are changed or deleted.
              </p>
              <label className="reindex-confirm__checkbox">
                <Checkbox
                  checked={acknowledged}
                  onCheckedChange={(checked) => setAcknowledged(checked === true)}
                />
                <span>I understand this discards and rebuilds the local catalog rows.</span>
              </label>
            </section>
          ) : null}

          {isAnotherOperationRunning ? (
            <section className="reindex-dialog__state" role="status">
              <TriangleAlert size={17} aria-hidden="true" />
              <div>
                <h3>Another operation is running</h3>
                <p>Finish the current operation for this Flow before rebuilding its index.</p>
              </div>
            </section>
          ) : null}

          {activeOperation ? (
            <section className="reindex-progress" aria-live="polite">
              <div className="reindex-progress__header">
                <span>
                  <strong>{activeOperation.phase}</strong>
                  <small>{activeOperation.current_path ?? "Reading the destination"}</small>
                </span>
                <StatusBadge tone="running">Running</StatusBadge>
              </div>
              <ProgressRow
                label="Rebuild progress"
                detail={`${activeOperation.files_done} row(s) rebuilt`}
                value={activeOperation.percent ?? undefined}
              />
            </section>
          ) : null}

          {runReindex.error ? (
            <p className="reindex-dialog__error" role="alert">
              <TriangleAlert size={15} aria-hidden="true" />{" "}
              {getUserFacingMessage(runReindex.error)}
            </p>
          ) : null}

          {runReindex.data ? (
            <ReindexResultPanel result={runReindex.data} onDismiss={() => runReindex.reset()} />
          ) : null}
        </div>

        <div className="dialog__actions">
          <DialogClose asChild>
            <Button type="button" variant="secondary">
              Close
            </Button>
          </DialogClose>
          {isReindexRunning ? (
            <Button type="button" variant="secondary" onClick={stopRebuild}>
              Stop After Current File
            </Button>
          ) : (
            <DisabledHint id={rebuildDisabledHintId} reason={rebuildDisabledReason}>
              <Button
                type="button"
                onClick={() => void startRebuild()}
                disabled={!canRebuild}
                aria-describedby={rebuildDisabledReason ? rebuildDisabledHintId : undefined}
              >
                <Wrench size={15} aria-hidden="true" /> Rebuild Index
              </Button>
            </DisabledHint>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

/**
 * Flow Detail advanced repair trigger button. No dialog of its own: the caller renders
 * one shared {@link ReindexDialog} so a diverged-catalog recovery prompt elsewhere on
 * the page can open the same dialog instance.
 */
export function AdvancedRepairControl({ onOpen }: { onOpen: () => void }) {
  return (
    <Button type="button" variant="secondary" onClick={onOpen}>
      <Wrench size={15} aria-hidden="true" /> Rebuild Index
    </Button>
  );
}
