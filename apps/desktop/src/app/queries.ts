import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";

import {
  browseFiles,
  confirmClose,
  addFileTag,
  addLocalLocation,
  addS3Location,
  listS3Keys,
  replaceS3Keys,
  checkChanges,
  getAdvancedBackupSettings,
  getAppBootstrap,
  getCatalogState,
  getCliInstallStatus,
  installCli,
  uninstallCli,
  getDeleteSourceDaysSettings,
  getGlobalAdvancedBackupOverrides,
  getGlobalExcludes,
  getSkippedGlobalExcludes,
  getGlobalPruneDays,
  getGlobalStopBehavior,
  getLifecycleState,
  getLocationAdvancedBackupOverrides,
  getLocationDeleteSourceDays,
  getLocationPruneDays,
  getLocationStopBehavior,
  getPruneDaysSettings,
  getVerifyAllSettings,
  getBackupScheduleSettings,
  getScheduleJobStatus,
  installScheduleJob,
  removeScheduleJob,
  getGlobalBackupSchedule,
  saveBackupSchedule,
  unsetBackupSchedule,
  getStopBehaviorSettings,
  initializeCatalog,
  listFlowRuns,
  listRecentRuns,
  getCatalogStats,
  getDriveSpace,
  reclaimStaleRuns,
  listFlows,
  checkFlowName,
  checkLocationName,
  forgetFlow,
  forgetLocation,
  updateFlow,
  updateLocation,
  probeLocation,
  addFlow,
  listLocations,
  previewAutoBackup,
  previewDeleteSource,
  previewPrune,
  previewReindex,
  previewLocalLocation,
  previewS3Location,
  removeFileTag,
  requestStopOperation,
  runAutoBackup,
  runBackup,
  runDeleteSource,
  runPrune,
  runReindex,
  runRestore,
  runVerify,
  saveFileNote,
  openFileInDestination,
  revealFileInDestination,
  setAdvancedBackupSetting,
  setDeleteSourceDays,
  setGlobalExcludes,
  setSkippedGlobalExcludes,
  setPruneDays,
  setVerifyAllDays,
  setStopBehavior,
  unsetAdvancedBackupSetting,
  unsetDeleteSourceDays,
  unsetPruneDays,
  unsetVerifyAllDays,
  unsetStopBehavior,
  type AdvancedBackupKey,
  type AdvancedBackupScope,
  type BrowseFilesInput,
  type DeleteSourceDaysScope,
  type DeleteSourceMode,
  type PruneDaysScope,
  type RestoreConflictPolicy,
  type SkipScope,
  type StopBehaviorScope,
} from "@/app/api";
import {
  useBackupOperationStore,
  useRestoreOperationStore,
  useVerifyOperationStore,
} from "@/app/backup-operations";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { PrunePreview, VerifyAllSettings } from "@/schemas/backup-operation";
import type { BackupScheduleSettings, ScheduleConditions } from "@/schemas/backup-schedule";

export function useAppBootstrap() {
  return useQuery({
    queryKey: ["app", "bootstrap"],
    queryFn: getAppBootstrap,
    staleTime: Infinity,
    retry: false,
  });
}

export function useCatalogState() {
  return useQuery({
    queryKey: ["catalog", "state"],
    queryFn: getCatalogState,
    staleTime: 30_000,
    retry: false,
  });
}

export function useInitializeCatalog() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: initializeCatalog,
    onSuccess: (catalog) => {
      queryClient.setQueryData(["catalog", "state"], catalog);
      queryClient.setQueryData(
        ["app", "bootstrap"],
        (bootstrap: Awaited<ReturnType<typeof getAppBootstrap>> | undefined) =>
          bootstrap ? { ...bootstrap, catalog } : bootstrap,
      );
    },
  });
}

export function useLocations() {
  return useQuery({
    queryKey: ["locations"],
    queryFn: listLocations,
    staleTime: 30_000,
    retry: false,
  });
}

export function useFlows() {
  return useQuery({
    queryKey: ["flows"],
    queryFn: listFlows,
    staleTime: 30_000,
    retry: false,
  });
}

export function useProbeLocation() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: probeLocation,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
    },
  });
}

export function useForgetLocation() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: forgetLocation,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
      void queryClient.invalidateQueries({ queryKey: ["s3-keys"] });
    },
  });
}

export function useForgetFlow() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: forgetFlow,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
    },
  });
}

