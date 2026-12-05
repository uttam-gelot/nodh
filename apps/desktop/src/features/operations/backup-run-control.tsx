import { PathText } from "@/components/ui/path-text";
import { useId, useState } from "react";
import { CheckCircle2, OctagonAlert, Play, Square, TriangleAlert, Wrench } from "lucide-react";

import { useBackupOperation } from "@/app/backup-operations";
import { useRequestStopOperation, useRunBackup } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { DisabledHint } from "@/components/ui/disabled-hint";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { ProgressRow } from "@/components/ui/progress-row";
import { type StatusTone } from "@/components/ui/status-badge";
import { reachabilityCopy } from "@/features/flows/flow-location";
import { getFlowStatus } from "@/features/flows/flow-status";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import type { BackupProgress, BackupRunResult } from "@/schemas/backup-operation";

type BackupRunControlProps = {
  flow: FlowSummary;
  surface: "card" | "detail";
  showInlineStatus?: boolean;
  onOpenAdvancedRepair?: () => void;
};

export function formatBackupBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = units[0];
  for (let index = 1; index < units.length && value >= 1024; index += 1) {
    value /= 1024;
    unit = units[index];
  }
  return `${value >= 10 ? value.toFixed(0) : value.toFixed(1)} ${unit}`;
}

function operationId(flow: FlowSummary) {
  return `backup-flow-${flow.id}`;
}

function hardReachabilityIssue(location: LocationSummary, role: "Source" | "Destination") {
  if (location.reachability === "reachable") return null;
  return `${role} ${location.name}: ${reachabilityCopy(location)}.`;
}

function capabilityWarnings(flow: FlowSummary) {
  return [flow.source, flow.destination].flatMap((location) =>
    location.capability_summary === "Full metadata fidelity"
      ? []
      : location.capability_report.length
        ? location.capability_report
        : [`${location.name}: ${location.capability_summary}.`],
  );
}

function preflight(flow: FlowSummary) {
  return {
    hardIssues: [
      hardReachabilityIssue(flow.source, "Source"),
      hardReachabilityIssue(flow.destination, "Destination"),
    ].filter(Boolean) as string[],
    warnings: capabilityWarnings(flow),
  };
}

/** The counts line under the progress bar, without the current path. */
function progressDetail(progress: BackupProgress) {
  if (!progress.total_known) {
    return progress.files_known > 0 ? `${progress.files_known} found so far` : "Looking for files";
  }

  const byteText =
    progress.bytes_known > 0
      ? `${formatBackupBytes(progress.bytes_done)} of ${formatBackupBytes(progress.bytes_known)}`
      : "No bytes to copy";
  return `${progress.files_done} of ${progress.files_known} entries, ${byteText}`;
}

function resultTone(result: BackupRunResult): StatusTone {
  if (result.status === "complete" || result.status === "no_changes") return "safe";
  if (result.status === "partial_failure") return "needs-backup";
  return "failed";
}

/**
 * Live progress for one run. The page around it already shows a "Running" badge, so
 * the panel shows only the phase, the bar, the counts and the file in flight.
 */
function BackupProgressPanel({ progress }: { progress: BackupProgress }) {
  return (
    <section className="backup-progress" aria-label="Backup progress">
      <ProgressRow
        label={progress.phase}
        detail={progressDetail(progress)}
        value={progress.percent ?? undefined}
        note={progress.current_path ?? undefined}
      />
    </section>
  );
}

