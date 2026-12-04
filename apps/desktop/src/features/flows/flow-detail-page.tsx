import { useEffect, useId, useState } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  Clock,
  Info,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Square,
  TriangleAlert,
  Trash2,
  Wrench,
} from "lucide-react";

import { PageHeader } from "@/app/page-shell";
import {
  PRUNE_DEFAULT_RETENTION_DAYS,
  useAdvancedBackupSettings,
  useCheckChanges,
  useDeleteSourceDaysSettings,
  useFlowRuns,
  useFlows,
  usePruneDaysSettings,
  useVerifyAllSettings,
  useBackupScheduleSettings,
  useScheduleJobStatus,
  useForgetFlow,
  usePrunePreview,
  useRequestStopOperation,
  useRunPrune,
  useSetAdvancedBackupSetting,
  useSetDeleteSourceDays,
  useSetPruneDays,
  useSetVerifyAllDays,
  useSetBackupEveryHours,
  useUnsetAdvancedBackupSetting,
  useUnsetDeleteSourceDays,
  useUnsetPruneDays,
  useUnsetVerifyAllDays,
  useUnsetBackupEveryHours,
} from "@/app/queries";
import type { AdvancedBackupKey } from "@/app/api";
import { useBackupOperation, useBackupOperationEvents } from "@/app/backup-operations";
import { Button } from "@/components/ui/button";
import { DisabledHint } from "@/components/ui/disabled-hint";
import { ChangesBrowser } from "@/features/flows/changes-browser";
import { DangerZone } from "@/components/ui/danger-zone";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@/components/ui/menu";
import { ProgressRow } from "@/components/ui/progress-row";
import { StatusBadge, type StatusTone } from "@/components/ui/status-badge";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { FileBrowserSurface } from "@/features/files/files-page";
import { BackupRunControl, BackupRunStatus } from "@/features/operations/backup-run-control";
import { DeleteSourceDangerZoneControl } from "@/features/operations/delete-source-control";
import { AdvancedRepairControl, ReindexDialog } from "@/features/operations/reindex-control";
import { RestoreFilesControl } from "@/features/operations/restore-files-control";
import { ForgetControl } from "@/features/operations/forget-control";
import { VerifyBackupControl } from "@/features/operations/verify-backup-control";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import { LocationIcon, locationTypeLabel, reachabilityCopy } from "@/features/flows/flow-location";
import { getFlowStatus, getLastRunStatus } from "@/features/flows/flow-status";
import { RelativeTime } from "@/features/flows/relative-time";
import {
  WRITERS_HINT,
  advancedChoices,
  WRITERS_DEFAULT_TEXT,
  WRITERS_LABEL,
  formatWriters,
} from "@/lib/advanced-backup-options";
import { GlobalExcludeSkips } from "@/features/excludes/global-exclude-skips";
import { EditFlowDialog } from "@/features/flows/edit-flow-dialog";
import {
  ChoiceSetting,
  NumberSetting,
  formatDays,
  formatHours,
} from "@/features/settings/inheritable-setting";
import { MAX_BACKUP_EVERY_HOURS } from "@/schemas/backup-schedule";
import type { PruneRunResult } from "@/schemas/backup-operation";
import type { FlowRunSummary } from "@/schemas/flow-runs";
import { formatBytes } from "@/lib/format";
import { Skeleton, SkeletonList } from "@/components/ui/skeleton";

type FlowDetailTab = "overview" | "files" | "changes" | "runs" | "settings";

/** Restore is the reason a backup exists, so it sits beside Back Up rather than in More. */
/**
 * The header badge. A live run wins over the stored status of the last run. An
 * unreachable Location reads "Cannot back up": the Location card already names the
 * drive state, and the Next action panel says how to fix it.
 */
function FlowHeaderStatus({ flow }: { flow: FlowSummary }) {
  const running = Boolean(useBackupOperation(flow.id).active);
  const status = getFlowStatus(flow);
  if (running) return <StatusBadge tone="running">Running</StatusBadge>;
  return (
    <StatusBadge tone={status.tone}>
      {status.tone === "missing" ? "Cannot back up" : status.label}
    </StatusBadge>
  );
}

function ActionMenu({
  onCheckChanges,
  onRestore,
  onVerify,
}: {
  onCheckChanges: () => void;
  onRestore: () => void;
  onVerify: () => void;
}) {
  return (
    <>
      <Button type="button" variant="secondary" onClick={onRestore}>
        Restore Files
      </Button>
      <Menu>
        <MenuTrigger asChild>
          <button type="button" className="button button--secondary button--default">
            More
          </button>
        </MenuTrigger>
        <MenuContent align="end" sideOffset={6}>
          <MenuItem onSelect={onCheckChanges}>Check Changes</MenuItem>
          <MenuItem onSelect={onVerify}>Verify Backup</MenuItem>
        </MenuContent>
      </Menu>
    </>
  );
}

