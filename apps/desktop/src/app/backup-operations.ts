import { useEffect, useMemo } from "react";
import { create } from "zustand";

import { runBackup, requestStopOperation } from "@/app/api";
import { listenToEvent } from "@/lib/tauri/events";
import {
  backupProgressSchema,
  type BackupProgress,
  type BackupRunResult,
  type RestoreRunResult,
  type VerifyRunResult,
} from "@/schemas/backup-operation";

type BackupOperationState = {
  activeByFlow: Record<number, BackupProgress | undefined>;
  resultByFlow: Record<number, BackupRunResult | undefined>;
  errorByFlow: Record<number, string | undefined>;
  setProgress: (progress: BackupProgress) => void;
  setResult: (result: BackupRunResult) => void;
  setError: (flowId: number, message: string) => void;
  clearActive: (flowId: number) => void;
  clearResult: (flowId: number) => void;
};

/**
 * The phase of the last progress event of every operation. Tauri delivers events apart
 * from command results, so this event can arrive after the result. It must end the live
 * state, not start it again.
 */
const FINISHED_PHASE = "Complete";

export const useBackupOperationStore = create<BackupOperationState>((set) => ({
  activeByFlow: {},
  resultByFlow: {},
  errorByFlow: {},
  setProgress: (progress) =>
    set((state) => ({
      activeByFlow: {
        ...state.activeByFlow,
        [progress.flow_id]: progress.phase === FINISHED_PHASE ? undefined : progress,
      },
      errorByFlow: { ...state.errorByFlow, [progress.flow_id]: undefined },
    })),
  setResult: (result) =>
    set((state) => ({
      activeByFlow: { ...state.activeByFlow, [result.flow_id]: undefined },
      resultByFlow: { ...state.resultByFlow, [result.flow_id]: result },
      errorByFlow: { ...state.errorByFlow, [result.flow_id]: undefined },
    })),
  setError: (flowId, message) =>
    set((state) => ({
      activeByFlow: { ...state.activeByFlow, [flowId]: undefined },
      errorByFlow: { ...state.errorByFlow, [flowId]: message },
    })),
  clearActive: (flowId) =>
    set((state) => ({
      activeByFlow: { ...state.activeByFlow, [flowId]: undefined },
    })),
  clearResult: (flowId) =>
    set((state) => ({
      resultByFlow: { ...state.resultByFlow, [flowId]: undefined },
      errorByFlow: { ...state.errorByFlow, [flowId]: undefined },
    })),
}));

export function useBackupOperationEvents() {
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;

    void listenToEvent("operation-progress", backupProgressSchema, (progress) => {
      useBackupOperationStore.getState().setProgress(progress);
    }).then((cleanup) => {
      if (cancelled) cleanup();
      else unlisten = cleanup;
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
}

export function useBackupOperation(flowId: number) {
  const active = useBackupOperationStore((state) => state.activeByFlow[flowId]);
  const result = useBackupOperationStore((state) => state.resultByFlow[flowId]);
  const error = useBackupOperationStore((state) => state.errorByFlow[flowId]);
  const clearResult = useBackupOperationStore((state) => state.clearResult);

  return useMemo(
    () => ({
      active,
      result,
      error,
      clearResult: () => clearResult(flowId),
    }),
    [active, clearResult, error, flowId, result],
  );
}

/**
 * The Flows with a backup in progress shown as running. The catalog keeps the last
 * finished run's status until the new run ends, so without this a running Flow would
 * still read "Interrupted" or "Failed" on the Dashboard.
 */
export function useFlowsWithLiveRuns<T extends { id: number; last_run_status: string | null }>(
  flows: T[],
): T[] {
  const activeByFlow = useBackupOperationStore((state) => state.activeByFlow);
  return useMemo(
    () =>
      flows.map((flow) =>
        activeByFlow[flow.id] && flow.last_run_status !== "running"
          ? { ...flow, last_run_status: "running" }
          : flow,
      ),
    [activeByFlow, flows],
  );
}

export { requestStopOperation, runBackup };

type VerifyOperationState = {
  resultByFlow: Record<number, VerifyRunResult | undefined>;
  errorByFlow: Record<number, string | undefined>;
  setResult: (result: VerifyRunResult) => void;
  setError: (flowId: number, message: string) => void;
  clearResult: (flowId: number) => void;
};

export const useVerifyOperationStore = create<VerifyOperationState>((set) => ({
  resultByFlow: {},
  errorByFlow: {},
  setResult: (result) =>
    set((state) => ({
      resultByFlow: { ...state.resultByFlow, [result.flow_id]: result },
      errorByFlow: { ...state.errorByFlow, [result.flow_id]: undefined },
    })),
  setError: (flowId, message) =>
    set((state) => ({
      errorByFlow: { ...state.errorByFlow, [flowId]: message },
    })),
  clearResult: (flowId) =>
    set((state) => ({
      resultByFlow: { ...state.resultByFlow, [flowId]: undefined },
      errorByFlow: { ...state.errorByFlow, [flowId]: undefined },
    })),
}));

export function useVerifyOperation(flowId: number) {
  const result = useVerifyOperationStore((state) => state.resultByFlow[flowId]);
  const error = useVerifyOperationStore((state) => state.errorByFlow[flowId]);
  const clearResult = useVerifyOperationStore((state) => state.clearResult);

  return useMemo(
    () => ({
      result,
      error,
      clearResult: () => clearResult(flowId),
    }),
    [clearResult, error, flowId, result],
  );
}

type RestoreOperationState = {
  resultByFlow: Record<number, RestoreRunResult | undefined>;
  errorByFlow: Record<number, string | undefined>;
  setResult: (result: RestoreRunResult) => void;
  setError: (flowId: number, message: string) => void;
  clearResult: (flowId: number) => void;
};

export const useRestoreOperationStore = create<RestoreOperationState>((set) => ({
  resultByFlow: {},
  errorByFlow: {},
  setResult: (result) =>
    set((state) => ({
      resultByFlow: { ...state.resultByFlow, [result.flow_id]: result },
      errorByFlow: { ...state.errorByFlow, [result.flow_id]: undefined },
    })),
  setError: (flowId, message) =>
    set((state) => ({
      errorByFlow: { ...state.errorByFlow, [flowId]: message },
    })),
  clearResult: (flowId) =>
    set((state) => ({
      resultByFlow: { ...state.resultByFlow, [flowId]: undefined },
      errorByFlow: { ...state.errorByFlow, [flowId]: undefined },
    })),
}));

export function useRestoreOperation(flowId: number) {
  const result = useRestoreOperationStore((state) => state.resultByFlow[flowId]);
  const error = useRestoreOperationStore((state) => state.errorByFlow[flowId]);
  const clearResult = useRestoreOperationStore((state) => state.clearResult);

  return useMemo(
    () => ({
      result,
      error,
      clearResult: () => clearResult(flowId),
    }),
    [clearResult, error, flowId, result],
  );
}
