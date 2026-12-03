import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import userEvent from "@testing-library/user-event";

import { DashboardPage } from "@/features/dashboard/dashboard-page";
import type { AutoBackupPreview, PrunePreview } from "@/schemas/backup-operation";
import type { CatalogState, FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";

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
  browseQuery: string | undefined;
  pruneEligible: Array<{ flow: FlowSummary; preview: PrunePreview; olderThanDays: number }>;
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
  browseQuery: undefined,
  pruneEligible: [],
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
  useBrowseFiles: (input: { query?: string }) => {
    queryState.browseQuery = input.query;
    return {
      isPending: false,
      isError: false,
      error: null,
      data: {
        scope: "all_backups",
        flow_id: null,
        prefix: null,
        query: input.query ?? null,
        returned: input.query ? 1 : 0,
        limit: 6,
        truncated: false,
        entries: input.query
          ? [
              {
                id: 44,
                flow_id: 1,
                flow_name: "Photos archive",
                path: "2026/report.pdf",
                name: "report.pdf",
                parent: "2026",
                kind: "file",
                state: "verified",
                size: 12,
                modified_ms: 1_787_331_600_000,
                meta_offloaded: false,
                error: null,
                state_changed_at: null,
              },
            ]
          : [],
      },
    };
  },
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
}));

vi.mock("@/app/backup-operations", () => ({
  useBackupOperationEvents: () => undefined,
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
    queryState.browseQuery = undefined;
    queryState.pruneEligible = [];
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

  it("renders real Flow status counts and attention actions", () => {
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

    expect(screen.getByRole("button", { name: "Search backups" })).toBeEnabled();
    expect(screen.getByText("1 Flow")).toBeTruthy();
    expect(screen.getByText("2 Flows")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Needs attention" })).toBeTruthy();
    expect(
      screen.getByText("Destination Travel drive is not connected. Connect it to back up."),
    ).toBeTruthy();
    expect(screen.getByRole("link", { name: "Review Location" })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "Run Backup" }).length).toBeGreaterThan(0);
    // The Flows come before the attention summary.
    const flowList = screen.getByRole("region", { name: "Backup Flows" });
    const attention = screen.getByRole("heading", { name: "Needs attention" });
    expect(
      flowList.compareDocumentPosition(attention) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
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

    expect(screen.getByRole("heading", { name: "Cleanup suggestions" })).toBeTruthy();
    expect(screen.getByText("12 deleted files older than 45 days · 2 MB recoverable")).toBeTruthy();
    const item = screen
      .getByText("12 deleted files older than 45 days · 2 MB recoverable")
      .closest("a");
    expect(item).toHaveAttribute("href", "/flows/4?tab=settings");
  });

  it("stays quiet when nothing is eligible for cleanup", () => {
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" })];

    renderPage();

    expect(screen.queryByRole("heading", { name: "Cleanup suggestions" })).toBeNull();
  });

  it("opens Dashboard search and links results to Browse", async () => {
    const user = userEvent.setup();
    queryState.catalog = readyCatalog;
    queryState.flows = [flow({ id: 1, name: "Photos archive" })];

    renderPage();

    await user.click(screen.getByRole("button", { name: "Search backups" }));
    await user.type(screen.getByRole("textbox", { name: "Search backed-up files" }), "report");

    expect(queryState.browseQuery).toBe("report");
    expect(screen.getByRole("link", { name: /report.pdf/ })).toHaveAttribute(
      "href",
      "/files?query=report&flow=1",
    );
    expect(screen.getByRole("link", { name: "Open Browse" })).toHaveAttribute(
      "href",
      "/files?query=report",
    );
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

    expect(screen.getByRole("heading", { name: "Running now" })).toBeTruthy();
    expect(screen.getAllByText("Laptop mirror")).toHaveLength(2);
    expect(screen.getByText("Photos to Backup drive")).toBeTruthy();
  });
});