/**
 * Renames a Location. Flow summaries embed their Locations' names, so both lists
 * refetch, and so does the auto-backup preview, which names Flows by their Locations.
 */
export function useUpdateLocation() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: updateLocation,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["backup", "auto", "preview"] });
    },
  });
}

/** Renames a Flow or replaces its excludes. Browse rows and the auto preview show Flow names. */
export function useUpdateFlow() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: updateFlow,
    onSuccess: (flow) => {
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", flow.id, "changes"] });
      void queryClient.invalidateQueries({ queryKey: ["files", "browse"] });
      void queryClient.invalidateQueries({ queryKey: ["backup", "auto", "preview"] });
    },
  });
}

/**
 * Checks a name as the user types it. The error is the reason the name can't be used.
 *
 * Callers pass an already debounced name. An empty name is not checked, because the
 * field shows its own "enter a name" prompt and an error on first focus is noise.
 */
export function useNameCheck(kind: "location" | "flow", name: string, exceptId?: number) {
  return useQuery({
    queryKey: [kind === "location" ? "locations" : "flows", "name-check", name, exceptId ?? null],
    // A query must resolve to a value, so a passed check resolves to `true`.
    queryFn: async () => {
      await (kind === "location" ? checkLocationName : checkFlowName)({ name, exceptId });
      return true;
    },
    enabled: name.length > 0,
    retry: false,
    staleTime: 0,
  });
}

/**
 * Closes stale `running` rows once per app start. A query rather than an effect so
 * React's double mount in development still sends one request. Flow screens refetch
 * only when a row changed.
 */
export function useStaleRunSweep() {
  const queryClient = useQueryClient();

  return useQuery({
    queryKey: ["runs", "stale-sweep"],
    queryFn: async () => {
      const sweep = await reclaimStaleRuns();
      if (sweep.reclaimed > 0) {
        await queryClient.invalidateQueries({ queryKey: ["flows"] });
      }
      return sweep;
    },
    staleTime: Infinity,
    retry: false,
  });
}

/**
 * Operations of every Flow for the Dashboard. The key sits under "flows", so every
 * operation that refreshes the Flows also refreshes this.
 */
export function useRecentRuns(days: number, minCount: number) {
  return useQuery({
    queryKey: ["flows", "recent-runs", days, minCount],
    queryFn: () => listRecentRuns(days, minCount),
    staleTime: 10_000,
    retry: false,
  });
}

/**
 * File totals for the Dashboard. Under "flows", so a finished operation refreshes them.
 * The native side caches the totals until a run or a Flow changes, so a refetch is cheap.
 */
export function useCatalogStats() {
  return useQuery({
    queryKey: ["flows", "catalog-stats"],
    queryFn: getCatalogStats,
    staleTime: 10_000,
    retry: false,
  });
}

/** Keyed under "flows", so every run or Flow change measures the drives again. */
export function useDriveSpace() {
  return useQuery({
    queryKey: ["flows", "drive-space"],
    queryFn: getDriveSpace,
    staleTime: 30_000,
    retry: false,
  });
}

export function useFlowRuns(flowId: number, enabled = true) {
  return useQuery({
    queryKey: ["flows", flowId, "runs"],
    queryFn: () => listFlowRuns(flowId),
    enabled,
    staleTime: 10_000,
    retry: false,
  });
}

export function useBrowseFiles(input: BrowseFilesInput, enabled = true) {
  return useQuery({
    queryKey: ["files", "browse", input],
    queryFn: () => browseFiles(input),
    enabled,
    staleTime: 10_000,
    retry: false,
  });
}

function invalidateFileBrowse(queryClient: ReturnType<typeof useQueryClient>) {
  void queryClient.invalidateQueries({ queryKey: ["files", "browse"] });
}

export function useAddFileTag() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ fileId, tag }: { fileId: number; tag: string }) => addFileTag(fileId, tag),
    onSuccess: () => invalidateFileBrowse(queryClient),
  });
}

export function useRemoveFileTag() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ fileId, tag }: { fileId: number; tag: string }) => removeFileTag(fileId, tag),
    onSuccess: () => invalidateFileBrowse(queryClient),
  });
}

export function useSaveFileNote() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ fileId, body }: { fileId: number; body: string }) => saveFileNote(fileId, body),
    onSuccess: () => invalidateFileBrowse(queryClient),
  });
}

