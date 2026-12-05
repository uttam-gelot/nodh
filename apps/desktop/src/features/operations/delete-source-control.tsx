import { PathText } from "@/components/ui/path-text";
import { useId, useState } from "react";
import { CheckCircle2, RefreshCw, Trash2, TriangleAlert } from "lucide-react";

import {
  useDeleteSourceDaysSettings,
  useDeleteSourcePreview,
  useRequestStopOperation,
  useRunDeleteSource,
} from "@/app/queries";
import { useBackupOperation } from "@/app/backup-operations";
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
import { ProgressRow } from "@/components/ui/progress-row";
import { StatusBadge, type StatusTone } from "@/components/ui/status-badge";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { DeleteSourceRunResult } from "@/schemas/backup-operation";
import type { DeleteSourceMode } from "@/app/api";
import { formatBytes } from "@/lib/format";
import { trashName } from "@/lib/platform";

/** Starting value for the days field when nothing has been configured anywhere yet. */
const DELETE_SOURCE_DEFAULT_DAYS = 30;

function deleteSourceResultTone(result: DeleteSourceRunResult): StatusTone {
  if (result.status === "complete") return "safe";
  if (result.status === "partial_failure" || result.status === "stopped") return "needs-backup";
  return "failed";
}

/** Long lists scroll inside the panel; this only bounds how many DOM rows we build. */
const RESULT_LIST_LIMIT = 200;

function ResultList({
  title,
  items,
}: {
  title: string;
  items: Array<{ key: string; text: string }>;
}) {
  if (items.length === 0) return null;
  const hidden = items.length - RESULT_LIST_LIMIT;
  return (
    <div className="delete-source-result__issues">
      <strong>
        {title} ({items.length})
      </strong>
      <ul>
        {items.slice(0, RESULT_LIST_LIMIT).map((item) => (
          <li key={item.key}>{item.text}</li>
        ))}
        {hidden > 0 ? <li>and {hidden} more</li> : null}
      </ul>
    </div>
  );
}

export function DeleteSourceResultPanel({
  result,
  onDismiss,
}: {
  result: DeleteSourceRunResult;
  onDismiss: () => void;
}) {
  const tone = deleteSourceResultTone(result);
  const keptCount = result.skipped_stale + result.skipped_unsafe;

  return (
    <section
      className={`delete-source-result delete-source-result--${tone}`}
      role="status"
      aria-live="polite"
    >
      <div className="delete-source-result__header">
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
      <dl className="delete-source-result__metrics">
        <div>
          <dt>Deleted</dt>
          <dd>{result.deleted}</dd>
        </div>
        <div>
          <dt>Freed</dt>
          <dd>{formatBytes(result.bytes_freed)}</dd>
        </div>
        <div>
          <dt>Kept</dt>
          <dd>{keptCount}</dd>
        </div>
        <div>
          <dt>Failed</dt>
          <dd>{result.failed}</dd>
        </div>
      </dl>
      <ResultList
        title="Files needing attention"
        items={result.failed_paths.map((path) => ({ key: path, text: path }))}
      />
      <ResultList
        title="Kept in source"
        items={result.kept.map((file) => ({
          key: file.path,
          text: `${file.path}: ${file.reason}`,
        }))}
      />
      <ResultList
        title="Notes"
        items={result.warnings.map((warning, index) => ({ key: `${index}`, text: warning }))}
      />
    </section>
  );
}

/**
 * The full delete-source flow as a controlled dialog: preview, mode choice,
 * confirmation, progress, and result. No trigger of its own: a caller decides when
 * it opens, either a Danger Zone button ({@link DeleteSourceDangerZoneControl}) or the
 * post-backup auto-popup.
 */
