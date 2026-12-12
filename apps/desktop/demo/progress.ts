import { emit } from "@tauri-apps/api/event";

import type { FlowSummary } from "@/schemas/app-bootstrap";
import type {
  AutoBackupFlowResult,
  AutoBackupPreview,
  AutoBackupResult,
  BackupProgress,
  BackupRunResult,
} from "@/schemas/backup-operation";

import type { DemoState } from "./data";

/** How long a demo backup takes, from `?run-ms=` in the URL. Long enough to film. */
function runMs(): number {
  const value = Number(new URLSearchParams(window.location.search).get("run-ms"));
  return Number.isFinite(value) && value > 0 ? value : 8_000;
}

const TICK_MS = 100;
const FILES = 46;
const BYTES = 412_000_000;

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * Plays one backup the way the native side reports it: a scan phase, then copy progress
 * with a moving file name, then the finished phase. Returns the run result.
 */
export async function simulateBackup(
  state: DemoState,
  flow: FlowSummary,
): Promise<BackupRunResult> {
  const operationId = `demo-${flow.id}-${Date.now()}`;
  const names = state.files.filter((file) => file.flow_id === flow.id).map((file) => file.path);
  const send = (progress: Omit<BackupProgress, "operation_id" | "flow_id">) =>
    emit("operation-progress", { operation_id: operationId, flow_id: flow.id, ...progress });

  flow.last_run_status = "running";
  await send({
    phase: "Scanning",
    files_done: 0,
    files_known: 0,
    bytes_done: 0,
    bytes_known: 0,
    total_known: false,
    percent: null,
    current_path: null,
  });
  await sleep(600);

  const ticks = Math.max(1, Math.round(runMs() / TICK_MS));
  for (let tick = 1; tick <= ticks; tick++) {
    const share = tick / ticks;
    await send({
      phase: "Copying",
      files_done: Math.floor(FILES * share),
      files_known: FILES,
      bytes_done: Math.floor(BYTES * share),
      bytes_known: BYTES,
      total_known: true,
      percent: Math.floor(share * 100),
      current_path: names[Math.floor(share * (names.length - 1))] ?? null,
    });
    await sleep(TICK_MS);
  }

  flow.last_run_status = "complete";
  flow.last_run_at = new Date().toISOString();
  await send({
    phase: "Complete",
    files_done: FILES,
    files_known: FILES,
    bytes_done: BYTES,
    bytes_known: BYTES,
    total_known: true,
    percent: 100,
    current_path: null,
  });
  return {
    operation_id: operationId,
    flow_id: flow.id,
    flow_name: flow.name,
    status: "complete",
    message: `Copied and verified ${FILES} files`,
    files_copied: FILES,
    bytes_copied: BYTES,
    files_seen: 12_526,
    files_failed: 0,
    failed_paths: [],
    warnings: [],
  };
}

/** The Flows that back up to a drive that is plugged in: what "Back up everything" runs. */
export function pluggedInFlows(state: DemoState): FlowSummary[] {
  return state.flows.filter(
    (flow) =>
      flow.destination.location_type === "external_drive" &&
      flow.destination.reachability === "reachable",
  );
}

/** What the native side answers before "Back up everything plugged in" runs. */
export function previewAutoBackup(state: DemoState): AutoBackupPreview {
  const flows = pluggedInFlows(state);
  return {
    targets: flows.map((flow) => ({
      flow_id: flow.id,
      flow_name: flow.name,
      source_name: flow.source.name,
      destination_name: flow.destination.name,
      destination_type: "external_drive",
      destination_target: flow.destination.target,
      mount_path: flow.destination.target,
      volume_id_mismatch: false,
      warnings: [],
    })),
    skipped: [],
    mounted_devices: flows.length > 0 ? 1 : 0,
    runnable_flows: flows.length,
  };
}

/** Backs up every plugged-in Flow in turn, each with the progress of `simulateBackup`. */
export async function simulateAutoBackup(state: DemoState): Promise<AutoBackupResult> {
  const flows = pluggedInFlows(state);
  const results: AutoBackupFlowResult[] = [];
  for (const flow of flows) {
    const run = await simulateBackup(state, flow);
    results.push({
      flow_id: run.flow_id,
      flow_name: run.flow_name,
      status: "complete",
      message: run.message,
      files_copied: run.files_copied,
      bytes_copied: run.bytes_copied,
      files_seen: run.files_seen,
      files_failed: 0,
      warnings: [],
    });
  }
  return {
    operation_id: `demo-auto-${Date.now()}`,
    status: "success",
    message: `Backed up ${results.length} Flows`,
    attempted: results.length,
    succeeded: results.length,
    skipped: 0,
    failed: 0,
    flows: results,
  };
}