export function useRevealFileInDestination() {
  return useMutation({
    mutationFn: (fileId: number) => revealFileInDestination(fileId),
  });
}

export function useOpenFileInDestination() {
  return useMutation({
    mutationFn: (fileId: number) => openFileInDestination(fileId),
  });
}

export function useAddFlow() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: addFlow,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
    },
  });
}

export function useRunBackup() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: runBackup,
    onMutate: (flowId) => {
      useBackupOperationStore.getState().setProgress({
        operation_id: `backup-flow-${flowId}`,
        flow_id: flowId,
        phase: "Preparing",
        files_done: 0,
        files_known: 0,
        bytes_done: 0,
        bytes_known: 0,
        total_known: false,
        percent: null,
        current_path: null,
      });
      useBackupOperationStore.getState().clearResult(flowId);
    },
    onSuccess: (result) => {
      useBackupOperationStore.getState().setResult(result);
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "changes"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "runs"] });
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
    onError: (error, flowId) => {
      useBackupOperationStore.getState().setError(flowId, getUserFacingMessage(error));
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

export function useRunVerify() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ flowId, all }: { flowId: number; all: boolean }) => runVerify(flowId, all),
    onMutate: ({ flowId }) => {
      useBackupOperationStore.getState().setProgress({
        operation_id: `verify-flow-${flowId}`,
        flow_id: flowId,
        phase: "Preparing",
        files_done: 0,
        files_known: 0,
        bytes_done: 0,
        bytes_known: 0,
        total_known: true,
        percent: 0,
        current_path: null,
      });
      useVerifyOperationStore.getState().clearResult(flowId);
    },
    onSuccess: (result) => {
      useBackupOperationStore.getState().clearActive(result.flow_id);
      useVerifyOperationStore.getState().setResult(result);
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "changes"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "runs"] });
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
    onError: (error, { flowId }) => {
      useBackupOperationStore.getState().clearActive(flowId);
      useVerifyOperationStore.getState().setError(flowId, getUserFacingMessage(error));
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

export function useRunRestore() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      flowId,
      targetPath,
      onConflict,
    }: {
      flowId: number;
      targetPath: string;
      onConflict: RestoreConflictPolicy;
    }) => runRestore(flowId, targetPath, onConflict),
    onMutate: ({ flowId }) => {
      useBackupOperationStore.getState().setProgress({
        operation_id: `restore-flow-${flowId}`,
        flow_id: flowId,
        phase: "Preparing restore",
        files_done: 0,
        files_known: 0,
        bytes_done: 0,
        bytes_known: 0,
        total_known: true,
        percent: 0,
        current_path: null,
      });
      useRestoreOperationStore.getState().clearResult(flowId);
    },
    onSuccess: (result) => {
      useBackupOperationStore.getState().clearActive(result.flow_id);
      useRestoreOperationStore.getState().setResult(result);
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "runs"] });
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
    onError: (error, { flowId }) => {
      useBackupOperationStore.getState().clearActive(flowId);
      useRestoreOperationStore.getState().setError(flowId, getUserFacingMessage(error));
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

export function useCheckChanges(flowId: number, enabled: boolean) {
  return useQuery({
    queryKey: ["flows", flowId, "changes"],
    queryFn: () => checkChanges(flowId),
    enabled,
    staleTime: 10_000,
    retry: false,
  });
}

export function usePrunePreview(flowId: number, olderThanDays: number, enabled: boolean) {
  return useQuery({
    queryKey: ["flows", flowId, "prune-preview", olderThanDays],
    queryFn: () => previewPrune(flowId, olderThanDays),
    enabled,
    staleTime: 10_000,
    retry: false,
  });
}

export function useRunPrune() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ flowId, olderThanDays }: { flowId: number; olderThanDays: number }) =>
      runPrune(flowId, olderThanDays),
    onMutate: ({ flowId }) => {
      useBackupOperationStore.getState().setProgress({
        operation_id: `prune-flow-${flowId}`,
        flow_id: flowId,
        phase: "Preparing cleanup",
        files_done: 0,
        files_known: 0,
        bytes_done: 0,
        bytes_known: 0,
        total_known: true,
        percent: 0,
        current_path: null,
      });
    },
    onSuccess: (result) => {
      useBackupOperationStore.getState().clearActive(result.flow_id);
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "changes"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "runs"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "prune-preview"] });
      void queryClient.invalidateQueries({ queryKey: ["files", "browse"] });
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
    onError: (_error, { flowId }) => {
      useBackupOperationStore.getState().clearActive(flowId);
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

/** Retention window used to flag cleanup candidates before a user picks a custom value. */
export const PRUNE_DEFAULT_RETENTION_DAYS = 30;

/**
 * Batched, read-only cleanup-eligibility check for the Dashboard red flag. Resolves each
 * Flow's effective `prune_days` (Flow, then Location, then global override) and previews at
 * that window, falling back to {@link PRUNE_DEFAULT_RETENTION_DAYS} only when nothing is set,
 * so the suggestion matches what the Clean Up dialog will actually offer for that Flow.
 */
export type PruneEligibleFlow = { flow: FlowSummary; preview: PrunePreview; olderThanDays: number };

export function usePruneEligibility(flows: FlowSummary[]): PruneEligibleFlow[] {
  const settings = useQueries({
    queries: flows.map((flow) => ({
      queryKey: ["flows", flow.id, "prune-days"],
      queryFn: () => getPruneDaysSettings(flow.id),
      staleTime: 10_000,
      retry: false,
    })),
  });

  const windows = flows.map((_, index) => {
    const result = settings[index];
    if (result?.isSuccess) return result.data.effective ?? PRUNE_DEFAULT_RETENTION_DAYS;
    // Still loading: wait. Failed: fall back so one bad lookup does not hide the panel.
    return result?.isError ? PRUNE_DEFAULT_RETENTION_DAYS : null;
  });

  const previews = useQueries({
    queries: flows.map((flow, index) => ({
      queryKey: ["flows", flow.id, "prune-preview", windows[index]],
      queryFn: () => previewPrune(flow.id, windows[index] ?? PRUNE_DEFAULT_RETENTION_DAYS),
      enabled: windows[index] !== null,
      staleTime: 60_000,
      retry: false,
    })),
  });

  const eligible: PruneEligibleFlow[] = [];
  flows.forEach((flow, index) => {
    const preview = previews[index]?.data;
    const olderThanDays = windows[index];
    if (preview && olderThanDays != null && preview.candidate_count > 0) {
      eligible.push({ flow, preview, olderThanDays });
    }
  });
  return eligible;
}

export function useDeleteSourcePreview(flowId: number, olderThanDays: number, enabled: boolean) {
  return useQuery({
    queryKey: ["flows", flowId, "delete-source-preview", olderThanDays],
    queryFn: () => previewDeleteSource(flowId, olderThanDays),
    enabled,
    staleTime: 10_000,
    retry: false,
  });
}

export function useRunDeleteSource() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      flowId,
      olderThanDays,
      mode,
    }: {
      flowId: number;
      olderThanDays: number;
      mode: DeleteSourceMode;
    }) => runDeleteSource(flowId, olderThanDays, mode),
    onMutate: ({ flowId }) => {
      useBackupOperationStore.getState().setProgress({
        operation_id: `delete-source-flow-${flowId}`,
        flow_id: flowId,
        phase: "Preparing source cleanup",
        files_done: 0,
        files_known: 0,
        bytes_done: 0,
        bytes_known: 0,
        total_known: true,
        percent: 0,
        current_path: null,
      });
    },
    onSuccess: (result) => {
      useBackupOperationStore.getState().clearActive(result.flow_id);
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "changes"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "runs"] });
      void queryClient.invalidateQueries({
        queryKey: ["flows", result.flow_id, "delete-source-preview"],
      });
      void queryClient.invalidateQueries({ queryKey: ["files", "browse"] });
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
    onError: (_error, { flowId }) => {
      useBackupOperationStore.getState().clearActive(flowId);
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

export function useReindexPreview(flowId: number, enabled: boolean) {
  return useQuery({
    queryKey: ["flows", flowId, "reindex-preview"],
    queryFn: () => previewReindex(flowId),
    enabled,
    staleTime: 10_000,
    retry: false,
  });
}

export function useRunReindex() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      flowId,
      allowUnreachableSource,
    }: {
      flowId: number;
      allowUnreachableSource: boolean;
    }) => runReindex(flowId, allowUnreachableSource),
    onMutate: ({ flowId }) => {
      useBackupOperationStore.getState().setProgress({
        operation_id: `reindex-flow-${flowId}`,
        flow_id: flowId,
        phase: "Reading the destination",
        files_done: 0,
        files_known: 0,
        bytes_done: 0,
        bytes_known: 0,
        total_known: false,
        percent: null,
        current_path: null,
      });
    },
    onSuccess: (result) => {
      useBackupOperationStore.getState().clearActive(result.flow_id);
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "changes"] });
      void queryClient.invalidateQueries({ queryKey: ["flows", result.flow_id, "runs"] });
      void queryClient.invalidateQueries({
        queryKey: ["flows", result.flow_id, "reindex-preview"],
      });
      void queryClient.invalidateQueries({ queryKey: ["files", "browse"] });
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
    onError: (_error, { flowId }) => {
      useBackupOperationStore.getState().clearActive(flowId);
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

export function useDeleteSourceDaysSettings(flowId: number) {
  return useQuery({
    queryKey: ["flows", flowId, "delete-source-days"],
    queryFn: () => getDeleteSourceDaysSettings(flowId),
    staleTime: 10_000,
  });
}

/** The raw `delete_source_days` override on one Location, independent of any Flow. */
export function useLocationDeleteSourceDays(locationId: number) {
  return useQuery({
    queryKey: ["locations", locationId, "delete-source-days"],
    queryFn: () => getLocationDeleteSourceDays(locationId),
    staleTime: 10_000,
  });
}

/**
 * A Flow-scoped edit only ever affects that one Flow's resolved value, but a
 * Location-scoped edit affects every Flow that Location sources. The caller (Flow
 * Detail vs the Locations page) does not know that set, so both mutations invalidate
 * every `delete-source-days` query rather than a specific Flow's.
 */
function invalidateAllDeleteSourceDaysQueries(queryClient: ReturnType<typeof useQueryClient>) {
  void queryClient.invalidateQueries({
    predicate: (query) => query.queryKey.includes("delete-source-days"),
  });
}

export function useSetDeleteSourceDays() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ scope, id, days }: { scope: DeleteSourceDaysScope; id: number; days: number }) =>
      setDeleteSourceDays(scope, id, days),
    onSuccess: () => invalidateAllDeleteSourceDaysQueries(queryClient),
  });
}

