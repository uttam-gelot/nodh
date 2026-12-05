import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { DashboardPage } from "@/features/dashboard/dashboard-page";
import type { AutoBackupPreview, PrunePreview } from "@/schemas/backup-operation";
import type { CatalogState, FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import type { BackupScheduleSettings } from "@/schemas/backup-schedule";
import type { DriveSpace } from "@/schemas/drive-space";
import type { CatalogStats } from "@/schemas/catalog-stats";
import type { FlowRunSummary } from "@/schemas/flow-runs";

const missingCatalog: CatalogState = {
  status: "missing",
  message: "Your backup catalog has not been created yet.",
  details: null,
};

const readyCatalog: CatalogState = {
  status: "ready",
  message: "Your backup catalog is ready.",
  details: null,
};

const folderLocation = (overrides: Partial<LocationSummary>): LocationSummary => ({
  id: 1,
  name: "source",
  kind: "local",
  location_type: "folder",
  target: "/Users/me/Source",
  reachability: "reachable",
  in_use: true,
  capability_summary: "Full metadata fidelity",
  capability_report: [],
  probed_at: "2026-08-22T08:00:00.000Z",
  credential_env: null,
  ...overrides,
});

const flow = (overrides: Partial<FlowSummary>): FlowSummary => ({
  id: 1,
  name: "Photos archive",
  source: folderLocation({ id: 1, name: "Photos", target: "/Users/me/Photos" }),
  destination: folderLocation({
    id: 2,
    name: "Backup drive",
    location_type: "external_drive",
    target: "/Volumes/Backup/Photos",
  }),
  destination_prefix: "Photos archive",
  excludes: [],
  last_run_status: "complete",
  last_run_at: "2026-08-21T10:30:00.000Z",
  ...overrides,
});

const queryState = vi.hoisted<{
  catalog: CatalogState;
  flows: FlowSummary[];
  flowsPending: boolean;
  flowsError: Error | null;
  autoPreview: AutoBackupPreview;
  schedules: Array<BackupScheduleSettings | undefined>;
  pruneEligible: Array<{ flow: FlowSummary; preview: PrunePreview; olderThanDays: number }>;
  recentRuns: FlowRunSummary[];
  stats: CatalogStats;
  drives: DriveSpace[];
}>(() => ({
  catalog: {
    status: "missing",
    message: "Your backup catalog has not been created yet.",
    details: null,
  },
  flows: [] as FlowSummary[],
  flowsPending: false,
  flowsError: null as Error | null,
  autoPreview: {
    targets: [],
    skipped: [],
    mounted_devices: 0,
    runnable_flows: 0,
  },
  schedules: [],
  pruneEligible: [],
  recentRuns: [],
  stats: { flows: [], categories: [], last_verified_at: null },
  drives: [],
}));
const runBackup = vi.fn();
const runAutoBackup = vi.fn();
const requestStop = vi.fn();

vi.mock("@/app/queries", () => ({
  useAppBootstrap: () => ({
    isPending: false,
    isSuccess: true,
    isError: false,
    data: {
      app_version: "0.1.0",
      backend_ready: true,
      catalog: queryState.catalog,
    },
  }),
  useCatalogState: () => ({
    isPending: false,
    data: queryState.catalog,
    error: null,
  }),
  useLocations: () => ({ data: [], isPending: false, isError: false }),
  useFlows: () => ({
    isPending: queryState.flowsPending,
    isError: Boolean(queryState.flowsError),
    data: queryState.flows,
    error: queryState.flowsError,
  }),
  useInitializeCatalog: () => ({
    isPending: false,
    error: null,
    mutateAsync: vi.fn(),
  }),
  useRunBackup: () => ({
    isPending: false,
    mutateAsync: runBackup,
  }),
  useAutoBackupPreview: () => ({
    isPending: false,
    isError: false,
    isFetching: false,
    data: queryState.autoPreview,
    error: null,
    refetch: vi.fn(),
  }),
  useRunAutoBackup: () => ({
    isPending: false,
    data: undefined,
    mutateAsync: runAutoBackup,
  }),
  useRequestStopOperation: () => ({
    isPending: false,
    mutateAsync: requestStop,
  }),
  usePruneEligibility: () => queryState.pruneEligible,
  useBackupSchedules: () => queryState.schedules,
  useVerifyAllSettingsList: () => [],
  useCatalogStats: () => ({
    isPending: false,
    isError: false,
    isSuccess: true,
    data: queryState.stats,
    error: null,
    refetch: vi.fn(),
  }),
  useDriveSpace: () => ({
    isPending: false,
    isError: false,
    isSuccess: true,
    data: queryState.drives,
    error: null,
  }),
  useRecentRuns: () => ({
    isPending: false,
    isError: false,
    isSuccess: true,
    data: queryState.recentRuns,
    error: null,
    refetch: vi.fn(),
  }),
}));

vi.mock("@/app/backup-operations", () => ({
  useBackupOperationEvents: () => undefined,
  useFlowsWithLiveRuns: <T,>(flows: T[]) => flows,
  useBackupOperation: () => ({
    active: undefined,
    result: undefined,
    error: undefined,
    clearResult: vi.fn(),
  }),
}));

function renderPage() {
  const queryClient = new QueryClient();
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter future={{ v7_startTransition: true, v7_relativeSplatPath: true }}>
        <DashboardPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("DashboardPage", () => {
  beforeEach(() => {
    queryState.catalog = missingCatalog;
    queryState.flows = [];
    queryState.flowsPending = false;
    queryState.flowsError = null;
    queryState.autoPreview = {
      targets: [],
      skipped: [],
      mounted_devices: 0,
      runnable_flows: 0,
    };
    runBackup.mockReset();
    runAutoBackup.mockReset();
    requestStop.mockReset();
    queryState.schedules = [];
    queryState.pruneEligible = [];
    queryState.recentRuns = [];
    queryState.stats = { flows: [], categories: [], last_verified_at: null };
    queryState.drives = [];
  });

  afterEach(() => {
    cleanup();
  });

  it("renders the truthful empty setup state", () => {
    renderPage();

    expect(screen.getByRole("heading", { name: "Dashboard" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Set up your first backup" })).toBeTruthy();
    expect(screen.getByText("0 of 5 done")).toBeTruthy();
    const current = screen.getByRole("listitem", { current: "step" });
    expect(current).toHaveTextContent("Create the backup catalog");
    expect(screen.getByRole("button", { name: "Create catalog" })).toBeTruthy();
  });

  it("moves the setup guide to the next step once the catalog is ready", () => {
    queryState.catalog = readyCatalog;
    renderPage();

    expect(screen.getByText("1 of 5 done")).toBeTruthy();
    const current = screen.getByRole("listitem", { current: "step" });
    expect(current).toHaveTextContent("Add the folder you want to protect");
    expect(screen.getByRole("link", { name: "Add folder" })).toHaveAttribute(
      "href",
      "/locations?add=1&returnTo=dashboard",
    );
  });

  it("leads with the worst Flow and lists every problem, worst first", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [
      flow({ id: 1, name: "Photos archive" }),
      flow({
        id: 2,
        name: "Drive backup",
        destination: folderLocation({
          id: 3,
          name: "Travel drive",
          location_type: "external_drive",
          target: "/Volumes/Travel",
          reachability: "missing_drive",
        }),
        last_run_status: "failed",
        last_run_at: "2026-08-22T10:30:00.000Z",
      }),
      flow({
        id: 3,
        name: "Work docs",
        destination_prefix: "Work docs",
        last_run_status: null,
        last_run_at: null,
      }),
    ];

    renderPage();

    // One card says it: the count of problems, then each problem once, with its fix.
    const hero = screen.getByRole("region", { name: "2 issues need attention" });
    const list = within(hero).getByRole("list", { name: "Needs attention" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent(
      "Drive backupDestination Travel drive is not connected. Connect it to back up.",
    );
    expect(
      within(rows[0]!).getByRole("link", { name: "Review Location: Drive backup" }),
    ).toHaveAttribute("href", "/locations");
    expect(screen.getAllByText(/Travel drive is not connected/)).toHaveLength(1);
    expect(rows[1]).toHaveTextContent("Work docs");
    expect(within(rows[1]!).getByRole("link", { name: "Open Flow: Work docs" })).toHaveAttribute(
      "href",
      "/flows/3",
    );
    // Flows show only when they need something: no Flow cards and no per-Flow Run Backup.
    expect(screen.queryByRole("region", { name: "Backup Flows" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Run Backup" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Search backups" })).toBeNull();
  });

  it("says everything is backed up and names the next scheduled backup", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" }), flow({ id: 2, name: "Docs" })];
    queryState.schedules = [
      undefined,
      {
        flow_override: "daily:21",
        location_override: null,
        global_value: null,
        effective: "daily:21",
        effective_source: "flow",
        last_attempt_at: null,
        next_due_at: "2999-01-01T21:00:00Z",
        present: true,
        conditions: { skip_on_battery: false, catch_up: true },
        inherited_conditions: { skip_on_battery: false, catch_up: true },
      },
    ];

    renderPage();

    const hero = screen.getByRole("region", { name: "Everything is backed up" });
    expect(hero).toHaveTextContent("2 Flows.");
    expect(hero).toHaveTextContent("Next backup: Docs,");
    expect(within(hero).queryByRole("link")).toBeNull();
    expect(screen.queryByRole("list", { name: "Needs attention" })).toBeNull();
  });

  it("shows recent operations of every Flow, each linking to its Runs tab", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" }), flow({ id: 2, name: "Docs" })];
    const today = new Date();
    queryState.recentRuns = [
      {
        id: 11,
        flow_id: 2,
        kind: "verify",
        status: "failed",
        started_at: today.toISOString(),
        finished_at: today.toISOString(),
        host: "laptop",
        files: 0,
        bytes: 0,
        summary: { error: "The backup drive is not connected." },
      },
      {
        id: 10,
        flow_id: 1,
        kind: "backup",
        status: "complete",
        started_at: today.toISOString(),
        finished_at: today.toISOString(),
        host: "laptop",
        files: 3,
        bytes: 2048,
        summary: null,
      },
    ];

    renderPage();

    const activity = screen.getByRole("region", { name: "Backup activity" });
    expect(activity).toHaveTextContent("1 backup on 1 day, 2 KB copied in the last 30 days.");
    expect(within(activity).getByRole("img", { name: /1 operation failed/ })).toBeTruthy();
    const failed = within(activity).getByRole("link", { name: "Verify · Docs, Failed" });
    expect(failed).toHaveAttribute("href", "/flows/2?tab=runs");
    expect(failed).toHaveTextContent("The backup drive is not connected.");
    expect(within(activity).getByRole("link", { name: /Photos archive/ })).toHaveAttribute(
      "href",
      "/flows/1?tab=runs",
    );
  });

  it("shows backup totals and what the backed-up files are", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [
      flow({ id: 1, name: "Photos archive" }),
      flow({
        id: 2,
        name: "Docs",
        destination: folderLocation({
          id: 9,
          name: "Old HDD",
          location_type: "external_drive",
          reachability: "missing_drive",
        }),
      }),
    ];
    const none = { files: 0, bytes: 0 };
    queryState.stats = {
      flows: [
        {
          flow_id: 1,
          verified: { files: 3, bytes: 3072 },
          copied: { files: 1, bytes: 1024 },
          pending: none,
          failed: { files: 2, bytes: 10 },
          deleted_from_source: none,
        },
      ],
      categories: [
        { category: "photos", files: 3, bytes: 3072 },
        { category: "other", files: 1, bytes: 1024 },
      ],
      last_verified_at: null,
    };

    renderPage();

    const totals = screen.getByLabelText("Backup totals");
    expect(totals).toHaveTextContent("Protected4 files4 KB");
    expect(totals).toHaveTextContent("Verified75%Never checked");
    expect(totals).toHaveTextContent("1 of 2 connectedNot connected: Old HDD");

    const states = screen.getByRole("list", { name: "Files by state" });
    expect(within(states).getByRole("link", { name: /Failed/ })).toHaveAttribute(
      "href",
      "/files?state=failed&view=list",
    );
    expect(within(states).queryByText("Waiting to copy")).toBeNull();
    const types = screen.getByRole("list", { name: "Protected files by type" });
    expect(types).toHaveTextContent("Photos3 files · 3 KB");
  });

  it("shows the space on each external drive, live or last saved", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" }), flow({ id: 2, name: "Docs" })];
    const gb = 1024 ** 3;
    queryState.drives = [
      {
        key: "/Volumes/Archive HDD",
        name: "Archive HDD",
        // Two Locations are folders on this one drive: it shows once, split by Flow.
        location_ids: [4, 6],
        connected: true,
        total: 100 * gb,
        free: 5 * gb,
        measured_at: "2026-12-01T00:00:00Z",
        flows: [
          { flow_id: 1, bytes: 60 * gb },
          { flow_id: 2, bytes: 10 * gb },
        ],
      },
      {
        key: "/Volumes/Drawer SSD",
        name: "Drawer SSD",
        location_ids: [5],
        connected: false,
        total: null,
        free: null,
        measured_at: null,
        flows: [],
      },
    ];

    renderPage();

    const drives = screen.getByRole("region", { name: "Drives" });
    const archive = within(drives).getByRole("article", { name: "Archive HDD" });
    expect(archive).toHaveTextContent("Almost full · 5 GB free of 100 GB");
    expect(within(archive).getByRole("list", { name: "Space on Archive HDD" })).toHaveTextContent(
      "Photos archive60 GBDocs10 GB",
    );
    expect(within(drives).getAllByRole("article")).toHaveLength(2);
    expect(within(archive).getByRole("link", { name: /Docs/ })).toHaveAttribute("href", "/flows/2");
    const drawer = within(drives).getByRole("article", { name: "Drawer SSD" });
    expect(drawer).toHaveTextContent("Not connected");
    expect(drawer).toHaveTextContent("Not connected yet");
  });

  it("hides the drives section when there is no external drive", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" })];

    renderPage();

    expect(screen.queryByRole("region", { name: "Drives" })).toBeNull();
  });

  it("says when no backup ran in the last 30 days", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" })];

    renderPage();

    const activity = screen.getByRole("region", { name: "Backup activity" });
    expect(activity).toHaveTextContent("No backups in the last 30 days.");
    expect(activity).toHaveTextContent("Operations show here after the first backup.");
  });

  it("shows a cleanup suggestion linking to a Flow's Settings tab", () => {
    queryState.catalog = readyCatalog;
    const staleFlow = flow({ id: 4, name: "Archive backup" });
    queryState.flows = [staleFlow];
    queryState.pruneEligible = [
      {
        flow: staleFlow,
        preview: {
          flow_id: 4,
          flow_name: "Archive backup",
          older_than_days: 45,
          candidate_count: 12,
          bytes_recoverable: 2 * 1024 * 1024,
          candidates: [],
          truncated: false,
          warnings: [],
        },
        olderThanDays: 45,
      },
    ];

    renderPage();

    const list = screen.getByRole("list", { name: "Needs attention" });
    expect(list).toHaveTextContent("Cleanup ready");
    expect(list).toHaveTextContent("12 deleted files older than 45 days · 2 MB recoverable");
    expect(within(list).getByRole("link", { name: "Review: Archive backup" })).toHaveAttribute(
      "href",
      "/flows/4?tab=settings",
    );
  });

  it("stays quiet when nothing is eligible for cleanup", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" })];

    renderPage();

    expect(screen.queryByText("Cleanup ready")).toBeNull();
  });

  it("shows a plugged-in drive backup banner when matching Flows are ready", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" })];
    queryState.autoPreview = {
      targets: [
        {
          flow_id: 1,
          flow_name: "Photos archive",
          source_name: "Photos",
          destination_name: "Backup drive",
          destination_type: "external_drive",
          destination_target: "/Volumes/Backup/Photos",
          mount_path: "/Volumes/Backup",
          volume_id_mismatch: false,
          warnings: [],
        },
      ],
      skipped: [],
      mounted_devices: 1,
      runnable_flows: 1,
    };

    renderPage();

    expect(screen.getByLabelText("Plugged-in drive backup")).toBeTruthy();
    expect(screen.getByText("1 plugged-in Flow ready")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Back Up Drives" })).toBeTruthy();
  });

  it("shows running progress rows when a Flow is active", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [
      flow({
        id: 4,
        name: "Laptop mirror",
        last_run_status: "running",
        last_run_at: "2026-08-23T09:00:00.000Z",
      }),
    ];

    renderPage();

    expect(screen.getByRole("region", { name: "Backing up Laptop mirror" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Running now" })).toBeTruthy();
    expect(screen.getByText("Photos to Backup drive")).toBeTruthy();
  });
});