function BackupResultPanel({
  result,
  onDismiss,
  onOpenAdvancedRepair,
}: {
  result: BackupRunResult;
  onDismiss: () => void;
  onOpenAdvancedRepair?: () => void;
}) {
  const tone = resultTone(result);
  const diverged = result.status === "diverged";

  return (
    <section className={`backup-result backup-result--${tone}`} role="status" aria-live="polite">
      <div className="backup-result__header">
        {tone === "safe" ? (
          <CheckCircle2 size={17} aria-hidden="true" />
        ) : (
          <TriangleAlert size={17} aria-hidden="true" />
        )}
        <div>
          <h3>
            {diverged
              ? "Catalog needs rebuilding"
              : result.status === "no_changes"
                ? "No changes"
                : result.flow_name}
          </h3>
          <p>{result.message}</p>
        </div>
        <button type="button" onClick={onDismiss}>
          Dismiss
        </button>
      </div>
      {diverged ? (
        onOpenAdvancedRepair ? (
          <div className="backup-result__recovery">
            <p>
              Another machine has backed up to this destination since this catalog last saw it.
              Rebuild the index from the destination before running this Flow again.
            </p>
            <Button type="button" variant="secondary" onClick={onOpenAdvancedRepair}>
              <Wrench size={15} aria-hidden="true" /> Rebuild Index
            </Button>
          </div>
        ) : null
      ) : (
        <>
          <dl className="backup-result__metrics">
            <div>
              <dt>Files copied</dt>
              <dd>{result.files_copied}</dd>
            </div>
            <div>
              <dt>Data copied</dt>
              <dd>{formatBackupBytes(result.bytes_copied)}</dd>
            </div>
            <div>
              <dt>Files checked</dt>
              <dd>{result.files_seen}</dd>
            </div>
            <div>
              <dt>Failed</dt>
              <dd>{result.files_failed}</dd>
            </div>
          </dl>
          {result.failed_paths.length > 0 ? (
            <div className="backup-result__failures">
              <strong>Failed paths</strong>
              <ul>
                {result.failed_paths.slice(0, 6).map((path) => (
                  <li key={path}>
                    <PathText path={path} />
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}

export function BackupRunControl({
  flow,
  surface,
  showInlineStatus = true,
  onOpenAdvancedRepair,
}: BackupRunControlProps) {
  const [dialogOpen, setDialogOpen] = useState(false);
  const operation = useBackupOperation(flow.id);
  const runBackup = useRunBackup();
  const requestStop = useRequestStopOperation();
  const status = getFlowStatus(flow);
  const runDisabledReason = status.tone === "missing" ? status.reason : undefined;
  const runDisabledHintId = useId();
  const checks = preflight(flow);
  const isRunning = Boolean(operation.active);
  const canRun = checks.hardIssues.length === 0 && !isRunning;
  const compact = surface === "card";

  const startBackup = async () => {
    if (!canRun) return;
    setDialogOpen(false);
    await runBackup.mutateAsync(flow.id);
  };

  const stopBackup = () => {
    const activeOperationId = operation.active?.operation_id ?? operationId(flow);
    void requestStop.mutateAsync(activeOperationId);
  };

  return (
    <div className={compact ? "backup-run backup-run--compact" : "backup-run"}>
      {operation.active ? (
        <Button
          type="button"
          variant="secondary"
          size={compact ? "small" : "default"}
          onClick={stopBackup}
          disabled={requestStop.isPending}
        >
          <Square size={15} aria-hidden="true" /> Stop after current file
        </Button>
      ) : (
        <DisabledHint id={runDisabledHintId} reason={runDisabledReason}>
          <Button
            type="button"
            size={compact ? "small" : "default"}
            onClick={() => setDialogOpen(true)}
            disabled={status.tone === "missing"}
            aria-describedby={runDisabledReason ? runDisabledHintId : undefined}
          >
            <Play size={15} aria-hidden="true" /> Run Backup
          </Button>
        </DisabledHint>
      )}

      {showInlineStatus && operation.error ? (
        <p className="backup-run__error" role="alert">
          <OctagonAlert size={15} aria-hidden="true" /> {operation.error}
        </p>
      ) : null}
      {showInlineStatus && operation.result && !compact ? (
        <BackupResultPanel
          result={operation.result}
          onDismiss={operation.clearResult}
          onOpenAdvancedRepair={onOpenAdvancedRepair}
        />
      ) : null}
      {showInlineStatus && operation.result && compact ? (
        <p className="backup-run__compact-result" role="status">
          {operation.result.message}
        </p>
      ) : null}

      <Dialog open={dialogOpen} onOpenChange={setDialogOpen}>
        <DialogContent className="backup-preflight-dialog" aria-describedby="backup-preflight-copy">
          <DialogHeader>
            <DialogTitle>Run Backup</DialogTitle>
            <DialogDescription id="backup-preflight-copy">
              nodh will copy changes from {flow.source.name} to {flow.destination.name}.
            </DialogDescription>
          </DialogHeader>
          <div className="backup-preflight">
            <section>
              <h3>Preflight</h3>
              <ul>
                <li>
                  <CheckCircle2 size={15} aria-hidden="true" />
                  Source Location: {reachabilityCopy(flow.source)}
                </li>
                <li>
                  <CheckCircle2 size={15} aria-hidden="true" />
                  Destination Location: {reachabilityCopy(flow.destination)}
                </li>
                <li>
                  <CheckCircle2 size={15} aria-hidden="true" />
                  Flow lock and catalog snapshot will be checked before writing.
                </li>
              </ul>
            </section>
            {checks.hardIssues.length > 0 ? (
              <section className="backup-preflight__issues" role="alert">
                <h3>Fix before running</h3>
                <ul>
                  {checks.hardIssues.map((issue) => (
                    <li key={issue}>
                      <OctagonAlert size={15} aria-hidden="true" />
                      {issue}
                    </li>
                  ))}
                </ul>
              </section>
            ) : null}
            {checks.warnings.length > 0 ? (
              <section className="backup-preflight__warnings">
                <h3>Capability warnings</h3>
                <ul>
                  {checks.warnings.slice(0, 4).map((warning) => (
                    <li key={warning}>
                      <TriangleAlert size={15} aria-hidden="true" />
                      {warning}
                    </li>
                  ))}
                </ul>
              </section>
            ) : null}
          </div>
          <div className="dialog__actions">
            <DialogClose asChild>
              <Button type="button" variant="secondary">
                Cancel
              </Button>
            </DialogClose>
            <Button type="button" onClick={() => void startBackup()} disabled={!canRun}>
              <Play size={15} aria-hidden="true" /> Run Backup
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}

/**
 * One progress row for a running Flow, for lists of several runs such as the
 * Dashboard. Before the first progress event arrives the bar loops with no counts.
 */
export function LiveBackupProgress({ flow }: { flow: FlowSummary }) {
  const progress = useBackupOperation(flow.id).active;

  return (
    <ProgressRow
      label={flow.name}
      detail={
        progress ? progressDetail(progress) : `${flow.source.name} to ${flow.destination.name}`
      }
      value={progress?.percent ?? undefined}
      note={progress?.current_path ?? undefined}
    />
  );
}

export function BackupRunStatus({
  flow,
  onOpenAdvancedRepair,
}: {
  flow: FlowSummary;
  onOpenAdvancedRepair?: () => void;
}) {
  const operation = useBackupOperation(flow.id);

  if (operation.active) {
    return <BackupProgressPanel progress={operation.active} />;
  }

  if (operation.result) {
    return (
      <BackupResultPanel
        result={operation.result}
        onDismiss={operation.clearResult}
        onOpenAdvancedRepair={onOpenAdvancedRepair}
      />
    );
  }

  if (operation.error) {
    return (
      <p className="backup-run__error" role="alert">
        <OctagonAlert size={15} aria-hidden="true" /> {operation.error}
      </p>
    );
  }

  const status = getFlowStatus(flow);
  if (status.tone === "missing") {
    return (
      <div className="flow-detail-note" role="status">
        <TriangleAlert size={16} aria-hidden="true" />
        <p>
          <strong>Cannot back up yet.</strong> {status.reason}
        </p>
      </div>
    );
  }

  return (
    <div className="flow-detail-note flow-detail-note--ready">
      <CheckCircle2 size={16} aria-hidden="true" />
      <p>Ready to run. nodh will check the Flow lock and catalog state before writing.</p>
    </div>
  );
}

export { BackupProgressPanel, BackupResultPanel };