export function useUnsetDeleteSourceDays() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ scope, id }: { scope: DeleteSourceDaysScope; id: number }) =>
      unsetDeleteSourceDays(scope, id),
    onSuccess: () => invalidateAllDeleteSourceDaysQueries(queryClient),
  });
}

export function usePruneDaysSettings(flowId: number) {
  return useQuery({
    queryKey: ["flows", flowId, "prune-days"],
    queryFn: () => getPruneDaysSettings(flowId),
    staleTime: 10_000,
  });
}

/** The raw `prune_days` override on one Location, independent of any Flow. */
export function useLocationPruneDays(locationId: number) {
  return useQuery({
    queryKey: ["locations", locationId, "prune-days"],
    queryFn: () => getLocationPruneDays(locationId),
    staleTime: 10_000,
  });
}

/** The global `prune_days` default, with no Flow or Location in view, for the Settings page. */
export function useGlobalPruneDays() {
  return useQuery({
    queryKey: ["settings", "global", "prune-days"],
    queryFn: () => getGlobalPruneDays(),
    staleTime: 10_000,
  });
}

const globalExcludesKey = ["settings", "global", "excludes"] as const;

export function useGlobalExcludes() {
  return useQuery({
    queryKey: globalExcludesKey,
    queryFn: () => getGlobalExcludes(),
    staleTime: 10_000,
  });
}