export function DeleteSourceDialog({
  flow,
  open,
  onOpenChange,
}: {
  flow: FlowSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const settings = useDeleteSourceDaysSettings(flow.id);
  const [olderThanDays, setOlderThanDays] = useState(DELETE_SOURCE_DEFAULT_DAYS);
  const [daysTouched, setDaysTouched] = useState(false);
  const [mode, setMode] = useState<DeleteSourceMode>("trash");
  const bin = trashName();
  const [trashAcknowledged, setTrashAcknowledged] = useState(false);
  const [confirmation, setConfirmation] = useState("");

  const effectiveDays = settings.data?.effective ?? null;
  const daysToUse = daysTouched ? olderThanDays : (effectiveDays ?? DELETE_SOURCE_DEFAULT_DAYS);

  const preview = useDeleteSourcePreview(flow.id, daysToUse, open && daysToUse > 0);
  const runDeleteSource = useRunDeleteSource();
  const requestStop = useRequestStopOperation();
  const activeOperation = useBackupOperation(flow.id).active;
  const isDeleteSourceRunning =
    activeOperation?.operation_id.startsWith("delete-source-flow-") ?? false;
  const isAnotherOperationRunning = Boolean(activeOperation && !isDeleteSourceRunning);

  const confirmed = mode === "trash" ? trashAcknowledged : confirmation === flow.name;
  const canDelete =
    Boolean(preview.data?.candidate_count) &&
    confirmed &&
    !runDeleteSource.isPending &&
    !activeOperation;
  const deleteDisabledReason = canDelete
    ? undefined
    : isAnotherOperationRunning
      ? "Another operation is running for this Flow. Finish it before deleting."
      : !preview.data?.candidate_count
        ? "Nothing is eligible to delete from the source yet."
        : !confirmed
          ? "Confirm the deletion first."
          : undefined;
  const deleteDisabledHintId = useId();

  const reset = () => {
    setDaysTouched(false);
    setTrashAcknowledged(false);
    setConfirmation("");
    runDeleteSource.reset();
  };

  const startDelete = async () => {
    if (!canDelete) return;
    await runDeleteSource.mutateAsync({ flowId: flow.id, olderThanDays: daysToUse, mode });
    setTrashAcknowledged(false);
    setConfirmation("");
  };

  const stopDelete = () => {
    const operationId = activeOperation?.operation_id ?? `delete-source-flow-${flow.id}`;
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
      <DialogContent
        className="delete-source-dialog"
        aria-describedby="delete-source-dialog-description"
      >
        <DialogHeader>
          <DialogTitle>Delete Source After Backup</DialogTitle>
          <DialogDescription id="delete-source-dialog-description">
            Remove verified source files for {flow.name} once their destination copy has held for a
            while. Nothing is deleted until you confirm.
          </DialogDescription>
        </DialogHeader>

        <div className="delete-source-dialog__body">
          <section
            className="delete-source-dialog__age"
            aria-labelledby="delete-source-age-heading"
          >
            <div>
              <h3 id="delete-source-age-heading">Verified for at least</h3>
              <p>
                Only source files verified byte-for-byte at the destination this many days ago or
                more appear.
                {effectiveDays !== null && !daysTouched ? (
                  <> Defaulted from the {settings.data?.effective_source} setting.</>
                ) : null}
              </p>
            </div>
            <label>
              <span>Days</span>
              <input
                type="number"
                min={1}
                max={3650}
                value={daysToUse}
                onChange={(event) => {
                  setDaysTouched(true);
                  setOlderThanDays(Number(event.target.value));
                  setTrashAcknowledged(false);
                  setConfirmation("");
                }}
              />
            </label>
          </section>

          <section
            className="delete-source-dialog__mode"
            aria-labelledby="delete-source-mode-heading"
          >
            <h3 id="delete-source-mode-heading">How to remove them</h3>
            <div
              className="delete-source-mode__options"
              role="radiogroup"
              aria-labelledby="delete-source-mode-heading"
            >
              <label className={mode === "trash" ? "is-selected" : undefined}>
                <input
                  type="radio"
                  name={`delete-source-mode-${flow.id}`}
                  checked={mode === "trash"}
                  onChange={() => {
                    setMode("trash");
                    setConfirmation("");
                  }}
                />
                <div>
                  <strong>Move to {bin.label}</strong>
                  <span>Files can usually be recovered from {bin.inSentence}.</span>
                </div>
              </label>
              <label className={mode === "permanent" ? "is-selected" : undefined}>
                <input
                  type="radio"
                  name={`delete-source-mode-${flow.id}`}
                  checked={mode === "permanent"}
                  onChange={() => {
                    setMode("permanent");
                    setTrashAcknowledged(false);
                  }}
                />
                <div>
                  <strong>Permanently Delete</strong>
                  <span>This cannot be undone by this app.</span>
                </div>
              </label>
            </div>
          </section>

          {preview.isPending ? (
            <section className="delete-source-dialog__state" aria-busy="true">
              <RefreshCw size={17} aria-hidden="true" />
              <div>
                <h3>Finding eligible files</h3>
                <p>nodh is reading the catalog. No source files are touched.</p>
              </div>
            </section>
          ) : null}

          {preview.isError ? (
            <section
              className="delete-source-dialog__state delete-source-dialog__state--error"
              role="alert"
            >
              <TriangleAlert size={17} aria-hidden="true" />
              <div>
                <h3>Eligible files cannot be loaded</h3>
                <p>{getUserFacingMessage(preview.error)}</p>
              </div>
              <Button type="button" variant="secondary" onClick={() => void preview.refetch()}>
                <RefreshCw size={15} aria-hidden="true" /> Try Again
              </Button>
            </section>
          ) : null}

          {preview.data ? (
            <>
              <section
                className="delete-source-preview"
                aria-labelledby="delete-source-preview-heading"
              >
                <div className="delete-source-preview__header">
                  <div>
                    <h3 id="delete-source-preview-heading">Preview</h3>
                    <p>Only verified source files. The destination copy is never touched.</p>
                  </div>
                  <StatusBadge tone={preview.data.candidate_count > 0 ? "needs-backup" : "safe"}>
                    {preview.data.candidate_count} eligible
                  </StatusBadge>
                </div>
                <dl className="delete-source-preview__metrics">
                  <div>
                    <dt>Eligible files</dt>
                    <dd>{preview.data.candidate_count}</dd>
                  </div>
                  <div>
                    <dt>Space to free</dt>
                    <dd>{formatBytes(preview.data.bytes_recoverable)}</dd>
                  </div>
                  <div>
                    <dt>Verified for</dt>
                    <dd>{preview.data.older_than_days}+ days</dd>
                  </div>
                </dl>
                {preview.data.candidates.length > 0 ? (
                  <ul className="delete-source-preview__list">
                    {preview.data.candidates.map((candidate) => (
                      <li key={candidate.path}>
                        <PathText path={candidate.path} />
                        <strong>{formatBytes(candidate.bytes)}</strong>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <div className="delete-source-preview__empty" role="status">
                    <CheckCircle2 size={17} aria-hidden="true" />
                    <p>Nothing verified is old enough to delete from the source yet.</p>
                  </div>
                )}
                {preview.data.truncated ? (
                  <p className="delete-source-preview__more">
                    Showing the first {preview.data.candidates.length} files.
                  </p>
                ) : null}
                {preview.data.skipped_changed > 0 || preview.data.skipped_gone > 0 ? (
                  <p className="delete-source-preview__skipped">
                    {preview.data.skipped_changed > 0
                      ? `${preview.data.skipped_changed} changed since verified. `
                      : null}
                    {preview.data.skipped_gone > 0
                      ? `${preview.data.skipped_gone} already gone from the source.`
                      : null}
                  </p>
                ) : null}
              </section>

              {preview.data.candidate_count > 0 ? (
                <section
                  className="delete-source-confirm"
                  aria-labelledby="delete-source-confirm-heading"
                >
                  <h3 id="delete-source-confirm-heading">Confirm deletion</h3>
                  {mode === "trash" ? (
                    <label className="delete-source-confirm__checkbox">
                      <Checkbox
                        checked={trashAcknowledged}
                        onCheckedChange={(checked) => setTrashAcknowledged(checked === true)}
                      />
                      <span>I understand these source files will move to {bin.inSentence}.</span>
                    </label>
                  ) : (
                    <div className="delete-source-confirm__typed">
                      <p>
                        Type <strong>{flow.name}</strong> to permanently delete these source files.
                        This cannot be undone by this app.
                      </p>
                      <input
                        value={confirmation}
                        onChange={(event) => setConfirmation(event.target.value)}
                        placeholder={flow.name}
                        aria-label="Type the Flow name to confirm permanent deletion"
                      />
                    </div>
                  )}
                </section>
              ) : null}
            </>
          ) : null}

          {isAnotherOperationRunning ? (
            <section className="delete-source-dialog__state" role="status">
              <TriangleAlert size={17} aria-hidden="true" />
              <div>
                <h3>Another operation is running</h3>
                <p>Finish the current operation for this Flow before deleting source files.</p>
              </div>
            </section>
          ) : null}

          {activeOperation ? (
            <section className="delete-source-progress" aria-live="polite">
              <div className="delete-source-progress__header">
                <span>
                  <strong>{activeOperation.phase}</strong>
                  <small>{activeOperation.current_path ?? "Checking eligible files"}</small>
                </span>
                <StatusBadge tone="running">Running</StatusBadge>
              </div>
              <ProgressRow
                label="Deletion progress"
                detail={`${activeOperation.files_done} of ${activeOperation.files_known} files`}
                value={activeOperation.percent ?? undefined}
              />
            </section>
          ) : null}

          {runDeleteSource.error ? (
            <p className="delete-source-dialog__error" role="alert">
              <TriangleAlert size={15} aria-hidden="true" />{" "}
              {getUserFacingMessage(runDeleteSource.error)}
            </p>
          ) : null}

          {runDeleteSource.data ? (
            <DeleteSourceResultPanel
              result={runDeleteSource.data}
              onDismiss={() => runDeleteSource.reset()}
            />
          ) : null}
        </div>

        <div className="dialog__actions">
          <DialogClose asChild>
            <Button type="button" variant="secondary">
              Close
            </Button>
          </DialogClose>
          {isDeleteSourceRunning ? (
            <Button type="button" variant="secondary" onClick={stopDelete}>
              Stop After Current File
            </Button>
          ) : (
            <DisabledHint id={deleteDisabledHintId} reason={deleteDisabledReason}>
              <Button
                type="button"
                variant="danger"
                onClick={() => void startDelete()}
                disabled={!canDelete}
                aria-describedby={deleteDisabledReason ? deleteDisabledHintId : undefined}
              >
                {mode === "trash" ? `Move to ${bin.label}` : "Permanently Delete"}
              </Button>
            </DisabledHint>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

/** Flow Detail Danger Zone entry point: owns its own open state and trigger button. */
export function DeleteSourceDangerZoneControl({ flow }: { flow: FlowSummary }) {
  const [open, setOpen] = useState(false);

  return (
    <>
      <Button type="button" variant="secondary" onClick={() => setOpen(true)}>
        <Trash2 size={15} aria-hidden="true" /> Delete Source After Backup
      </Button>
      <DeleteSourceDialog flow={flow} open={open} onOpenChange={setOpen} />
    </>
  );
}
