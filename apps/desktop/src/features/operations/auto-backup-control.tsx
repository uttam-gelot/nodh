import { PathText } from "@/components/ui/path-text";
import { useId, useMemo, useState } from "react";
import {
  ArrowRight,
  CheckCircle2,
  HardDriveDownload,
  Play,
  RefreshCw,
  TriangleAlert,
  X,
} from "lucide-react";

import { useBackupOperation } from "@/app/backup-operations";
import { useAutoBackupPreview, useRequestStopOperation, useRunAutoBackup } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { DisabledHint } from "@/components/ui/disabled-hint";
import { ProgressRow } from "@/components/ui/progress-row";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { IconButton } from "@/components/ui/icon-button";
import { StatusBadge, type StatusTone } from "@/components/ui/status-badge";
import { getUserFacingMessage } from "@/lib/errors";
import type {
  AutoBackupFlowResult,
  AutoBackupPreview,
  AutoBackupTarget,
} from "@/schemas/backup-operation";

import { formatBackupBytes } from "./backup-run-control";

type AutoBackupControlProps = {
  /** `primary` is Home's main action; `button` sits quietly beside other actions. */
  variant: "banner" | "button" | "primary";
};

const AUTO_BACKUP_OPERATION_ID = "auto-backup";

function pluralize(count: number, singular: string, plural = `${singular}s`) {
  return `${count} ${count === 1 ? singular : plural}`;
}

function destinationTypeLabel(type: AutoBackupTarget["destination_type"]) {
  return type === "external_drive" ? "External drive" : type === "s3" ? "S3" : "Folder";
}

function resultTone(status: AutoBackupFlowResult["status"]): StatusTone {
  if (status === "complete" || status === "no_changes") return "safe";
  if (status === "skipped") return "neutral";
  if (status === "partial_failure" || status === "stopped") return "needs-backup";
  return "failed";
}

function targetByFlow(preview?: AutoBackupPreview) {
  return new Map((preview?.targets ?? []).map((target) => [target.flow_id, target]));
}

function AutoTargetRow({ target }: { target: AutoBackupTarget }) {
  const operation = useBackupOperation(target.flow_id);

  return (
    <article className="auto-backup-row">
      <div className="auto-backup-row__main">
        <span className="auto-backup-row__title">
          <HardDriveDownload size={17} aria-hidden="true" />
          <strong>{target.flow_name}</strong>
          <em>{destinationTypeLabel(target.destination_type)}</em>
        </span>
        <span className="auto-backup-row__route">
          {target.source_name}
          <ArrowRight size={15} aria-hidden="true" />
          {target.destination_name}
        </span>
        <small>
          <PathText path={target.destination_target} />
        </small>
      </div>
      {operation.active ? (
        <ProgressRow
          label={operation.active.phase}
          detail={
            operation.active.total_known
              ? `${operation.active.files_done} of ${operation.active.files_known} entries`
              : "Scanning"
          }
          value={operation.active.percent ?? undefined}
        />
      ) : target.warnings.length > 0 ? (
        <StatusBadge tone="needs-backup">Warning</StatusBadge>
      ) : (
        <StatusBadge tone="safe">Ready</StatusBadge>
      )}
    </article>
  );
}

function AutoResultRow({
  result,
  target,
}: {
  result: AutoBackupFlowResult;
  target?: AutoBackupTarget;
}) {
  return (
    <article className="auto-backup-result-row">
      <div>
        <span className="auto-backup-row__title">
          {resultTone(result.status) === "safe" ? (
            <CheckCircle2 size={16} aria-hidden="true" />
          ) : (
            <TriangleAlert size={16} aria-hidden="true" />
          )}
          <strong>{result.flow_name}</strong>
          {target ? <em>{destinationTypeLabel(target.destination_type)}</em> : null}
        </span>
        <p>{result.message}</p>
      </div>
      <dl>
        <div>
          <dt>Copied</dt>
          <dd>{result.files_copied}</dd>
        </div>
        <div>
          <dt>Data</dt>
          <dd>{formatBackupBytes(result.bytes_copied)}</dd>
        </div>
        <div>
          <dt>Checked</dt>
          <dd>{result.files_seen}</dd>
        </div>
      </dl>
    </article>
  );
}