export function useSetGlobalExcludes() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (patterns: string[]) => setGlobalExcludes(patterns),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: globalExcludesKey }),
  });
}

const skippedGlobalExcludesKey = ({ scope, id }: SkipScope) =>
  ["settings", scope, id, "skipped-global-excludes"] as const;

export function useSkippedGlobalExcludes(input: SkipScope | null) {
  return useQuery({
    queryKey: input ? skippedGlobalExcludesKey(input) : ["settings", "skipped-global-excludes"],
    queryFn: () => getSkippedGlobalExcludes(input as SkipScope),
    enabled: input !== null,
    staleTime: 10_000,
  });
}

export function useSetSkippedGlobalExcludes() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (input: SkipScope & { patterns: string[] }) => setSkippedGlobalExcludes(input),
    onSuccess: (_result, input) =>
      queryClient.invalidateQueries({ queryKey: skippedGlobalExcludesKey(input) }),
  });
}

/**
 * A Flow- or Location-scoped edit only ever affects that one scope's resolved value,
 * but a Global edit can change the effective value everywhere no narrower override
 * exists. The caller (Settings, Flow Detail, or Locations) does not know that set,
 * so every mutation invalidates every `prune-days` query rather than a specific one.
 */
function invalidateAllPruneDaysQueries(queryClient: ReturnType<typeof useQueryClient>) {
  void queryClient.invalidateQueries({
    predicate: (query) => query.queryKey.includes("prune-days"),
  });
}