function formatDuration(startedAt: string, finishedAt: string | null) {
  if (!finishedAt) return "In progress";
  const started = new Date(startedAt).getTime();
  const finished = new Date(finishedAt).getTime();
  if (Number.isNaN(started) || Number.isNaN(finished) || finished < started) return "Unknown";
  const totalSeconds = Math.max(1, Math.round((finished - started) / 1000));
  if (totalSeconds < 60) return `${totalSeconds}s`;
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  if (minutes < 60) return seconds ? `${minutes}m ${seconds}s` : `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  const remainingMinutes = minutes % 60;
  return remainingMinutes ? `${hours}h ${remainingMinutes}m` : `${hours}h`;
}

function runKindLabel(kind: FlowRunSummary["kind"]) {
  switch (kind) {
    case "backup":
      return "Run Backup";
    case "verify":
      return "Verify Backup";
    case "restore":
      return "Restore Files";
    case "prune":
      return "Clean Up";
    case "reindex":
      return "Rebuild Index";
    case "delete_source":
      return "Delete Source After Backup";
  }
}

function runStatusLabel(status: FlowRunSummary["status"]) {
  switch (status) {
    case "complete":
      return "Complete";
    case "running":
      return "Running";
    case "interrupted":
      return "Stopped";
    case "failed":
      return "Failed";
  }
}

function runStatusTone(status: FlowRunSummary["status"]): StatusTone {
  if (status === "complete") return "safe";
  if (status === "running") return "running";
  if (status === "interrupted") return "needs-backup";
  return "failed";
}

function runKindIcon(kind: FlowRunSummary["kind"]) {
  const props = { size: 17, "aria-hidden": true };
  switch (kind) {
    case "backup":
      return <RefreshCw {...props} />;
    case "verify":
      return <ShieldCheck {...props} />;
    case "restore":
      return <RotateCcw {...props} />;
    case "prune":
      return <Trash2 {...props} />;
    case "reindex":
      return <Wrench {...props} />;
    case "delete_source":
      return <Trash2 {...props} />;
  }
}

function numericSummary(run: FlowRunSummary, key: string) {
  const value = run.summary?.[key];
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

function textSummary(run: FlowRunSummary, key: string) {
  const value = run.summary?.[key];
  return typeof value === "string" ? value : null;
}

function runSummary(run: FlowRunSummary) {
  if (run.kind === "verify") {
    const mismatched = numericSummary(run, "mismatched");
    const missing = numericSummary(run, "missing");
    const issues = mismatched + missing;
    return issues
      ? `${run.files.toLocaleString()} files checked, ${issues.toLocaleString()} need attention.`
      : `${run.files.toLocaleString()} files checked, no integrity issues found.`;
  }

  if (run.kind === "restore") {
    const skipped = numericSummary(run, "skipped");
    const failed = numericSummary(run, "failed") + numericSummary(run, "mismatched");
    const target = textSummary(run, "target_path");
    const suffix = target ? ` into ${target}` : "";
    if (failed > 0) {
      return `${run.files.toLocaleString()} entries restored${suffix}; ${failed.toLocaleString()} failed.`;
    }
    if (skipped > 0) {
      return `${run.files.toLocaleString()} entries restored${suffix}; ${skipped.toLocaleString()} skipped.`;
    }
    return `${run.files.toLocaleString()} entries restored${suffix}.`;
  }

  if (run.kind === "backup") {
    return `${run.files.toLocaleString()} files copied, ${formatBytes(run.bytes)} written.`;
  }

  if (run.kind === "delete_source") {
    return `${run.files.toLocaleString()} source files deleted, ${formatBytes(run.bytes)} freed.`;
  }

  return `${run.files.toLocaleString()} entries processed, ${formatBytes(run.bytes)} touched.`;
}

/**
 * Why a failed run failed, for the run history. Backups record the error that stopped
 * them, or how many files could not be copied. Runs recorded before that have neither.
 */
function runFailureReason(run: FlowRunSummary) {
  const error = textSummary(run, "error");
  if (error) return error;
  const failed = numericSummary(run, "failed");
  if (run.kind === "backup" && failed > 0) {
    const files = failed === 1 ? "1 file" : `${failed.toLocaleString()} files`;
    return `${files} could not be copied. Filter the Files tab by Failed to see why.`;
  }
  return "nodh did not record why this run failed. Run it again to see the error.";
}

function LocationBlock({ title, location }: { title: string; location: LocationSummary }) {
  const reachable = location.reachability === "reachable";

  return (
    <section className="flow-detail-location" aria-label={`${title} Location`}>
      <div className="flow-detail-location__header">
        <span>
          <LocationIcon location={location} />
          <strong>{title}</strong>
        </span>
        <em>{locationTypeLabel(location)}</em>
      </div>
      <h3>{location.name}</h3>
      <p>{location.target}</p>
      <div className="flow-detail-location__footer">
        <StatusBadge tone={reachable ? "safe" : "missing"}>
          {reachabilityCopy(location)}
        </StatusBadge>
        <span>{location.capability_summary}</span>
      </div>
    </section>
  );
}

function OverviewTab({
  flow,
  onOpenAdvancedRepair,
}: {
  flow: FlowSummary;
  onOpenAdvancedRepair: () => void;
}) {
  const status = getFlowStatus(flow);
  const lastRunStatus = getLastRunStatus(flow);
  const running = Boolean(useBackupOperation(flow.id).active);
  const lastRun = flow.last_run_at ? (
    <RelativeTime value={flow.last_run_at} />
  ) : (
    "This Flow has not run yet."
  );

  return (
    <div className="flow-detail-overview">
      <section className="flow-route-panel" aria-label="Flow route">
        <LocationBlock title="Source" location={flow.source} />
        <ArrowRight className="flow-route-panel__arrow" size={20} aria-hidden="true" />
        <LocationBlock title="Destination" location={flow.destination} />
      </section>

      <section className="flow-detail-section" aria-labelledby="flow-status-heading">
        <div className="flow-detail-section__header">
          <div>
            <h2 id="flow-status-heading">Latest backup</h2>
            <p>Result of the most recent run.</p>
          </div>
          <StatusBadge tone={lastRunStatus.tone}>{lastRunStatus.label}</StatusBadge>
        </div>
        <dl className="flow-detail-metrics">
          <div>
            <dt>Last run</dt>
            <dd>{lastRun}</dd>
          </div>
          <div>
            <dt>Destination folder</dt>
            <dd>{flow.destination_prefix}</dd>
          </div>
          <div>
            <dt>Always exclude</dt>
            <dd>{flow.excludes.length ? `${flow.excludes.length} rules` : "No rules"}</dd>
          </div>
        </dl>
      </section>

      <section className="flow-detail-section" aria-labelledby="flow-next-heading">
        <div className="flow-detail-section__header">
          <div>
            <h2 id="flow-next-heading">{running ? "Backup in progress" : "Next action"}</h2>
            <p>
              {running
                ? "You can leave this page. The backup keeps running."
                : status.tone === "missing"
                  ? "Fix the Location above before the next backup."
                  : "Run this Flow manually after reviewing its source and destination."}
            </p>
          </div>
        </div>
        <BackupRunStatus flow={flow} onOpenAdvancedRepair={onOpenAdvancedRepair} />
      </section>
    </div>
  );
}

function ChangesTab({ flow, active }: { flow: FlowSummary; active: boolean }) {
  const preview = useCheckChanges(flow.id, active);
  const totalChangeCount = preview.data
    ? preview.data.files_to_copy + preview.data.metadata_only + preview.data.gone_from_source
    : 0;

  if (preview.isPending) {
    return (
      <section className="changes-preview changes-preview--loading" aria-busy="true">
        <div className="changes-preview__loading">
          <RefreshCw size={17} aria-hidden="true" />
          <div>
            <h2>Checking changes</h2>
            <p>
              nodh is scanning the source and comparing it with the catalog. Nothing is written.
            </p>
          </div>
        </div>
        <SkeletonList label="Loading the preview" count={6} />
      </section>
    );
  }

  if (preview.isError) {
    return (
      <section className="changes-preview changes-preview--error" role="alert">
        <div className="changes-preview__state">
          <TriangleAlert size={18} aria-hidden="true" />
          <div>
            <h2>Changes cannot be checked</h2>
            <p>{getUserFacingMessage(preview.error)}</p>
          </div>
          <Button type="button" variant="secondary" onClick={() => void preview.refetch()}>
            <RefreshCw size={15} aria-hidden="true" /> Try Again
          </Button>
        </div>
      </section>
    );
  }

  const data = preview.data;
  if (!data) return null;

  return (
    <section className="changes-preview" aria-labelledby="changes-preview-heading">
      <div className="changes-preview__header">
        <div>
          <h2 id="changes-preview-heading">Check Changes</h2>
          <p>
            Read-only preview for the next backup. nodh does not write files or create history here.
          </p>
        </div>
        <div className="changes-preview__actions">
          <Button type="button" variant="secondary" onClick={() => void preview.refetch()}>
            <RefreshCw size={15} aria-hidden="true" /> Refresh
          </Button>
        </div>
      </div>

      {data.limited_reason ? (
        <div className="changes-preview__notice" role="status">
          <Info size={16} aria-hidden="true" />
          <p>{data.limited_reason}</p>
        </div>
      ) : null}

      <dl className="changes-summary">
        <div>
          <dt>To copy</dt>
          <dd>{data.files_to_copy}</dd>
        </div>
        <div>
          <dt>Data</dt>
          <dd>{formatBytes(data.bytes_to_copy)}</dd>
        </div>
        <div>
          <dt>Metadata only</dt>
          <dd>{data.metadata_only}</dd>
        </div>
        <div>
          <dt>Gone from source</dt>
          <dd>{data.gone_from_source}</dd>
        </div>
        <div>
          <dt>Unchanged</dt>
          <dd>{data.unchanged}</dd>
        </div>
      </dl>

      {data.warnings.length > 0 ? (
        <div className="changes-preview__warnings">
          <strong>Warnings</strong>
          <ul>
            {data.warnings.slice(0, 5).map((warning) => (
              <li key={warning}>{warning}</li>
            ))}
          </ul>
        </div>
      ) : null}

      {totalChangeCount === 0 && data.failed === 0 ? (
        <div className="changes-preview__empty" role="status">
          <CheckCircle2 size={18} aria-hidden="true" />
          <div>
            <h3>No changes to back up</h3>
            <p>This Flow matches the catalog preview. Run Backup is not needed right now.</p>
          </div>
        </div>
      ) : (
        <ChangesBrowser groups={data.groups} />
      )}
    </section>
  );
}

function RunsTab({ flow, active }: { flow: FlowSummary; active: boolean }) {
  const runs = useFlowRuns(flow.id, active);

  if (runs.isPending) {
    return (
      <section className="flow-runs flow-runs--loading" aria-busy="true">
        <div className="flow-runs__state">
          <RefreshCw size={17} aria-hidden="true" />
          <div>
            <h2>Loading history</h2>
            <p>nodh is reading recent backup, verify, and restore operations for this Flow.</p>
          </div>
        </div>
        <SkeletonList label="Loading run history" count={4} />
      </section>
    );
  }

  if (runs.isError) {
    return (
      <section className="flow-runs flow-runs--error" role="alert">
        <div className="flow-runs__state">
          <TriangleAlert size={18} aria-hidden="true" />
          <div>
            <h2>History cannot be loaded</h2>
            <p>{getUserFacingMessage(runs.error)}</p>
          </div>
          <Button type="button" variant="secondary" onClick={() => void runs.refetch()}>
            <RefreshCw size={15} aria-hidden="true" /> Try Again
          </Button>
        </div>
      </section>
    );
  }

  const rows = runs.data ?? [];

  return (
    <section className="flow-runs flow-runs--ready" aria-labelledby="flow-runs-heading">
      <div className="flow-runs__header">
        <div>
          <h2 id="flow-runs-heading">Operation History</h2>
          <p>Executed work for this Flow. Check Changes previews are intentionally excluded.</p>
        </div>
        <Button type="button" variant="secondary" onClick={() => void runs.refetch()}>
          <RefreshCw size={15} aria-hidden="true" /> Refresh
        </Button>
      </div>

      {rows.length === 0 ? (
        <div className="flow-runs__empty" role="status">
          <Clock size={18} aria-hidden="true" />
          <div>
            <h3>No operation history yet</h3>
            <p>Run a backup, verify the backup, or restore files to create history here.</p>
          </div>
        </div>
      ) : (
        <ol className="flow-runs__list" aria-label="Recent Flow operations">
          {rows.map((run) => (
            <li className="flow-runs__row" key={run.id}>
              <span className={`flow-runs__icon flow-runs__icon--${run.status}`}>
                {runKindIcon(run.kind)}
              </span>
              <div className="flow-runs__body">
                <div className="flow-runs__title">
                  <div>
                    <strong>{runKindLabel(run.kind)}</strong>
                    <p>{runSummary(run)}</p>
                    {run.status === "failed" ? (
                      <p className="flow-runs__failure">{runFailureReason(run)}</p>
                    ) : null}
                  </div>
                  <StatusBadge tone={runStatusTone(run.status)}>
                    {runStatusLabel(run.status)}
                  </StatusBadge>
                </div>
                <dl className="flow-runs__meta">
                  <div>
                    <dt>Started</dt>
                    <dd>
                      <RelativeTime value={run.started_at} />
                    </dd>
                  </div>
                  <div>
                    <dt>Duration</dt>
                    <dd>{formatDuration(run.started_at, run.finished_at)}</dd>
                  </div>
                  <div>
                    <dt>Host</dt>
                    <dd>{run.host}</dd>
                  </div>
                  <div>
                    <dt>Data</dt>
                    <dd>{formatBytes(run.bytes)}</dd>
                  </div>
                </dl>
              </div>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

function pruneResultTone(result: PruneRunResult): StatusTone {
  if (result.status === "complete") return "safe";
  if (result.status === "partial_failure" || result.status === "stopped") return "needs-backup";
  return "failed";
}

function PruneResultPanel({
  result,
  onDismiss,
}: {
  result: PruneRunResult;
  onDismiss: () => void;
}) {
  const tone = pruneResultTone(result);

  return (
    <section className={`prune-result prune-result--${tone}`} role="status" aria-live="polite">
      <div className="prune-result__header">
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
      <dl className="prune-result__metrics">
        <div>
          <dt>Removed</dt>
          <dd>{result.pruned}</dd>
        </div>
        <div>
          <dt>Freed</dt>
          <dd>{formatBytes(result.bytes_freed)}</dd>
        </div>
        <div>
          <dt>Skipped</dt>
          <dd>{result.skipped_stale}</dd>
        </div>
        <div>
          <dt>Failed</dt>
          <dd>{result.failed}</dd>
        </div>
      </dl>
      {result.failed_paths.length > 0 ? (
        <div className="prune-result__issues">
          <strong>Files needing attention</strong>
          <ul>
            {result.failed_paths.slice(0, 8).map((path) => (
              <li key={path}>{path}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {result.warnings.length > 0 ? (
        <div className="prune-result__issues">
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

function CleanUpDeletedFilesControl({ flow }: { flow: FlowSummary }) {
  const [open, setOpen] = useState(false);
  const settings = usePruneDaysSettings(flow.id);
  const [olderThanDays, setOlderThanDays] = useState(PRUNE_DEFAULT_RETENTION_DAYS);
  const [daysTouched, setDaysTouched] = useState(false);
  const [confirmation, setConfirmation] = useState("");

  const effectiveDays = settings.data?.effective ?? null;
  const daysToUse = daysTouched ? olderThanDays : (effectiveDays ?? PRUNE_DEFAULT_RETENTION_DAYS);

  const preview = usePrunePreview(flow.id, daysToUse, open && daysToUse > 0);
  const runPrune = useRunPrune();
  const requestStop = useRequestStopOperation();
  const activeOperation = useBackupOperation(flow.id).active;
  const isPruneRunning = activeOperation?.operation_id.startsWith("prune-flow-") ?? false;
  const isAnotherOperationRunning = Boolean(activeOperation && !isPruneRunning);
  const canDelete =
    Boolean(preview.data?.candidate_count) &&
    confirmation === flow.name &&
    !runPrune.isPending &&
    !activeOperation;
  const deleteDisabledReason = isAnotherOperationRunning
    ? "Another operation is running for this Flow. Finish it before cleaning up."
    : !preview.data?.candidate_count
      ? "Nothing is eligible to clean up yet."
      : confirmation !== flow.name
        ? `Type "${flow.name}" to confirm.`
        : undefined;
  const deleteDisabledHintId = useId();

  const startCleanup = async () => {
    if (!canDelete) return;
    await runPrune.mutateAsync({ flowId: flow.id, olderThanDays: daysToUse });
    setConfirmation("");
  };

  const stopCleanup = () => {
    const operationId = activeOperation?.operation_id ?? `prune-flow-${flow.id}`;
    void requestStop.mutateAsync(operationId);
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) setDaysTouched(false);
        setOpen(next);
      }}
    >
      <Button type="button" variant="secondary" onClick={() => setOpen(true)}>
        <Trash2 size={15} aria-hidden="true" /> Clean Up Old Deleted Files
      </Button>
      <DialogContent className="prune-dialog" aria-describedby="prune-dialog-description">
        <DialogHeader>
          <DialogTitle>Clean Up Old Deleted Files</DialogTitle>
          <DialogDescription id="prune-dialog-description">
            Preview destination copies for {flow.name} whose source files have been gone long
            enough. Nothing is deleted until you confirm.
          </DialogDescription>
        </DialogHeader>

        <div className="prune-dialog__body">
          <section className="prune-dialog__retention" aria-labelledby="prune-retention-heading">
            <div>
              <h3 id="prune-retention-heading">Retention window</h3>
              <p>
                Only destination files marked gone from source for at least this many days appear.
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
                  setConfirmation("");
                }}
              />
            </label>
          </section>

          {preview.isPending ? (
            <section className="prune-dialog__state" aria-busy="true">
              <RefreshCw size={17} aria-hidden="true" />
              <div>
                <h3>Finding cleanup candidates</h3>
                <p>nodh is reading the catalog. No destination files are touched.</p>
              </div>
            </section>
          ) : null}

          {preview.isError ? (
            <section className="prune-dialog__state prune-dialog__state--error" role="alert">
              <TriangleAlert size={17} aria-hidden="true" />
              <div>
                <h3>Cleanup preview cannot be loaded</h3>
                <p>{getUserFacingMessage(preview.error)}</p>
              </div>
              <Button type="button" variant="secondary" onClick={() => void preview.refetch()}>
                <RefreshCw size={15} aria-hidden="true" /> Try Again
              </Button>
            </section>
          ) : null}

          {preview.data ? (
            <>
              <section className="prune-preview" aria-labelledby="prune-preview-heading">
                <div className="prune-preview__header">
                  <div>
                    <h3 id="prune-preview-heading">Preview</h3>
                    <p>These are destination copies only. Source files are not touched.</p>
                  </div>
                  <StatusBadge tone={preview.data.candidate_count > 0 ? "needs-backup" : "safe"}>
                    {preview.data.candidate_count} candidates
                  </StatusBadge>
                </div>
                <dl className="prune-preview__metrics">
                  <div>
                    <dt>Eligible files</dt>
                    <dd>{preview.data.candidate_count}</dd>
                  </div>
                  <div>
                    <dt>Recoverable</dt>
                    <dd>{formatBytes(preview.data.bytes_recoverable)}</dd>
                  </div>
                  <div>
                    <dt>Older than</dt>
                    <dd>{preview.data.older_than_days} days</dd>
                  </div>
                </dl>
                {preview.data.candidates.length > 0 ? (
                  <ul className="prune-preview__list">
                    {preview.data.candidates.map((candidate) => (
                      <li key={candidate.path}>
                        <span>{candidate.path}</span>
                        <strong>{formatBytes(candidate.bytes)}</strong>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <div className="prune-preview__empty" role="status">
                    <CheckCircle2 size={17} aria-hidden="true" />
                    <p>No deleted destination copies are old enough for cleanup.</p>
                  </div>
                )}
                {preview.data.truncated ? (
                  <p className="prune-preview__more">
                    Showing the first {preview.data.candidates.length} candidates.
                  </p>
                ) : null}
              </section>

              {preview.data.candidate_count > 0 ? (
                <section className="prune-confirm" aria-labelledby="prune-confirm-heading">
                  <div>
                    <h3 id="prune-confirm-heading">Confirm deletion</h3>
                    <p>
                      Type <strong>{flow.name}</strong> to delete these destination copies.
                    </p>
                  </div>
                  <input
                    value={confirmation}
                    onChange={(event) => setConfirmation(event.target.value)}
                    placeholder={flow.name}
                    aria-label="Type the Flow name to confirm cleanup"
                  />
                </section>
              ) : null}
            </>
          ) : null}

          {isAnotherOperationRunning ? (
            <section className="prune-dialog__state" role="status">
              <TriangleAlert size={17} aria-hidden="true" />
              <div>
                <h3>Another operation is running</h3>
                <p>Finish the current operation for this Flow before cleaning up old files.</p>
              </div>
            </section>
          ) : null}

          {activeOperation ? (
            <section className="prune-progress" aria-live="polite">
              <div className="prune-progress__header">
                <span>
                  <strong>{activeOperation.phase}</strong>
                  <small>
                    {activeOperation.current_path
                      ? activeOperation.current_path
                      : "Checking cleanup candidates"}
                  </small>
                </span>
                <StatusBadge tone="running">Running</StatusBadge>
              </div>
              <ProgressRow
                label="Cleanup progress"
                detail={`${activeOperation.files_done} of ${activeOperation.files_known} files`}
                value={activeOperation.percent ?? undefined}
              />
            </section>
          ) : null}

          {runPrune.error ? (
            <p className="prune-dialog__error" role="alert">
              <TriangleAlert size={15} aria-hidden="true" /> {getUserFacingMessage(runPrune.error)}
            </p>
          ) : null}

          {runPrune.data ? (
            <PruneResultPanel result={runPrune.data} onDismiss={() => runPrune.reset()} />
          ) : null}
        </div>

        <div className="dialog__actions">
          <DialogClose asChild>
            <Button type="button" variant="secondary">
              Close
            </Button>
          </DialogClose>
          {isPruneRunning ? (
            <Button
              type="button"
              variant="secondary"
              onClick={stopCleanup}
              disabled={requestStop.isPending}
            >
              <Square size={15} aria-hidden="true" /> Stop after current file
            </Button>
          ) : (
            <DisabledHint id={deleteDisabledHintId} reason={deleteDisabledReason}>
              <Button
                type="button"
                variant="danger"
                onClick={() => void startCleanup()}
                disabled={!canDelete}
                aria-describedby={deleteDisabledReason ? deleteDisabledHintId : undefined}
              >
                <Trash2 size={15} aria-hidden="true" /> Delete destination copies
              </Button>
            </DisabledHint>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

type SettingSource = "flow" | "location" | "global" | "default" | "none";

/**
 * Names a scope for a Flow's setting row. `side` picks which Location the
 * Location-scope value belongs to: delete-source reads the source Location, every
 * other setting reads the destination Location.
 */
function scopeLabel(source: SettingSource, side: "source" | "destination") {
  switch (source) {
    case "flow":
      return "this Flow";
    case "location":
      return side === "source" ? "the source Location" : "the destination Location";
    case "global":
      return "the global default";
    case "default":
      return "the built-in default";
    case "none":
      return undefined;
  }
}

/**
 * What a Flow-scope Reset falls back to: the nearest wider scope that has a value.
 * Each layer of the API response is checked in resolution order.
 */
function resetTarget(
  layers: { location_override: unknown; global_value: unknown },
  side: "source" | "destination",
  fallback: string,
) {
  if (layers.location_override !== null) return scopeLabel("location", side) ?? fallback;
  if (layers.global_value !== null) return "the global default";
  return fallback;
}

function asDays(value: number | null) {
  return value === null ? null : formatDays(value);
}

function DeleteSourceDaysEffectiveRow({ flow }: { flow: FlowSummary }) {
  const settings = useDeleteSourceDaysSettings(flow.id);
  const setDays = useSetDeleteSourceDays();
  const unsetDays = useUnsetDeleteSourceDays();
  const data = settings.data;
  const own = data?.flow_override ?? null;

  return (
    <NumberSetting
      label="Delete source after backup"
      value={{
        own: asDays(own),
        effective: asDays(data?.effective ?? null),
        source: data ? scopeLabel(data.effective_source, "source") : undefined,
      }}
      initial={own ?? data?.effective ?? null}
      unsetText="Off. nodh offers to delete source files only once a value is set here, on the source Location, or globally."
      min={1}
      max={3650}
      unit="days"
      resetTo={data ? resetTarget(data, "source", "no value (off)") : "no value (off)"}
      isPending={setDays.isPending || unsetDays.isPending}
      onSave={(days) => setDays.mutateAsync({ scope: "flow", id: flow.id, days })}
      onReset={() => unsetDays.mutateAsync({ scope: "flow", id: flow.id })}
      hint="How long a source file must stay verified in the backup before nodh offers to delete it."
    />
  );
}

function PruneDaysEffectiveRow({ flow }: { flow: FlowSummary }) {
  const settings = usePruneDaysSettings(flow.id);
  const setDays = useSetPruneDays();
  const unsetDays = useUnsetPruneDays();
  const data = settings.data;
  const own = data?.flow_override ?? null;
  const builtIn = `the built-in ${formatDays(PRUNE_DEFAULT_RETENTION_DAYS)}`;

  return (
    <NumberSetting
      label="Retention"
      value={{
        own: asDays(own),
        effective: asDays(data?.effective ?? null),
        source: data ? scopeLabel(data.effective_source, "destination") : undefined,
      }}
      initial={own ?? data?.effective ?? PRUNE_DEFAULT_RETENTION_DAYS}
      unsetText={`Not set. Clean Up Old Deleted Files uses ${builtIn}.`}
      min={1}
      max={3650}
      unit="days"
      resetTo={data ? resetTarget(data, "destination", builtIn) : builtIn}
      isPending={setDays.isPending || unsetDays.isPending}
      onSave={(days) => setDays.mutateAsync({ scope: "flow", id: flow.id, days })}
      onReset={() => unsetDays.mutateAsync({ scope: "flow", id: flow.id })}
      hint="How long nodh keeps the backup of a file you deleted before Clean Up Old Deleted Files can remove it. Longer gives you more time to get it back. Shorter frees space sooner."
    />
  );
}

function verifyAllText(value: string | null) {
  if (value === null) return null;
  if (value === "off") return "Off";
  return `Every ${formatDays(Number(value))}`;
}

/**
 * The scheduled full verify (`verify_all_days`). The desktop app does not run it on its
 * own yet; `nodh backup` in the CLI does, after a clean backup. The row says so, shows
 * when this Flow last passed a full verify, and flags it when one is overdue.
 */
function VerifyAllEffectiveRow({ flow }: { flow: FlowSummary }) {
  const settings = useVerifyAllSettings(flow.id);
  const setValue = useSetVerifyAllDays();
  const unsetValue = useUnsetVerifyAllDays();
  const data = settings.data;
  const own = data?.flow_override ?? null;
  const lastFull = data?.last_full_verify_at ? (
    <RelativeTime value={data.last_full_verify_at} />
  ) : (
    "never"
  );
  const isPending = setValue.isPending || unsetValue.isPending;

  return (
    <NumberSetting
      label="Full verify"
      value={{
        own: verifyAllText(own),
        effective: data ? (verifyAllText(data.effective_days?.toString() ?? null) ?? "Off") : null,
        source: data ? scopeLabel(data.effective_source, "destination") : undefined,
      }}
      initial={data?.effective_days ?? 30}
      unsetText={settings.isError ? "The full-verify schedule could not be read." : "Checking…"}
      min={1}
      max={3650}
      unit="days"
      resetTo={data ? resetTarget(data, "destination", "the built-in default") : "the default"}
      isPending={isPending}
      onSave={(days) => setValue.mutateAsync({ scope: "flow", id: flow.id, value: String(days) })}
      onReset={() => unsetValue.mutateAsync({ scope: "flow", id: flow.id })}
      offAction={{
        label: "Turn off",
        onSelect: () => setValue.mutateAsync({ scope: "flow", id: flow.id, value: "off" }),
      }}
      hint={
        data ? (
          <>
            <span>
              Last full verify: {lastFull}.
              {data.due ? (
                <strong className="flow-detail-settings__due">
                  {" "}
                  Due now. Run Verify Backup and choose to re-check every file.
                </strong>
              ) : null}
            </span>
            <span>
              The nodh CLI runs this check after a clean backup. The desktop app does not run it on
              its own yet.
            </span>
          </>
        ) : null
      }
    />
  );
}

function backupEveryText(value: string | null) {
  if (value === null) return null;
  if (value === "off") return "Off";
  return `Every ${formatHours(Number(value))}`;
}

/**
 * The scheduled backup (`backup_every_hours`). Unset everywhere means off. The hourly
 * job from Settings runs it, so the row says when that job is off, and when the next
 * backup is due or waits for a drive.
 */
function BackupScheduleRow({ flow }: { flow: FlowSummary }) {
  const settings = useBackupScheduleSettings(flow.id);
  const job = useScheduleJobStatus();
  const setValue = useSetBackupEveryHours();
  const unsetValue = useUnsetBackupEveryHours();
  const data = settings.data;
  const isPending = setValue.isPending || unsetValue.isPending;
  const nextDue = data?.next_due_at ?? null;
  const isDue = nextDue !== null && Date.parse(nextDue) <= Date.now();

  return (
    <NumberSetting
      label="Scheduled backup"
      value={{
        own: backupEveryText(data?.flow_override ?? null),
        effective: data
          ? (backupEveryText(data.effective_hours?.toString() ?? null) ?? "Off")
          : null,
        source: data ? scopeLabel(data.effective_source, "destination") : undefined,
      }}
      initial={data?.effective_hours ?? 24}
      unsetText={settings.isError ? "The backup schedule could not be read." : "Checking…"}
      min={1}
      max={MAX_BACKUP_EVERY_HOURS}
      unit="hours"
      resetTo={data ? resetTarget(data, "destination", "off") : "off"}
      isPending={isPending}
      onSave={(hours) => setValue.mutateAsync({ scope: "flow", id: flow.id, value: String(hours) })}
      onReset={() => unsetValue.mutateAsync({ scope: "flow", id: flow.id })}
      offAction={{
        label: "Turn off",
        onSelect: () => setValue.mutateAsync({ scope: "flow", id: flow.id, value: "off" }),
      }}
      hint={
        data ? (
          <>
            <span>
              Last backup:{" "}
              {data.last_attempt_at ? <RelativeTime value={data.last_attempt_at} /> : "never"}.
              {nextDue === null ? null : isDue ? (
                data.present ? (
                  " Due now."
                ) : (
                  " Due now. It runs when the source and the backup drive are both connected."
                )
              ) : (
                <>
                  {" "}
                  Next: <RelativeTime value={nextDue} />.
                </>
              )}
            </span>
            {nextDue !== null && job.data && job.data.state !== "on" ? (
              <span>Scheduled backups are off in Settings, so nothing runs this schedule.</span>
            ) : null}
          </>
        ) : null
      }
    />
  );
}

function AdvancedBackupOverridesRows({ flow }: { flow: FlowSummary }) {
  const settings = useAdvancedBackupSettings(flow.id);
  const setSetting = useSetAdvancedBackupSetting();
  const unsetSetting = useUnsetAdvancedBackupSetting();
  const isPending = setSetting.isPending || unsetSetting.isPending;
  const writers = settings.data?.writers;
  const asWriters = (value: string | null | undefined) =>
    value ? formatWriters(Number(value)) : null;

  const set = (key: AdvancedBackupKey, value: string) =>
    setSetting.mutateAsync({ scope: "flow", id: flow.id, key, value });
  const unset = (key: AdvancedBackupKey) =>
    unsetSetting.mutateAsync({ scope: "flow", id: flow.id, key });

  return (
    <>
      <NumberSetting
        label={WRITERS_LABEL}
        value={{
          own: asWriters(writers?.flow_override),
          effective: asWriters(writers?.effective),
          source: writers ? scopeLabel(writers.effective_source, "destination") : undefined,
        }}
        initial={Number(writers?.flow_override ?? writers?.effective ?? "") || null}
        unsetText={WRITERS_DEFAULT_TEXT}
        min={1}
        max={64}
        unit="at once"
        resetTo={writers ? resetTarget(writers, "destination", "the default") : "default"}
        isPending={isPending}
        onSave={(value) => set("writers", String(value))}
        onReset={() => unset("writers")}
        hint={WRITERS_HINT}
      />
      {advancedChoices().map((choice) => {
        const value = settings.data?.[choice.key];
        return (
          <ChoiceSetting
            key={choice.key}
            label={choice.label}
            value={{
              own: value?.flow_override ?? null,
              effective: value?.effective ?? null,
              source: value ? scopeLabel(value.effective_source, "destination") : undefined,
            }}
            options={choice.options}
            unsetText={choice.defaultText}
            inheritLabel="Inherit"
            isPending={isPending}
            onSelect={(next) => set(choice.key, next)}
            onReset={() => unset(choice.key)}
            hint={choice.hint}
          />
        );
      })}
    </>
  );
}

function ForgetFlowControl({ flow }: { flow: FlowSummary }) {
  const forgetFlow = useForgetFlow();
  const navigate = useNavigate();

  return (
    <ForgetControl
      label="Forget Flow"
      title={`Forget ${flow.name}?`}
      description={`nodh stops tracking this Flow and removes its run history from the catalog. The backup files at ${flow.destination.target} stay in place and stay readable without nodh.`}
      isPending={forgetFlow.isPending}
      onConfirm={() => forgetFlow.mutateAsync(flow.id)}
      onDone={() => navigate("/flows")}
    />
  );
}

function SettingsTab({
  flow,
  onOpenAdvancedRepair,
}: {
  flow: FlowSummary;
  onOpenAdvancedRepair: () => void;
}) {
  return (
    <div className="flow-detail-settings">
      <section className="flow-detail-section" aria-labelledby="flow-settings-heading">
        <div className="flow-detail-section__header">
          <div>
            <h2 id="flow-settings-heading">Flow settings</h2>
            <p>Stored with this Flow. Use Edit to change the name or the exclude list.</p>
          </div>
          <EditFlowDialog flow={flow} />
        </div>
        <dl className="flow-detail-settings__list">
          <div>
            <dt>Destination folder</dt>
            <dd>{flow.destination_prefix}</dd>
          </div>
          <div>
            <dt>Always exclude for this Flow</dt>
            <dd>
              {flow.excludes.length ? (
                <ul>
                  {flow.excludes.map((exclude) => (
                    <li key={exclude}>{exclude}</li>
                  ))}
                </ul>
              ) : (
                "No rules"
              )}
            </dd>
          </div>
        </dl>
      </section>

      <section className="flow-detail-section" aria-labelledby="flow-global-skips-heading">
        <div className="flow-detail-section__header">
          <div>
            <h2 id="flow-global-skips-heading">Global exclude rules</h2>
            <p>Rules from Settings that apply to every Flow. Skip a rule to back up those paths.</p>
          </div>
        </div>
        <GlobalExcludeSkips
          target={{ scope: "flow", id: flow.id }}
          source={{ id: flow.source.id, name: flow.source.name }}
        />
      </section>

      <section className="flow-detail-section" aria-labelledby="flow-effective-heading">
        <h2 id="flow-effective-heading">Effective values</h2>
        <dl className="flow-detail-settings__list">
          <BackupScheduleRow flow={flow} />
          <PruneDaysEffectiveRow flow={flow} />
          <VerifyAllEffectiveRow flow={flow} />
          <DeleteSourceDaysEffectiveRow flow={flow} />
          <AdvancedBackupOverridesRows flow={flow} />
        </dl>
      </section>

      <section className="flow-detail-section" aria-labelledby="flow-repair-heading">
        <div className="flow-detail-section__header">
          <div>
            <h2 id="flow-repair-heading">Advanced repair</h2>
            <p>
              Rebuild this Flow&apos;s local catalog from what is on the destination. Use this if
              the catalog is lost or corrupted, or if nodh reports the catalog and destination have
              diverged.
            </p>
          </div>
        </div>
        <AdvancedRepairControl onOpen={onOpenAdvancedRepair} />
      </section>

      <DangerZone
        description="Cleanup and removal actions are separated from normal backup work. Preview cleanup candidates before deleting destination copies, or deleting verified source files."
        action={
          <div className="flow-danger-actions">
            <CleanUpDeletedFilesControl flow={flow} />
            <DeleteSourceDangerZoneControl flow={flow} />
            <ForgetFlowControl flow={flow} />
          </div>
        }
      />
    </div>
  );
}

const FLOW_DETAIL_TABS: FlowDetailTab[] = ["overview", "files", "changes", "runs", "settings"];

function initialFlowDetailTab(tabParam: string | null): FlowDetailTab {
  return FLOW_DETAIL_TABS.includes(tabParam as FlowDetailTab)
    ? (tabParam as FlowDetailTab)
    : "overview";
}

function FlowDetailContent({ flow }: { flow: FlowSummary }) {
  const [searchParams] = useSearchParams();
  const [activeTab, setActiveTab] = useState<FlowDetailTab>(() =>
    initialFlowDetailTab(searchParams.get("tab")),
  );
  const [verifyOpen, setVerifyOpen] = useState(false);
  const [restoreOpen, setRestoreOpen] = useState(searchParams.get("restore") === "1");
  const [reindexOpen, setReindexOpen] = useState(false);
  const [reindexDiverged, setReindexDiverged] = useState(false);
  const openAdvancedRepair = () => {
    setReindexDiverged(false);
    setActiveTab("settings");
    setReindexOpen(true);
  };

  const openDivergedRepair = () => {
    setReindexDiverged(true);
    setActiveTab("settings");
    setReindexOpen(true);
  };

  useEffect(() => {
    if (searchParams.get("restore") === "1") {
      setRestoreOpen(true);
    }
  }, [searchParams]);

  // Tabs with their own scrolling list fill the window, so only the list scrolls.
  const pageClassName =
    activeTab === "runs" || activeTab === "files" || activeTab === "changes"
      ? `page flow-detail-page--fill flow-detail-page--${activeTab}`
      : "page";

  return (
    <main className={pageClassName} id="main-content">
      <Link className="flow-detail-back" to="/flows">
        <ArrowLeft size={15} aria-hidden="true" /> Flows
      </Link>
      <PageHeader
        title={flow.name}
        flowContext={locationTypeLabel(flow.destination)}
        description={`${flow.source.name} backs up to ${flow.destination.name}.`}
        action={
          <div className="flow-detail-actions">
            <FlowHeaderStatus flow={flow} />
            <EditFlowDialog flow={flow} />
            <BackupRunControl flow={flow} surface="detail" showInlineStatus={false} />
            <ActionMenu
              onCheckChanges={() => setActiveTab("changes")}
              onRestore={() => setRestoreOpen(true)}
              onVerify={() => setVerifyOpen(true)}
            />
            <VerifyBackupControl flow={flow} open={verifyOpen} onOpenChange={setVerifyOpen} />
            <RestoreFilesControl flow={flow} open={restoreOpen} onOpenChange={setRestoreOpen} />
            <ReindexDialog
              flow={flow}
              open={reindexOpen}
              onOpenChange={setReindexOpen}
              divergedRecovery={reindexDiverged}
            />
          </div>
        }
      />
      <Tabs
        value={activeTab}
        onValueChange={(value) => setActiveTab(value as FlowDetailTab)}
        className="flow-detail-tabs"
      >
        <TabsList aria-label="Flow detail sections">
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="files">Files</TabsTrigger>
          <TabsTrigger value="changes">Changes</TabsTrigger>
          <TabsTrigger value="runs">Runs</TabsTrigger>
          <TabsTrigger value="settings">Settings</TabsTrigger>
        </TabsList>
        <TabsContent value="overview">
          <OverviewTab flow={flow} onOpenAdvancedRepair={openDivergedRepair} />
        </TabsContent>
        <TabsContent value="files">
          <div className="flow-detail-files">
            <FileBrowserSurface lockedFlow={flow} />
          </div>
        </TabsContent>
        <TabsContent value="changes">
          <ChangesTab flow={flow} active={activeTab === "changes"} />
        </TabsContent>
        <TabsContent value="runs">
          <RunsTab flow={flow} active={activeTab === "runs"} />
        </TabsContent>
        <TabsContent value="settings">
          <SettingsTab flow={flow} onOpenAdvancedRepair={openAdvancedRepair} />
        </TabsContent>
      </Tabs>
    </main>
  );
}

export function FlowDetailPage() {
  useBackupOperationEvents();
  const { flowId } = useParams();
  const flows = useFlows();

  if (flows.isPending) {
    return (
      <main className="page" id="main-content">
        <div className="flow-detail-loading">
          <Skeleton className="skeleton--heading" />
          <Skeleton className="skeleton--text" style={{ width: "34%" }} />
          <Skeleton className="skeleton--tabs" />
          <SkeletonList label="Loading Flow" variant="card" count={2} />
        </div>
      </main>
    );
  }

  if (flows.isError) {
    return (
      <main className="page" id="main-content">
        <section className="inline-state inline-state--error" role="alert">
          <h1>Flow is unavailable</h1>
          <p>{getUserFacingMessage(flows.error)}</p>
        </section>
      </main>
    );
  }

  const flow = flows.data.find((item) => String(item.id) === flowId);

  if (!flow) {
    return (
      <main className="page" id="main-content">
        <EmptyState
          title="Flow not found"
          description="The selected Flow is not in this catalog."
          action={
            <Button asChild variant="secondary">
              <Link to="/flows">
                <ArrowLeft size={16} aria-hidden="true" /> Back to Flows
              </Link>
            </Button>
          }
        />
      </main>
    );
  }

  return <FlowDetailContent flow={flow} />;
}
