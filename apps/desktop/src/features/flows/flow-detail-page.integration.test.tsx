import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { FlowDetailPage } from "@/features/flows/flow-detail-page";
import { setPlatform } from "@/lib/platform";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { BackupProgress, CheckChangesPreview } from "@/schemas/backup-operation";
import type { BrowseFilesInput } from "@/app/api";
import type { FlowRunSummary } from "@/schemas/flow-runs";
import { settingRow } from "../../../test/fixtures/setting-row";
import { byFullText } from "../../../test/full-text";

const source = {
  id: 1,
  name: "source",
  kind: "local" as const,
  location_type: "folder" as const,
  target: "/Users/me/Source",
  reachability: "reachable" as const,
  in_use: true,
  capability_summary: "Full metadata fidelity",
  capability_report: [],
  probed_at: null,
  credential_env: null,
};

const destination = {
  id: 2,
  name: "destination",
  kind: "local" as const,
  location_type: "folder" as const,
  target: "/Users/me/Destination",
  reachability: "reachable" as const,
  in_use: true,
  capability_summary: "Full metadata fidelity",
  capability_report: [],
  probed_at: null,
  credential_env: null,
};

const flow: FlowSummary = {
  id: 7,
  name: "source to destination",
  source,
  destination,
  destination_prefix: "nightly",
  excludes: ["node_modules/**", "*.tmp"],
  last_run_status: "complete",
  last_run_at: "2026-08-21T10:00:00Z",
};

let flows: FlowSummary[] = [flow];
let runs: FlowRunSummary[] = [];
const forgetFlow = vi.hoisted(() => vi.fn());
const setVerifyAllDays = vi.hoisted(() => vi.fn());
const setBackupSchedule = vi.hoisted(() => vi.fn());
let scheduleJobState: "unavailable" | "off" | "on" = "on";
const updateFlow = vi.hoisted(() => vi.fn());
let activeOperation: BackupProgress | undefined;
const runBackup = vi.fn();
const runRestore = vi.fn();
const runVerify = vi.fn();
const requestStop = vi.fn();
const refetchChanges = vi.fn();
let browseInput: BrowseFilesInput | undefined;
const changesPreview: CheckChangesPreview = {
  flow_id: 7,
  flow_name: "source to destination",
  destination_available: true,
  limited_reason: null,
  files_to_copy: 2,
  bytes_to_copy: 3072,
  metadata_only: 1,
  gone_from_source: 1,
  unchanged: 4,
  failed: 0,
  warnings: [],
  groups: [
    {
      action: "new",
      label: "New",
      count: 1,
      entries: [{ path: "Photos/new.jpg", kind: "file", bytes: 2048 }],
    },
    {
      action: "changed",
      label: "Changed",
      count: 1,
      entries: [{ path: "Docs/report.md", kind: "file", bytes: 1024 }],
    },
    {
      action: "metadata_only",
      label: "Metadata only",
      count: 1,
      entries: [{ path: "Docs", kind: "folder", bytes: null }],
    },
    {
      action: "gone_from_source",
      label: "Gone from source",
      count: 1,
      entries: [{ path: "Old/archive.zip", kind: null, bytes: null }],
    },
    {
      action: "unchanged",
      label: "Unchanged",
      count: 4,
      entries: [{ path: "README.md", kind: "file", bytes: 512 }],
    },
  ],
};

vi.mock("@/components/ui/select", async () => ({
  Select: (await import("../../../test/fixtures/native-select")).NativeSelect,
}));

