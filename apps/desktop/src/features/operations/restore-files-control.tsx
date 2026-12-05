import { PathText } from "@/components/ui/path-text";
import { open } from "@tauri-apps/plugin-dialog";
import { useId, useState } from "react";
import { CheckCircle2, FolderOpen, RotateCcw, Square, TriangleAlert } from "lucide-react";

import { useBackupOperation, useRestoreOperation } from "@/app/backup-operations";
import { useRequestStopOperation, useRunRestore } from "@/app/queries";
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
import type { RestoreRunResult } from "@/schemas/backup-operation";

import { formatBackupBytes } from "./backup-run-control";

type RestoreFilesControlProps = {
  flow: FlowSummary;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
};

type RestoreConflictPolicy = "skip" | "overwrite";

function resultTone(result: RestoreRunResult): StatusTone {
  if (result.status === "complete") return "safe";
  if (result.status === "partial_failure" || result.status === "stopped") return "needs-backup";
  return "failed";
}

function RestoreResultPanel({
  result,
  onDismiss,
}: {
  result: RestoreRunResult;
  onDismiss: () => void;
}) {
  const tone = resultTone(result);

  return (
    <section className={`restore-result restore-result--${tone}`} role="status" aria-live="polite">
      <div className="restore-result__header">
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

      <dl className="restore-result__metrics">
        <div>
          <dt>Restored</dt>
          <dd>{result.restored}</dd>
        </div>
        <div>
          <dt>Data</dt>
          <dd>{formatBackupBytes(result.bytes_restored)}</dd>
        </div>
        <div>
          <dt>Skipped</dt>
          <dd>{result.skipped}</dd>
        </div>
        <div>
          <dt>Issues</dt>
          <dd>{result.mismatched + result.failed}</dd>
        </div>
      </dl>

      <p className="restore-result__target">
        <PathText path={result.target_path} />
      </p>

      {result.failed_paths.length > 0 ? (
        <div className="restore-result__issues">
          <strong>Items needing attention</strong>
          <ul>
            {result.failed_paths.slice(0, 8).map((path, index) => (
              <li key={`${path}-${index}`}>
                <PathText path={path || "Restore target"} />
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      {result.warnings.length > 0 ? (
        <div className="restore-result__warnings">
          <strong>Notes</strong>
          <ul>
            {result.warnings.slice(0, 8).map((warning) => (
              <li key={warning}>{warning}</li>
            ))}
          </ul>
        </div>
      ) : null}
    </section>
  );
}

function conflictCopy(policy: RestoreConflictPolicy) {
  return policy === "overwrite"
    ? "Replace files or links that already exist in the restore folder."
    : "Keep existing files in the restore folder and skip conflicting backed-up items.";
}

export function RestoreFilesControl({
  flow,
  open: controlledOpen,
  onOpenChange,
}: RestoreFilesControlProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false);
  const [targetPath, setTargetPath] = useState("");
  const [conflictPolicy, setConflictPolicy] = useState<RestoreConflictPolicy>("skip");
  const [touched, setTouched] = useState(false);
  const dialogOpen = controlledOpen ?? uncontrolledOpen;
  const setDialogOpen = onOpenChange ?? setUncontrolledOpen;
  const activeOperation = useBackupOperation(flow.id).active;
  const restoreOperation = useRestoreOperation(flow.id);
  const runRestore = useRunRestore();
  const requestStop = useRequestStopOperation();
  const trimmedTarget = targetPath.trim();
  const isRestoreRunning = activeOperation?.operation_id.startsWith("restore-flow-") ?? false;
  const isAnotherOperationRunning = Boolean(activeOperation && !isRestoreRunning);
  const targetError = touched && !trimmedTarget ? "Choose or type a restore folder." : null;
  const canRun = !runRestore.isPending && !activeOperation && trimmedTarget.length > 0;
  const runDisabledReason = canRun
    ? undefined
    : isAnotherOperationRunning
      ? "Another operation is running for this Flow. Finish it before restoring."
      : !trimmedTarget
        ? "Choose or type a restore folder first."
        : undefined;
  const runDisabledHintId = useId();

  const chooseFolder = async () => {
    const path = await open({ directory: true, multiple: false, title: "Choose Restore Folder" });
    if (typeof path !== "string") return;
    setTargetPath(path);
    setTouched(true);
  };

  const startRestore = async () => {
    setTouched(true);
    if (!canRun) return;
    await runRestore.mutateAsync({
      flowId: flow.id,
      targetPath: trimmedTarget,
      onConflict: conflictPolicy,
    });
  };

  const stopRestore = () => {
    const operationId = activeOperation?.operation_id ?? `restore-flow-${flow.id}`;
    void requestStop.mutateAsync(operationId);
  };

  return (
    <Dialog open={dialogOpen} onOpenChange={setDialogOpen}>
      <DialogContent className="restore-dialog" aria-describedby="restore-dialog-description">
        <DialogHeader>
          <DialogTitle>Restore Files</DialogTitle>
          <DialogDescription id="restore-dialog-description">
            Restore the current backed-up tree for {flow.name} into a folder you choose.
          </DialogDescription>
        </DialogHeader>

        <div className="restore-dialog__body">
          <section className="restore-target" aria-labelledby="restore-target-heading">
            <div>
              <h3 id="restore-target-heading">Restore folder</h3>
              <p>
                nodh writes a clean copy into this folder. It never restores to the original Source
                automatically.
              </p>
            </div>
            <div className="restore-target__field">
              <label>
                <span className="sr-only">Restore folder path</span>
                <input
                  value={targetPath}
                  onBlur={() => setTouched(true)}
                  onChange={(event) => setTargetPath(event.target.value)}
                  placeholder="Choose or type a folder path"
                />
              </label>
              <Button type="button" variant="secondary" onClick={() => void chooseFolder()}>
                <FolderOpen size={15} aria-hidden="true" /> Browse
              </Button>
            </div>
            {targetError ? (
              <p className="restore-dialog__error" role="alert">
                <TriangleAlert size={15} aria-hidden="true" /> {targetError}
              </p>
            ) : null}
          </section>

          <section className="restore-dialog__mode" aria-labelledby="restore-conflict-heading">
            <div>
              <h3 id="restore-conflict-heading">If files already exist</h3>
              <p>{conflictCopy(conflictPolicy)}</p>
            </div>
            <div className="restore-mode-toggle" role="group" aria-label="Existing file handling">
              <button
                type="button"
                aria-pressed={conflictPolicy === "skip"}
                onClick={() => setConflictPolicy("skip")}
              >
                Skip existing
              </button>
              <button
                type="button"
                aria-pressed={conflictPolicy === "overwrite"}
                onClick={() => setConflictPolicy("overwrite")}
              >
                Overwrite
              </button>
            </div>
          </section>

          {conflictPolicy === "overwrite" ? (
            <section className="restore-dialog__warning" role="status">
              <TriangleAlert size={17} aria-hidden="true" />
              <p>Overwrite replaces matching files or links inside the restore folder.</p>
            </section>
          ) : null}

          {isAnotherOperationRunning ? (
            <section className="restore-dialog__warning" role="status">
              <TriangleAlert size={17} aria-hidden="true" />
              <p>Another operation is running for this Flow. Finish it before restoring.</p>
            </section>
          ) : null}

          {activeOperation ? (
            <section className="restore-progress" aria-live="polite">
              <div className="restore-progress__header">
                <span>
                  <strong>{activeOperation.phase}</strong>
                  <small>
                    {activeOperation.current_path
                      ? activeOperation.current_path
                      : "Preparing restore target"}
                  </small>
                </span>
                <StatusBadge tone="running">Running</StatusBadge>
              </div>
              <ProgressRow
                label="Restore progress"
                detail={`${activeOperation.files_done} of ${activeOperation.files_known} items · ${formatBackupBytes(
                  activeOperation.bytes_done,
                )} restored`}
                value={activeOperation.percent ?? undefined}
              />
            </section>
          ) : null}

          {restoreOperation.error ? (
            <p className="restore-dialog__error" role="alert">
              <TriangleAlert size={15} aria-hidden="true" /> {restoreOperation.error}
            </p>
          ) : null}

          {restoreOperation.result ? (
            <RestoreResultPanel
              result={restoreOperation.result}
              onDismiss={restoreOperation.clearResult}
            />
          ) : null}
        </div>

        <div className="dialog__actions">
          <DialogClose asChild>
            <Button type="button" variant="secondary">
              Close
            </Button>
          </DialogClose>
          {isRestoreRunning ? (
            <Button
              type="button"
              variant="secondary"
              onClick={stopRestore}
              disabled={requestStop.isPending}
            >
              <Square size={15} aria-hidden="true" /> Stop after current file
            </Button>
          ) : (
            <DisabledHint id={runDisabledHintId} reason={runDisabledReason}>
              <Button
                type="button"
                onClick={() => void startRestore()}
                disabled={!canRun}
                aria-describedby={runDisabledReason ? runDisabledHintId : undefined}
              >
                <RotateCcw size={15} aria-hidden="true" /> Restore Files
              </Button>
            </DisabledHint>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