export function useSetPruneDays() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ scope, id, days }: { scope: PruneDaysScope; id: number | null; days: number }) =>
      setPruneDays(scope, id, days),
    onSuccess: () => invalidateAllPruneDaysQueries(queryClient),
  });
}

export function useUnsetPruneDays() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ scope, id }: { scope: PruneDaysScope; id: number | null }) =>
      unsetPruneDays(scope, id),
    onSuccess: () => invalidateAllPruneDaysQueries(queryClient),
  });
}

export function useStopBehaviorSettings(flowId: number) {
  return useQuery({
    queryKey: ["flows", flowId, "stop-behavior"],
    queryFn: () => getStopBehaviorSettings(flowId),
    staleTime: 10_000,
  });
}

/** The raw `stop_behavior` override on one Location, independent of any Flow. */
export function useLocationStopBehavior(locationId: number) {
  return useQuery({
    queryKey: ["locations", locationId, "stop-behavior"],
    queryFn: () => getLocationStopBehavior(locationId),
    staleTime: 10_000,
  });
}

/** The global `stop_behavior` default, with no Flow or Location in view, for the Settings page. */
export function useGlobalStopBehavior() {
  return useQuery({
    queryKey: ["settings", "global", "stop-behavior"],
    queryFn: () => getGlobalStopBehavior(),
    staleTime: 10_000,
  });
}

/** Mirrors {@link invalidateAllPruneDaysQueries}. See its comment for why this is broad. */
function invalidateAllStopBehaviorQueries(queryClient: ReturnType<typeof useQueryClient>) {
  void queryClient.invalidateQueries({
    predicate: (query) => query.queryKey.includes("stop-behavior"),
  });
}

export function useSetStopBehavior() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      scope,
      id,
      value,
    }: {
      scope: StopBehaviorScope;
      id: number | null;
      value: string;
    }) => setStopBehavior(scope, id, value),
    onSuccess: () => invalidateAllStopBehaviorQueries(queryClient),
  });
}

export function useUnsetStopBehavior() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ scope, id }: { scope: StopBehaviorScope; id: number | null }) =>
      unsetStopBehavior(scope, id),
    onSuccess: () => invalidateAllStopBehaviorQueries(queryClient),
  });
}

export function useAdvancedBackupSettings(flowId: number) {
  return useQuery({
    queryKey: ["flows", flowId, "advanced-backup"],
    queryFn: () => getAdvancedBackupSettings(flowId),
    staleTime: 10_000,
  });
}

/** The raw advanced backup flag overrides on one Location, independent of any Flow. */
export function useLocationAdvancedBackupOverrides(locationId: number) {
  return useQuery({
    queryKey: ["locations", locationId, "advanced-backup"],
    queryFn: () => getLocationAdvancedBackupOverrides(locationId),
    staleTime: 10_000,
  });
}

/** The raw global advanced backup flag defaults, with no Flow or Location in view. */
export function useGlobalAdvancedBackupOverrides() {
  return useQuery({
    queryKey: ["settings", "global", "advanced-backup"],
    queryFn: () => getGlobalAdvancedBackupOverrides(),
    staleTime: 10_000,
  });
}

/** Mirrors {@link invalidateAllPruneDaysQueries}. See its comment for why this is broad. */
function invalidateAllAdvancedBackupQueries(queryClient: ReturnType<typeof useQueryClient>) {
  void queryClient.invalidateQueries({
    predicate: (query) => query.queryKey.includes("advanced-backup"),
  });
}

export function useSetAdvancedBackupSetting() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      scope,
      id,
      key,
      value,
    }: {
      scope: AdvancedBackupScope;
      id: number | null;
      key: AdvancedBackupKey;
      value: string;
    }) => setAdvancedBackupSetting(scope, id, key, value),
    onSuccess: () => invalidateAllAdvancedBackupQueries(queryClient),
  });
}