vi.mock("@/app/queries", () => ({
  useFlowRuns: () => ({
    data: runs,
    isPending: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
  }),
  useGlobalExcludes: () => ({ data: ["*.log"], isPending: false, error: null }),
  useSkippedGlobalExcludes: () => ({ data: [], isPending: false, error: null }),
  useSetSkippedGlobalExcludes: () => ({ mutate: vi.fn(), isPending: false, error: null }),
  useOpenFileInDestination: () => ({ mutate: vi.fn() }),
  useNameCheck: () => ({ isFetching: false, isError: false, error: null }),
  useUpdateFlow: () => ({
    mutate: updateFlow,
    reset: vi.fn(),
    isPending: false,
    isError: false,
    error: null,
  }),
  useFlows: () => ({
    data: flows,
    isPending: false,
    isError: false,
  }),
  useRunBackup: () => ({
    mutateAsync: runBackup,
    isPending: false,
  }),
  useRunVerify: () => ({
    mutateAsync: runVerify,
    isPending: false,
  }),
  useRunRestore: () => ({
    mutateAsync: runRestore,
    isPending: false,
  }),
  useRequestStopOperation: () => ({
    mutateAsync: requestStop,
    isPending: false,
  }),
  useCheckChanges: () => ({
    data: changesPreview,
    isPending: false,
    isError: false,
    error: null,
    refetch: refetchChanges,
  }),
  useBrowseFiles: (input: BrowseFilesInput) => {
    browseInput = input;
    return {
      data: {
        scope: "flow",
        flow_id: 7,
        prefix: input.prefix ?? null,
        query: input.query ?? null,
        returned: 2,
        limit: input.limit ?? 500,
        truncated: false,
        entries: [
          {
            id: 11,
            flow_id: 7,
            flow_name: "source to destination",
            path: "Docs",
            name: "Docs",
            parent: "",
            kind: "folder" as const,
            state: "verified" as const,
            size: 4096,
            modified_ms: 1_787_331_600_000,
            meta_offloaded: false,
            error: null,
            state_changed_at: "2026-08-21T10:00:00Z",
          },
          {
            id: 12,
            flow_id: 7,
            flow_name: "source to destination",
            path: "Docs/report.md",
            name: "report.md",
            parent: "Docs",
            kind: "file" as const,
            state: "verified" as const,
            size: 1024,
            modified_ms: 1_787_331_600_000,
            meta_offloaded: false,
            error: null,
            state_changed_at: "2026-08-21T10:00:00Z",
          },
        ],
      },
      isPending: false,
      isError: false,
      error: null,
    };
  },
  PRUNE_DEFAULT_RETENTION_DAYS: 30,
  usePrunePreview: () => ({
    data: undefined,
    isPending: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
  }),
  useForgetFlow: () => ({ mutateAsync: forgetFlow, isPending: false }),
  useRunPrune: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
    error: null,
    data: undefined,
    reset: vi.fn(),
  }),
  useDeleteSourceDaysSettings: () => ({
    data: {
      flow_override: null,
      location_override: null,
      global_value: null,
      effective: null,
      effective_source: "none",
    },
    isPending: false,
  }),
  useSetDeleteSourceDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useUnsetDeleteSourceDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  usePruneDaysSettings: () => ({
    data: {
      flow_override: null,
      location_override: null,
      global_value: null,
      effective: null,
      effective_source: "none",
    },
    isPending: false,
  }),
  useSetPruneDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useUnsetPruneDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useVerifyAllSettings: () => ({
    data: {
      flow_override: null,
      location_override: null,
      global_value: null,
      effective_days: 30,
      effective_source: "default",
      last_full_verify_at: null,
      due: true,
    },
    isPending: false,
    isError: false,
  }),
  useSetVerifyAllDays: () => ({
    mutateAsync: setVerifyAllDays,
    isPending: false,
  }),
  useUnsetVerifyAllDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useBackupScheduleSettings: () => ({
    data: {
      flow_override: "every:6",
      location_override: null,
      global_value: null,
      effective: "every:6",
      effective_source: "flow",
      last_attempt_at: null,
      next_due_at: "2000-01-01T00:00:00Z",
      present: false,
      conditions: { skip_on_battery: false, catch_up: true },
      inherited_conditions: { skip_on_battery: false, catch_up: true },
    },
    isPending: false,
    isError: false,
  }),
  useScheduleJobStatus: () => ({
    data: { state: scheduleJobState },
    isPending: false,
    isError: false,
  }),
  useSaveBackupSchedule: () => ({
    mutate: setBackupSchedule,
    reset: vi.fn(),
    isPending: false,
    error: null,
  }),
  useUnsetBackupSchedule: () => ({
    mutate: vi.fn(),
    reset: vi.fn(),
    isPending: false,
    error: null,
  }),
  useStopBehaviorSettings: () => ({
    data: {
      flow_override: null,
      location_override: null,
      global_value: null,
      effective: "after_current_file",
      effective_source: "default",
    },
    isPending: false,
  }),
  useSetStopBehavior: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useUnsetStopBehavior: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useAdvancedBackupSettings: () => ({
    data: {
      writers: {
        flow_override: null,
        location_override: null,
        global_value: null,
        effective: null,
        effective_source: "none",
      },
      files_cache: {
        flow_override: null,
        location_override: null,
        global_value: null,
        effective: "ctime,inode,size",
        effective_source: "default",
      },
      ignore_inode: {
        flow_override: null,
        location_override: null,
        global_value: null,
        effective: "false",
        effective_source: "default",
      },
      clone_files: {
        flow_override: null,
        location_override: null,
        global_value: null,
        effective: "true",
        effective_source: "default",
      },
      durability: {
        flow_override: null,
        location_override: null,
        global_value: null,
        effective: "safe",
        effective_source: "default",
      },
    },
    isPending: false,
  }),
  useSetAdvancedBackupSetting: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useUnsetAdvancedBackupSetting: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useDeleteSourcePreview: () => ({
    data: undefined,
    isPending: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
  }),
  useRunDeleteSource: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
    error: null,
    data: undefined,
    reset: vi.fn(),
  }),
  useReindexPreview: () => ({
    data: undefined,
    isPending: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
  }),
  useRunReindex: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
    error: null,
    data: undefined,
    reset: vi.fn(),
  }),
}));