export function AutoBackupControl({ variant }: AutoBackupControlProps) {
  const [open, setOpen] = useState(false);
  const preview = useAutoBackupPreview(open || variant === "banner");
  const runAutoBackup = useRunAutoBackup();
  const requestStop = useRequestStopOperation();
  const result = runAutoBackup.data;
  const targetsByFlow = useMemo(() => targetByFlow(preview.data), [preview.data]);
  const targetCount = preview.data?.targets.length ?? 0;
  const canRun = targetCount > 0 && !runAutoBackup.isPending;
  const runDisabledReason = canRun
    ? undefined
    : targetCount === 0
      ? "No plugged-in Flow is ready."
      : "The batch is already running.";
  const runDisabledHintId = useId();

  if (variant === "banner") {
    if (preview.isPending || preview.isError || targetCount === 0) return null;
  }

  const startBatch = async () => {
    if (!canRun) return;
    await runAutoBackup.mutateAsync();
  };

  const stopBatch = () => {
    void requestStop.mutateAsync(AUTO_BACKUP_OPERATION_ID);
  };

  return (
    <>
      {variant === "banner" ? (
        <section className="auto-backup-banner" aria-label="Plugged-in drive backup">
          <div>
            <span className="auto-backup-banner__icon" aria-hidden="true">
              <HardDriveDownload size={18} />
            </span>
            <span>
              <strong>{pluralize(targetCount, "plugged-in Flow")} ready</strong>
              <small>Review the batch before writing to connected destinations.</small>
            </span>
          </div>
          <Button type="button" onClick={() => setOpen(true)}>
            <Play size={15} aria-hidden="true" /> Back Up Drives
          </Button>
        </section>
      ) : (
        <Button
          type="button"
          variant={variant === "primary" ? "primary" : "secondary"}
          onClick={() => setOpen(true)}
        >
          <HardDriveDownload size={15} aria-hidden="true" />{" "}
          {variant === "primary" ? "Back up everything plugged in" : "Back Up Plugged-In Drives"}
        </Button>
      )}

      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent
          className="auto-backup-dialog"
          aria-describedby="auto-backup-description"
          // Focus the window, not Close. The list is what to read first.
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            (event.currentTarget as HTMLElement).focus();
          }}
        >
          <header className="auto-backup-dialog__header">
            <span className="auto-backup-dialog__icon" aria-hidden="true">
              <HardDriveDownload size={20} />
            </span>
            <div className="auto-backup-dialog__title">
              <DialogTitle>Back Up Plugged-In Drives</DialogTitle>
              <DialogDescription id="auto-backup-description">
                nodh runs each ready Flow once. This batch does not delete source files.
              </DialogDescription>
            </div>
            <DialogClose asChild>
              <IconButton label="Close" type="button">
                <X size={16} aria-hidden="true" />
              </IconButton>
            </DialogClose>
          </header>

          <div className="auto-backup-dialog__body">
            {preview.isPending ? (
              <section className="auto-backup-state" aria-live="polite">
                <RefreshCw size={17} aria-hidden="true" />
                <p>Checking mounted destination drives…</p>
              </section>
            ) : preview.isError ? (
              <section className="auto-backup-state auto-backup-state--error" role="alert">
                <TriangleAlert size={17} aria-hidden="true" />
                <div>
                  <h3>Plugged-in drives cannot be checked</h3>
                  <p>{getUserFacingMessage(preview.error)}</p>
                </div>
              </section>
            ) : (
              <div className="auto-backup-dialog__stack">
                <dl className="auto-backup-summary" aria-label="Batch summary">
                  <div>
                    <dt>Runnable</dt>
                    <dd>{preview.data.runnable_flows}</dd>
                  </div>
                  <div>
                    <dt>Mounted</dt>
                    <dd>{preview.data.mounted_devices}</dd>
                  </div>
                  <div>
                    <dt>Skipped</dt>
                    <dd>{preview.data.skipped.length}</dd>
                  </div>
                </dl>

                {preview.data.targets.length > 0 ? (
                  <section className="auto-backup-section" aria-labelledby="auto-targets-heading">
                    <div className="auto-backup-section__header">
                      <h3 id="auto-targets-heading">Ready to back up</h3>
                      <Button
                        type="button"
                        variant="secondary"
                        onClick={() => void preview.refetch()}
                        disabled={preview.isFetching || runAutoBackup.isPending}
                      >
                        <RefreshCw size={15} aria-hidden="true" /> Refresh
                      </Button>
                    </div>
                    <div className="auto-backup-list">
                      {preview.data.targets.map((target) => (
                        <AutoTargetRow key={target.flow_id} target={target} />
                      ))}
                    </div>
                  </section>
                ) : (
                  <section className="auto-backup-state">
                    <HardDriveDownload size={17} aria-hidden="true" />
                    <div>
                      <h3>No plugged-in Flow is ready</h3>
                      <p>Connect a registered destination drive, then refresh this check.</p>
                    </div>
                  </section>
                )}

                {preview.data.targets.some((target) => target.warnings.length > 0) ? (
                  <section className="auto-backup-warnings" role="alert">
                    <h3>Warnings</h3>
                    <ul>
                      {preview.data.targets.flatMap((target) =>
                        target.warnings.map((warning) => (
                          <li key={`${target.flow_id}-${warning}`}>
                            <TriangleAlert size={15} aria-hidden="true" />
                            <span>
                              <strong>{target.flow_name}</strong>
                              {warning}
                            </span>
                          </li>
                        )),
                      )}
                    </ul>
                  </section>
                ) : null}

                {preview.data.skipped.length > 0 ? (
                  <section className="auto-backup-section" aria-labelledby="auto-skipped-heading">
                    <h3 id="auto-skipped-heading">Skipped</h3>
                    <div className="auto-backup-skips">
                      {preview.data.skipped.map((item) => (
                        <article key={`${item.label}-${item.reason}`}>
                          <strong>{item.label}</strong>
                          <p>{item.reason}</p>
                          {item.target ? (
                            <small>
                              <PathText path={item.target} />
                            </small>
                          ) : null}
                        </article>
                      ))}
                    </div>
                  </section>
                ) : null}

                {result ? (
                  <section className={`auto-backup-result auto-backup-result--${result.status}`}>
                    <div className="auto-backup-result__header">
                      <div>
                        <h3>Batch result</h3>
                        <p>{result.message}</p>
                      </div>
                      <StatusBadge tone={result.status === "success" ? "safe" : "needs-backup"}>
                        {result.status === "success" ? "Complete" : "Review"}
                      </StatusBadge>
                    </div>
                    <div className="auto-backup-list">
                      {result.flows.map((flow) => (
                        <AutoResultRow
                          key={`${flow.flow_id}-${flow.flow_name}`}
                          result={flow}
                          target={targetsByFlow.get(flow.flow_id)}
                        />
                      ))}
                    </div>
                  </section>
                ) : null}
              </div>
            )}
          </div>

          <footer className="auto-backup-dialog__actions">
            {runAutoBackup.isPending ? (
              <Button
                type="button"
                variant="secondary"
                onClick={stopBatch}
                disabled={requestStop.isPending}
              >
                Stop after current file
              </Button>
            ) : null}
            <DisabledHint id={runDisabledHintId} reason={runDisabledReason}>
              <Button
                type="button"
                onClick={() => void startBatch()}
                disabled={!canRun}
                aria-describedby={runDisabledReason ? runDisabledHintId : undefined}
              >
                <Play size={15} aria-hidden="true" />
                {runAutoBackup.isPending ? "Backing Up…" : "Start Backup"}
              </Button>
            </DisabledHint>
          </footer>
        </DialogContent>
      </Dialog>
    </>
  );
}
