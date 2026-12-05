import { act, render, renderHook, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import {
  useBackupOperation,
  useBackupOperationStore,
  useFlowsWithLiveRuns,
} from "@/app/backup-operations";

function OperationProbe({ flowId }: { flowId: number }) {
  const operation = useBackupOperation(flowId);

  return (
    <button type="button" onClick={operation.clearResult}>
      {operation.active?.phase ?? operation.result?.message ?? operation.error ?? "Idle"}
    </button>
  );
}

describe("backup operation store hooks", () => {
  afterEach(() => {
    useBackupOperationStore.setState({
      activeByFlow: {},
      resultByFlow: {},
      errorByFlow: {},
    });
  });

  it("returns a stable hook result without triggering nested render updates", () => {
    render(<OperationProbe flowId={7} />);

    expect(screen.getByRole("button", { name: "Idle" })).toBeTruthy();
  });

  it("shows a Flow with live progress as running, over its last saved status", () => {
    const flows = [
      { id: 7, last_run_status: "interrupted" },
      { id: 8, last_run_status: "failed" },
    ];
    const { result } = renderHook(() => useFlowsWithLiveRuns(flows));
    expect(result.current.map((flow) => flow.last_run_status)).toEqual(["interrupted", "failed"]);

    act(() => {
      useBackupOperationStore.getState().setProgress({
        operation_id: "backup-7",
        flow_id: 7,
        phase: "Verifying",
        files_done: 1,
        files_known: 10,
        bytes_done: 1,
        bytes_known: 10,
        total_known: true,
        percent: 10,
        current_path: null,
      });
    });
    expect(result.current.map((flow) => flow.last_run_status)).toEqual(["running", "failed"]);
  });

  it("ends the live state when the last progress event arrives after the result", () => {
    const store = useBackupOperationStore.getState();
    const progress = {
      operation_id: "backup-7",
      flow_id: 7,
      files_done: 10,
      files_known: 10,
      bytes_done: 10,
      bytes_known: 10,
      total_known: true,
      percent: 100,
      current_path: null,
    };

    act(() => {
      store.setProgress({ ...progress, phase: "Copying" });
      store.setResult({
        operation_id: "backup-7",
        flow_id: 7,
        flow_name: "Documents",
        status: "complete",
        message: "Backup complete.",
        files_copied: 10,
        bytes_copied: 10,
        files_seen: 10,
        files_failed: 0,
        failed_paths: [],
        warnings: [],
      });
      store.setProgress({ ...progress, phase: "Complete" });
    });

    expect(useBackupOperationStore.getState().activeByFlow[7]).toBeUndefined();
    expect(useBackupOperationStore.getState().resultByFlow[7]?.status).toBe("complete");
  });
});