export function useUnsetAdvancedBackupSetting() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      scope,
      id,
      key,
    }: {
      scope: AdvancedBackupScope;
      id: number | null;
      key: AdvancedBackupKey;
    }) => unsetAdvancedBackupSetting(scope, id, key),
    onSuccess: () => invalidateAllAdvancedBackupQueries(queryClient),
  });
}

export function useAutoBackupPreview(enabled: boolean) {
  return useQuery({
    queryKey: ["backup", "auto", "preview"],
    queryFn: previewAutoBackup,
    enabled,
    staleTime: 10_000,
    retry: false,
  });
}

export function useRunAutoBackup() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: runAutoBackup,
    onSuccess: (result) => {
      for (const flow of result.flows) {
        if (flow.flow_id <= 0 || flow.status === "skipped") continue;
        useBackupOperationStore.getState().setResult({
          operation_id: result.operation_id,
          flow_id: flow.flow_id,
          flow_name: flow.flow_name,
          status: flow.status,
          message: flow.message,
          files_copied: flow.files_copied,
          bytes_copied: flow.bytes_copied,
          files_seen: flow.files_seen,
          files_failed: flow.files_failed,
          failed_paths: [],
          warnings: flow.warnings,
        });
        void queryClient.invalidateQueries({ queryKey: ["flows", flow.flow_id, "changes"] });
        void queryClient.invalidateQueries({ queryKey: ["flows", flow.flow_id, "runs"] });
      }
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
      void queryClient.invalidateQueries({ queryKey: ["backup", "auto", "preview"] });
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
    onError: () => {
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

export function useRequestStopOperation() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: requestStopOperation,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["lifecycle", "state"] });
    },
  });
}

export function usePreviewLocalLocation() {
  return useMutation({
    mutationFn: ({ path, name }: { path: string; name?: string }) =>
      previewLocalLocation(path, name),
  });
}

export function useAddLocalLocation() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ path, name }: { path: string; name?: string }) => addLocalLocation(path, name),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
    },
  });
}

// `gcTime: 0` on the three mutations below: the cache keeps the variables of a finished
// mutation for five minutes otherwise, and here they hold a secret key.

export function usePreviewS3Location() {
  return useMutation({ mutationFn: previewS3Location, gcTime: 0 });
}

export function useAddS3Location() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: addS3Location,
    gcTime: 0,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
      void queryClient.invalidateQueries({ queryKey: ["s3-keys"] });
    },
  });
}

/** Every set of S3 keys in use, with the Locations that share it. */
export function useS3Keys() {
  return useQuery({
    queryKey: ["s3-keys"],
    queryFn: listS3Keys,
    // Not cached: the file and the variables can change outside the app.
    staleTime: 0,
    retry: false,
  });
}

export function useReplaceS3Keys() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: replaceS3Keys,
    gcTime: 0,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["s3-keys"] });
      void queryClient.invalidateQueries({ queryKey: ["locations"] });
      void queryClient.invalidateQueries({ queryKey: ["flows"] });
    },
  });
}

export function useLifecycleState() {
  return useQuery({
    queryKey: ["lifecycle", "state"],
    queryFn: getLifecycleState,
    staleTime: 5_000,
    retry: false,
  });
}

export function useConfirmClose() {
  return useMutation({ mutationFn: confirmClose });
}

/** The full-verify schedule for one Flow and when it last passed a full verify. */
export function useVerifyAllSettings(flowId: number) {
  return useQuery({
    queryKey: ["flows", flowId, "verify-all-days"],
    queryFn: () => getVerifyAllSettings(flowId),
    staleTime: 10_000,
  });
}

/**
 * The full-verify schedule of each Flow, in the order of `flows`. Shares the cache with
 * {@link useVerifyAllSettings}. An entry is undefined while it loads or when it fails.
 */
export function useVerifyAllSettingsList(flows: FlowSummary[]): (VerifyAllSettings | undefined)[] {
  const results = useQueries({
    queries: flows.map((flow) => ({
      queryKey: ["flows", flow.id, "verify-all-days"],
      queryFn: () => getVerifyAllSettings(flow.id),
      staleTime: 10_000,
    })),
  });
  return results.map((result) => result.data);
}

