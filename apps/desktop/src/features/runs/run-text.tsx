import { RefreshCw, RotateCcw, ShieldCheck, Trash2, Wrench } from "lucide-react";

import type { StatusTone } from "@/components/ui/status-badge";
import { formatBytes } from "@/lib/format";
import type { FlowRunSummary } from "@/schemas/flow-runs";

/*
 * How one operation reads, everywhere it shows: the Flow's Runs tab and the Dashboard.
 * One place, so a run never reads one way on one screen and another way on the next.
 */

export function formatDuration(startedAt: string, finishedAt: string | null) {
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

/** What the operation was, as a noun: history rows name past work, not buttons. */
export function runKindLabel(kind: FlowRunSummary["kind"]) {
  switch (kind) {
    case "backup":
      return "Backup";
    case "verify":
      return "Verify";
    case "restore":
      return "Restore";
    case "prune":
      return "Cleanup";
    case "reindex":
      return "Index rebuild";
    case "delete_source":
      return "Source deletion";
  }
}

export function runStatusLabel(status: FlowRunSummary["status"]) {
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

export function runStatusTone(status: FlowRunSummary["status"]): StatusTone {
  if (status === "complete") return "safe";
  if (status === "running") return "running";
  if (status === "interrupted") return "needs-backup";
  return "failed";
}

export function runKindIcon(kind: FlowRunSummary["kind"]) {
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

export function runSummary(run: FlowRunSummary) {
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
export function runFailureReason(run: FlowRunSummary) {
  const error = textSummary(run, "error");
  if (error) return error;
  const failed = numericSummary(run, "failed");
  if (run.kind === "backup" && failed > 0) {
    const files = failed === 1 ? "1 file" : `${failed.toLocaleString()} files`;
    return `${files} could not be copied. Filter the Files tab by Failed to see why.`;
  }
  return "nodh did not record why this run failed. Run it again to see the error.";
}
