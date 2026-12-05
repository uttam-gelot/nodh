import { PathText } from "@/components/ui/path-text";
import { useId, useState } from "react";
import { CheckCircle2, RefreshCw, ShieldCheck, Square, TriangleAlert } from "lucide-react";

import { useBackupOperation, useVerifyOperation } from "@/app/backup-operations";
import { useRequestStopOperation, useRunVerify } from "@/app/queries";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { DisabledHint } from "@/components/ui/disabled-hint";
import { ProgressRow } from "@/components/ui/progress-row";
import { StatusBadge, type StatusTone } from "@/components/ui/status-badge";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { VerifyRunResult } from "@/schemas/backup-operation";

import { formatBackupBytes } from "./backup-run-control";

type VerifyBackupControlProps = {
  flow: FlowSummary;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
};

type VerifyMode = "unchecked" | "all";

function resultTone(result: VerifyRunResult): StatusTone {
  if (result.status === "passed") return "safe";
  if (result.status === "partial" || result.status === "stopped") return "needs-backup";
  return "failed";
}

function modeCopy(mode: VerifyMode) {
  return mode === "all"
    ? "Re-read every backed-up file, including files already verified before."
    : "Check copied files that have not been verified yet.";
}

function VerifyResultPanel({
  result,
  onDismiss,
}: {
  result: VerifyRunResult;
  onDismiss: () => void;
}) {
  const tone = resultTone(result);

  return (
    <section className={`verify-result verify-result--${tone}`} role="status" aria-live="polite">
      <div className="verify-result__header">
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

      <dl className="verify-result__metrics">
        <div>
          <dt>Checked</dt>
          <dd>{result.files_checked}</dd>
        </div>
        <div>
          <dt>Verified</dt>
          <dd>{result.files_verified}</dd>
        </div>
        <div>
          <dt>Read</dt>
          <dd>{formatBackupBytes(result.bytes_hashed)}</dd>
        </div>
        <div>
          <dt>Issues</dt>
          <dd>{result.mismatched + result.missing}</dd>
        </div>
      </dl>

      {result.failed_paths.length > 0 ? (
        <div className="verify-result__issues">
          <strong>Files needing attention</strong>
          <ul>
            {result.failed_paths.slice(0, 8).map((issue, index) => (
              <li key={`${issue.kind}-${issue.path}-${index}`}>
                <PathText path={issue.path || "Destination"} />
                <small>{issue.reason}</small>
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      {result.warnings.length > 0 ? (
        <div className="verify-result__warnings">
          <strong>Notes</strong>
          <ul>
            {result.warnings.map((warning) => (
              <li key={warning}>{warning}</li>
            ))}
          </ul>
        </div>
      ) : null}
    </section>
  );
}

export function VerifyBackupControl({ flow, open, onOpenChange }: VerifyBackupControlProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false);
  const [mode, setMode] = useState<VerifyMode>("unchecked");
  const dialogOpen = open ?? uncontrolledOpen;
  const setDialogOpen = onOpenChange ?? setUncontrolledOpen;
  const activeOperation = useBackupOperation(flow.id).active;
  const verifyOperation = useVerifyOperation(flow.id);
  const runVerify = useRunVerify();
  const requestStop = useRequestStopOperation();
  const isVerifyRunning = activeOperation?.operation_id.startsWith("verify-flow-") ?? false;
  const isAnotherOperationRunning = Boolean(activeOperation && !isVerifyRunning);
  const canRun = !runVerify.isPending && !activeOperation;
  const runDisabledReason = canRun
    ? undefined
    : isAnotherOperationRunning
      ? "Another operation is running for this Flow. Finish it before verifying."
      : runVerify.isPending
        ? "Verify is already running."
        : undefined;
  const runDisabledHintId = useId();

  const startVerify = async () => {
    if (!canRun) return;
    await runVerify.mutateAsync({ flowId: flow.id, all: mode === "all" });
  };

  const stopVerify = () => {
    const operationId = activeOperation?.operation_id ?? `verify-flow-${flow.id}`;
    void requestStop.mutateAsync(operationId);
  };

  return (
    <>
      <Dialog open={dialogOpen} onOpenChange={setDialogOpen}>
        <DialogContent className="verify-dialog" aria-describedby="verify-dialog-description">
          <DialogHeader>
            <DialogTitle>Verify Backup</DialogTitle>
            <DialogDescription id="verify-dialog-description">
              Re-read destination files for {flow.name} and compare them with the recorded hashes.
              Nothing is written to the destination.
            </DialogDescription>
          </DialogHeader>

          <div className="verify-dialog__body">
            <section className="verify-dialog__mode" aria-labelledby="verify-mode-heading">
              <div>
                <h3 id="verify-mode-heading">Verification scope</h3>
                <p>{modeCopy(mode)}</p>
              </div>
              <div className="verify-mode-toggle" role="group" aria-label="Verification scope">
                <button
                  type="button"
                  aria-pressed={mode === "unchecked"}
                  onClick={() => setMode("unchecked")}
                >
                  Unchecked files
                </button>
                <button type="button" aria-pressed={mode === "all"} onClick={() => setMode("all")}>
                  All files
                </button>
              </div>
            </section>

            <section className="verify-dialog__read-only">
              <ShieldCheck size={17} aria-hidden="true" />
              <div>
                <h3>Read-only integrity check</h3>
                <p>
                  Verify updates the catalog state for checked rows. It does not run a backup and
                  does not expose the unsupported backup-with-verify option.
                </p>
              </div>
            </section>

            {isAnotherOperationRunning ? (
              <section className="verify-dialog__notice" role="status">
                <TriangleAlert size={17} aria-hidden="true" />
                <p>Another operation is running for this Flow. Finish it before verifying.</p>
              </section>
            ) : null}

            {activeOperation ? (
              <section className="verify-progress" aria-live="polite">
                <div className="verify-progress__header">
                  <span>
                    <strong>{activeOperation.phase}</strong>
                    <small>
                      {activeOperation.current_path
                        ? activeOperation.current_path
                        : "Checking destination files"}
                    </small>
                  </span>
                  <StatusBadge tone="running">Running</StatusBadge>
                </div>
                <ProgressRow
                  label="Verify progress"
                  detail={`${activeOperation.files_done} of ${activeOperation.files_known} files · ${formatBackupBytes(
                    activeOperation.bytes_done,
                  )} of ${formatBackupBytes(activeOperation.bytes_known)}`}
                  value={activeOperation.percent ?? undefined}
                />
              </section>
            ) : null}

            {verifyOperation.error ? (
              <p className="verify-dialog__error" role="alert">
                <TriangleAlert size={15} aria-hidden="true" /> {verifyOperation.error}
              </p>
            ) : null}

            {verifyOperation.result ? (
              <VerifyResultPanel
                result={verifyOperation.result}
                onDismiss={verifyOperation.clearResult}
              />
            ) : null}
          </div>

          <div className="dialog__actions">
            <DialogClose asChild>
              <Button type="button" variant="secondary">
                Close
              </Button>
            </DialogClose>
            {isVerifyRunning ? (
              <Button
                type="button"
                variant="secondary"
                onClick={stopVerify}
                disabled={requestStop.isPending}
              >
                <Square size={15} aria-hidden="true" /> Stop after current file
              </Button>
            ) : (
              <DisabledHint id={runDisabledHintId} reason={runDisabledReason}>
                <Button
                  type="button"
                  onClick={() => void startVerify()}
                  disabled={!canRun}
                  aria-describedby={runDisabledReason ? runDisabledHintId : undefined}
                >
                  <RefreshCw size={15} aria-hidden="true" /> Verify Backup
                </Button>
              </DisabledHint>
            )}
          </div>
        </DialogContent>
      </Dialog>
    </>
  );
}