/**
 * The backup schedule of each Flow, in the order of `flows`. Uses the same cache as
 * {@link useBackupScheduleSettings}, so the Dashboard and Flow Settings never disagree.
 * An entry is undefined while it loads or when it cannot be read.
 */
export function useBackupSchedules(flows: FlowSummary[]): (BackupScheduleSettings | undefined)[] {
  const results = useQueries({
    queries: flows.map((flow) => ({
      queryKey: ["flows", flow.id, "backup-schedule"],
      queryFn: () => getBackupScheduleSettings(flow.id),
      staleTime: 10_000,
    })),
  });
  return results.map((result) => result.data);
}

/** Mirrors {@link invalidateAllPruneDaysQueries}: a global edit can move every Flow. */
function invalidateAllVerifyAllQueries(queryClient: ReturnType<typeof useQueryClient>) {
  void queryClient.invalidateQueries({
    predicate: (query) => query.queryKey.includes("verify-all-days"),
  });
}

export function useSetVerifyAllDays() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      scope,
      id,
      value,
    }: {
      scope: PruneDaysScope;
      id: number | null;
      value: string;
    }) => setVerifyAllDays(scope, id, value),
    onSuccess: () => invalidateAllVerifyAllQueries(queryClient),
  });
}

export function useUnsetVerifyAllDays() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ scope, id }: { scope: PruneDaysScope; id: number | null }) =>
      unsetVerifyAllDays(scope, id),
    onSuccess: () => invalidateAllVerifyAllQueries(queryClient),
  });
}

/** One Flow's backup schedule and when it runs next. */
export function useBackupScheduleSettings(flowId: number) {
  return useQuery({
    queryKey: ["flows", flowId, "backup-schedule"],
    queryFn: () => getBackupScheduleSettings(flowId),
    staleTime: 10_000,
  });
}

/** Mirrors {@link invalidateAllPruneDaysQueries}: a global edit can move every Flow. */
function invalidateAllBackupScheduleQueries(queryClient: ReturnType<typeof useQueryClient>) {
  void queryClient.invalidateQueries({
    predicate: (query) => query.queryKey.includes("backup-schedule"),
  });
}

/** Saves a schedule and its conditions together at one scope. */
export function useSaveBackupSchedule() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      scope,
      id,
      value,
      conditions,
    }: {
      scope: PruneDaysScope;
      id: number | null;
      value: string;
      conditions: ScheduleConditions;
    }) => saveBackupSchedule(scope, id, value, conditions),
    onSuccess: () => invalidateAllBackupScheduleQueries(queryClient),
  });
}

export function useUnsetBackupSchedule() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ scope, id }: { scope: PruneDaysScope; id: number | null }) =>
      unsetBackupSchedule(scope, id),
    onSuccess: () => invalidateAllBackupScheduleQueries(queryClient),
  });
}

/** The global default schedule and its conditions. */
export function useGlobalBackupSchedule() {
  return useQuery({
    queryKey: ["settings", "backup-schedule"],
    queryFn: () => getGlobalBackupSchedule(),
    staleTime: 10_000,
  });
}

const scheduleJobKey = ["settings", "schedule-job"] as const;

/** Whether the hourly job that runs scheduled backups is in place. */
export function useScheduleJobStatus() {
  return useQuery({
    queryKey: scheduleJobKey,
    queryFn: () => getScheduleJobStatus(),
    staleTime: 10_000,
  });
}

/**
 * Adds or removes the hourly job. The native command returns the new status, so the
 * cache takes it directly and no refetch is needed.
 */
export function useSetScheduleJobOn() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (on: boolean) => (on ? installScheduleJob() : removeScheduleJob()),
    onSuccess: (status) => queryClient.setQueryData(scheduleJobKey, status),
  });
}

const cliInstallKey = ["settings", "cli-install"] as const;

/** Whether the bundled `nodh` tool is linked onto `PATH`. */
export function useCliInstallStatus() {
  return useQuery({
    queryKey: cliInstallKey,
    queryFn: () => getCliInstallStatus(),
    staleTime: 10_000,
  });
}

/**
 * Links or removes the `nodh` tool. The native command returns the new status, so the
 * cache takes it directly and no refetch is needed.
 */
export function useSetCliInstalled() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (installed: boolean) => (installed ? installCli() : uninstallCli()),
    onSuccess: (status) => queryClient.setQueryData(cliInstallKey, status),
  });
}