vi.mock("@/app/backup-operations", () => ({
  useBackupOperationEvents: () => undefined,
  useBackupOperation: () => ({
    active: activeOperation,
    result: undefined,
    error: undefined,
    clearResult: vi.fn(),
  }),
  useVerifyOperation: () => ({
    result: undefined,
    error: undefined,
    clearResult: vi.fn(),
  }),
  useRestoreOperation: () => ({
    result: undefined,
    error: undefined,
    clearResult: vi.fn(),
  }),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

afterEach(() => {
  cleanup();
  scheduleJobState = "on";
  setBackupSchedule.mockReset();
  flows = [flow];
  runs = [];
  runBackup.mockReset();
  runRestore.mockReset();
  runVerify.mockReset();
  requestStop.mockReset();
  refetchChanges.mockReset();
  browseInput = undefined;
  activeOperation = undefined;
  updateFlow.mockReset();
});

function renderPage(path = "/flows/7") {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="/flows/:flowId" element={<FlowDetailPage />} />
        <Route path="/flows" element={<div>Flows list</div>} />
      </Routes>
    </MemoryRouter>,
  );
}

describe("FlowDetailPage", () => {
  it("renders real Flow detail data from the route id", () => {
    renderPage();

    expect(screen.getByRole("heading", { name: "source to destination" })).toBeTruthy();
    expect(screen.getByText(byFullText("/Users/me/Source"))).toBeTruthy();
    expect(screen.getByText(byFullText("/Users/me/Destination"))).toBeTruthy();
    expect(screen.getAllByText("Last backup complete").length).toBeGreaterThan(0);
    const [runButton] = screen.getAllByRole("button", { name: /Run Backup/ });
    expect(runButton).toBeEnabled();
  });

  it("names the blocker instead of Ready to run when the destination drive is missing", () => {
    flows = [
      {
        ...flow,
        destination: { ...flow.destination, name: "Samsung T7", reachability: "missing_drive" },
      },
    ];
    renderPage();

    expect(screen.queryByText(/Ready to run/)).toBeNull();
    expect(screen.getByText("Cannot back up yet.")).toBeTruthy();
    // Shown in the status panel, and again as the Run Backup button's hover reason.
    expect(
      screen.getAllByText(/Destination Samsung T7 is not connected\. Connect it to back up\./)
        .length,
    ).toBeGreaterThan(0);
    expect(screen.getByText("Complete")).toBeTruthy();
  });

  it("says Cannot back up in the header instead of repeating the drive state", () => {
    flows = [
      {
        ...flow,
        destination: { ...flow.destination, name: "Samsung T7", reachability: "missing_drive" },
      },
    ];
    renderPage();

    expect(screen.getByText("Cannot back up")).toBeTruthy();
    // Only the destination card names the drive state.
    expect(screen.getAllByText("Drive not connected")).toHaveLength(1);
  });

  it("shows why a failed run failed in the Runs tab", async () => {
    const failedRun: FlowRunSummary = {
      id: 1,
      flow_id: 7,
      kind: "backup",
      status: "failed",
      started_at: "2026-08-21T10:00:00Z",
      finished_at: "2026-08-21T10:01:00Z",
      host: "mac",
      files: 3,
      bytes: 2048,
      summary: { failed: 0, error: "destination is full" },
    };
    runs = [
      failedRun,
      { ...failedRun, id: 2, summary: { failed: 2 } },
      { ...failedRun, id: 3, summary: null },
    ];
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Runs" }));

    expect(screen.getByText("destination is full")).toBeTruthy();
    expect(
      screen.getByText("2 files could not be copied. Filter the Files tab by Failed to see why."),
    ).toBeTruthy();
    expect(
      screen.getByText("nodh did not record why this run failed. Run it again to see the error."),
    ).toBeTruthy();
  });

  it("opens the Run Backup preflight and starts the selected Flow", async () => {
    const user = userEvent.setup();
    renderPage();

    const [headerRunButton] = screen.getAllByRole("button", { name: /Run Backup/ });
    expect(headerRunButton).toBeDefined();
    await user.click(headerRunButton as HTMLElement);

    expect(screen.getByRole("heading", { name: "Run Backup" })).toBeTruthy();
    expect(screen.getByText("Source Location: Reachable")).toBeTruthy();
    expect(screen.getByText("Destination Location: Reachable")).toBeTruthy();

    const runButtons = screen.getAllByRole("button", { name: /Run Backup/ });
    const dialogRunButton = runButtons[runButtons.length - 1];
    expect(dialogRunButton).toBeDefined();
    await user.click(dialogRunButton as HTMLElement);

    expect(runBackup).toHaveBeenCalledWith(7);
  });

  it("opens Check Changes from the grouped action menu", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /More/ }));
    await user.click(screen.getByRole("menuitem", { name: /Check Changes/ }));

    expect(screen.getByRole("heading", { name: "Check Changes" })).toBeTruthy();
    expect(screen.getByText(/Read-only preview/)).toBeTruthy();
    // The tree starts with folders closed, like Browse.
    expect(screen.queryByText(byFullText("Photos/new.jpg"))).toBeNull();
    await user.click(screen.getByRole("button", { name: "Expand all" }));
    expect(screen.getByText(byFullText("Photos/new.jpg"))).toBeTruthy();
    expect(screen.getByText(byFullText("Old/archive.zip"))).toBeTruthy();
  });

  it("opens Verify Backup from the grouped action menu", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /More/ }));
    await user.click(screen.getByRole("menuitem", { name: /Verify Backup/ }));

    expect(screen.getByRole("heading", { name: "Verify Backup" })).toBeTruthy();
    expect(screen.getByText(/Nothing is written to the destination/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "All files" }));
    await user.click(screen.getByRole("button", { name: /^Verify Backup$/ }));

    expect(runVerify).toHaveBeenCalledWith({ flowId: 7, all: true });
  });

  it("shows a visible reason why Verify Backup is disabled during another operation", async () => {
    activeOperation = {
      operation_id: "restore-flow-7",
      flow_id: 7,
      phase: "Restoring",
      files_done: 1,
      files_known: 4,
      bytes_done: 1024,
      bytes_known: 4096,
      total_known: true,
      percent: 25,
      current_path: null,
    };
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /More/ }));
    await user.click(screen.getByRole("menuitem", { name: /Verify Backup/ }));

    const dialog = screen.getByRole("dialog");
    expect(
      within(dialog).getAllByText(
        "Another operation is running for this Flow. Finish it before verifying.",
      ).length,
    ).toBeGreaterThan(0);
    expect(within(dialog).getByRole("button", { name: "Verify Backup" })).toBeDisabled();
  });

  it("shows Running as the latest backup while a backup is live", () => {
    flows = [{ ...flow, last_run_status: "interrupted" }];
    activeOperation = {
      operation_id: "backup-flow-7",
      flow_id: 7,
      phase: "Copying",
      files_done: 1,
      files_known: 4,
      bytes_done: 1024,
      bytes_known: 4096,
      total_known: true,
      percent: 25,
      current_path: null,
    };
    renderPage();

    const section = screen.getByRole("region", { name: "Latest backup" });
    expect(within(section).getByText("Running")).toBeTruthy();
    expect(within(section).queryByText("Interrupted")).toBeNull();
  });

  it("filters the Check Changes preview without hiding useful empty copy", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Changes" }));
    const search = screen.getByRole("searchbox", { name: "Search preview paths" });
    await user.type(search, "new.jpg");
    // A search opens every folder, so the match shows without expanding by hand.
    expect(screen.getByText(byFullText("Photos/new.jpg"))).toBeTruthy();
    expect(screen.queryByText(byFullText("Old/archive.zip"))).toBeNull();

    await user.clear(search);
    await user.type(search, "missing");
    expect(screen.getByText(/No previewed paths match/)).toBeTruthy();
    expect(screen.queryByText(byFullText("Photos/new.jpg"))).toBeNull();
  });

  it("shows the backed-up file browser in the Files tab for the current Flow", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Files" }));

    expect(screen.getByRole("searchbox", { name: "Search backed-up files" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "File browse scope" })).toBeNull();
    expect(screen.getAllByText("Docs").length).toBeGreaterThan(0);
    expect(screen.getByText("report.md")).toBeTruthy();
    expect(browseInput).toMatchObject({ flow_id: 7, limit: 500 });
  });

  it("opens Restore Files from its header button", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /^Restore Files$/ }));

    expect(screen.getByRole("heading", { name: "Restore Files" })).toBeTruthy();
    await user.type(
      screen.getByRole("textbox", { name: "Restore folder path" }),
      "/tmp/restored-nightly",
    );
    await user.click(screen.getByRole("button", { name: "Overwrite" }));
    await user.click(screen.getByRole("button", { name: /^Restore Files$/ }));

    expect(runRestore).toHaveBeenCalledWith({
      flowId: 7,
      targetPath: "/tmp/restored-nightly",
      onConflict: "overwrite",
    });
    expect(screen.queryByRole("menuitem", { name: /Browse files/ })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: /^Settings$/ })).toBeNull();
  });

  it("shows a visible reason why Restore Files is disabled until a folder is chosen", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /^Restore Files$/ }));

    expect(screen.getByText("Choose or type a restore folder first.")).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Restore Files$/ })).toBeDisabled();
  });

  it("shows Flow settings and Danger Zone behind the Settings tab", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));

    expect(screen.getByRole("heading", { name: "Flow settings" })).toBeTruthy();
    expect(screen.getByText("node_modules/**")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Danger zone" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Forget Flow" })).toBeEnabled();
  });

  it("shows the full-verify schedule, flags it as due, and can turn it off for this Flow", async () => {
    const user = userEvent.setup();
    setVerifyAllDays.mockResolvedValue(undefined);
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));

    const row = settingRow("Full verify");
    expect(within(row).getByText("Every 30 days")).toBeTruthy();
    expect(within(row).getByText(/Last full verify: never\./)).toBeTruthy();
    expect(within(row).getByText(/Due now\./)).toBeTruthy();
    expect(within(row).getByText(/does not run it on its own yet/)).toBeTruthy();

    await user.click(within(row).getByRole("button", { name: "Set" }));
    await user.click(within(row).getByRole("button", { name: "Turn off" }));
    expect(setVerifyAllDays).toHaveBeenCalledWith({ scope: "flow", id: 7, value: "off" });
  });

  it("shows the backup schedule section on the Settings tab and can turn it off", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));

    const section = screen.getByRole("region", { name: "Schedule" });
    expect(within(section).getByText("Every 6 hours")).toBeTruthy();
    expect(within(section).getByText(/Waiting for the source and the backup drive/)).toBeTruthy();

    await user.click(within(section).getByRole("button", { name: "Change schedule" }));
    await user.selectOptions(screen.getByRole("combobox", { name: "Back up" }), "Manually");
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(setBackupSchedule).toHaveBeenCalledWith(
      {
        scope: "flow",
        id: 7,
        value: "off",
        conditions: { skip_on_battery: false, catch_up: true },
      },
      expect.anything(),
    );
  });

  it("says nothing runs the schedule while scheduled backups are off in Settings", async () => {
    scheduleJobState = "off";
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));

    const section = screen.getByRole("region", { name: "Schedule" });
    expect(within(section).getByRole("note")).toHaveTextContent(/Scheduled backups are off/);
  });

  it("opens the Clean Up Old Deleted Files dialog from the Danger Zone", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: /Clean Up Old Deleted Files/ }));

    expect(screen.getByRole("heading", { name: "Clean Up Old Deleted Files" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Delete destination copies/ })).toBeDisabled();
  });

  it("opens the Delete Source After Backup dialog from the Danger Zone", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: /Delete Source After Backup/ }));

    expect(screen.getByRole("heading", { name: "Delete Source After Backup" })).toBeTruthy();
    expect(screen.getByRole("radio", { name: /Move to Trash/ })).toBeTruthy();
    expect(screen.getByRole("radio", { name: /Permanently Delete/ })).toBeTruthy();
  });

  it("names the Recycle Bin in Delete Source on Windows", async () => {
    setPlatform("windows");
    try {
      const user = userEvent.setup();
      renderPage();

      await user.click(screen.getByRole("tab", { name: "Settings" }));
      await user.click(screen.getByRole("button", { name: /Delete Source After Backup/ }));

      expect(screen.getByRole("radio", { name: /Move to Recycle Bin/ })).toBeTruthy();
      expect(screen.getByText("Files can usually be recovered from the Recycle Bin.")).toBeTruthy();
      expect(screen.getByRole("button", { name: "Move to Recycle Bin" })).toBeDisabled();
    } finally {
      setPlatform("other");
    }
  });

  it("shows a visible reason why Delete Source's confirm button is disabled", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: /Delete Source After Backup/ }));

    expect(screen.getByText("Nothing is eligible to delete from the source yet.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Move to Trash" })).toBeDisabled();
  });

  it("opens the Rebuild Index dialog from the advanced repair section", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    expect(screen.getByRole("heading", { name: "Advanced repair" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /Rebuild Index/ }));

    expect(screen.getByRole("heading", { name: "Rebuild Index" })).toBeTruthy();
    expect(screen.getByText(/Reconstruct rows even when the source can't be reached/)).toBeTruthy();
  });

  it("shows a visible reason why Rebuild Index is disabled until confirmed", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: /Rebuild Index/ }));

    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("Confirm the rebuild first.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Rebuild Index" })).toBeDisabled();
  });

  it("shows the not-set state for delete_source_days until a value is configured", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));

    expect(
      within(settingRow("Delete source after backup")).getByText(
        /nodh offers to delete source files only once a value is set/,
      ),
    ).toBeTruthy();
  });

  it("forgets the Flow only after confirmation and returns to the Flows list", async () => {
    const user = userEvent.setup();
    forgetFlow.mockResolvedValue(undefined);
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: "Forget Flow" }));
    expect(forgetFlow).not.toHaveBeenCalled();
    expect(screen.getByText(/backup files at \/Users\/me\/Destination stay in place/)).toBeTruthy();

    const dialog = screen.getByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Forget Flow" }));
    expect(forgetFlow).toHaveBeenCalledWith(7);
    expect(await screen.findByText("Flows list")).toBeTruthy();
  });

  it("renders a not-found state for an unknown Flow id", () => {
    renderPage("/flows/999");

    expect(screen.getByRole("heading", { name: "Flow not found" })).toBeTruthy();
    expect(screen.getByRole("link", { name: /Back to Flows/ })).toHaveAttribute("href", "/flows");
  });

  it("renames the Flow in place, without a window", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    const section = screen.getByRole("region", { name: "Flow settings" });
    await user.click(within(section).getByRole("button", { name: /^Rename / }));
    expect(screen.queryByRole("dialog")).toBeNull();

    const name = within(section).getByRole("textbox", { name: "Name" });
    await user.clear(name);
    await user.type(name, "nightly photos");
    const save = within(section).getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toBeEnabled());
    await user.click(save);

    expect(updateFlow).toHaveBeenCalledWith(
      { flowId: 7, name: "nightly photos" },
      expect.anything(),
    );
  });

  it("shows the Flow's own and the global exclude rules in one section", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));

    const section = screen.getByRole("region", { name: "Exclude rules" });
    const own = within(section).getByRole("list", { name: "This Flow's exclude rules" });
    expect(within(own).getByText("node_modules/**")).toBeTruthy();
    const global = within(section).getByRole("list", { name: "Global exclude rules" });
    expect(within(global).getByText("*.log")).toBeTruthy();
  });

  it("edits the Flow's own exclude rules", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: "Edit rules" }));
    const dialog = screen.getByRole("dialog", { name: "Exclude rules" });
    await user.click(within(dialog).getByRole("button", { name: "Remove *.tmp" }));
    await user.type(within(dialog).getByRole("textbox", { name: "Add a pattern" }), "*.log{Enter}");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));

    expect(updateFlow).toHaveBeenCalledWith(
      { flowId: 7, excludes: ["node_modules/**", "*.log"] },
      expect.anything(),
    );
  });

  it("refuses a duplicate exclude pattern before it reaches the list", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Settings" }));
    await user.click(screen.getByRole("button", { name: "Edit rules" }));
    const dialog = screen.getByRole("dialog", { name: "Exclude rules" });
    await user.type(within(dialog).getByRole("textbox", { name: "Add a pattern" }), "*.tmp");

    expect(within(dialog).getByText('"*.tmp" is already in the list.')).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Add" })).toBeDisabled();
  });
});
