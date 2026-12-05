import { emit } from "@tauri-apps/api/event";

import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { BackupProgress, BackupRunResult } from "@/schemas/backup-operation";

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
