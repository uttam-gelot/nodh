import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { HomePage } from "@/features/home/home-page";
import type { CatalogState, FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import type { BackupProgress } from "@/schemas/backup-operation";
import type { BackupScheduleSettings } from "@/schemas/backup-schedule";
import type { DriveSpace } from "@/schemas/drive-space";
import type { FlowRunSummary } from "@/schemas/flow-runs";

import { makeFlow, makeLocation } from "../../../test/fixtures/flows";
import { mutationResult, queryResult } from "../../../test/fixtures/query-results";

const readyCatalog: CatalogState = {
  status: "ready",
  message: "Your backup catalog is ready.",
  details: null,
};

const state = vi.hoisted(() => ({
  locations: [] as LocationSummary[],
  flows: [] as FlowSummary[],
  runs: [] as FlowRunSummary[],
  active: {},
  drives: [] as DriveSpace[],
  schedules: [] as (BackupScheduleSettings | undefined)[],
}));

vi.mock("@/app/queries", () => ({
  useAppBootstrap: () =>
    queryResult({ app_version: "0.1.0", backend_ready: true, catalog: readyCatalog }),
  useCatalogState: () => queryResult(readyCatalog),
  useInitializeCatalog: () => mutationResult(),
  useFlows: () => queryResult(state.flows),
  useLocations: () => queryResult(state.locations),
  useCatalogStats: () => queryResult({ flows: [], categories: [], last_verified_at: null }),
  useRecentRuns: () => queryResult(state.runs),
  useDriveSpace: () => queryResult(state.drives),
  useBackupSchedules: () => state.schedules,
  usePruneEligibility: () => [],
  useVerifyAllSettingsList: () => [],
  useAddFlow: () => mutationResult(),
  useRunBackup: () => mutationResult(),
}));

vi.mock("@/app/backup-operations", () => ({
  useBackupOperationEvents: () => undefined,
  useFlowsWithLiveRuns: (flows: FlowSummary[]) => flows,
  useBackupOperationStore: <T,>(
    select: (store: { activeByFlow: Record<number, BackupProgress | undefined> }) => T,
  ) => select({ activeByFlow: state.active }),
}));

vi.mock("@/features/operations/auto-backup-control", () => ({
  AutoBackupControl: () => null,
}));

vi.mock("@/features/locations/location-details-dialog", () => ({
  LocationDetailsDialog: ({ location }: { location: LocationSummary }) => (
    <div role="dialog" aria-label={`${location.name} details`} />
  ),
}));

const photos = makeLocation({ id: 1, name: "Photos", target: "/Users/me/Photos" });
const drive = makeLocation({
  id: 2,
  name: "Backup drive",
  location_type: "external_drive",
  target: "/Volumes/Backup",
});
const cloud = makeLocation({ id: 3, name: "Cloud", kind: "s3", location_type: "s3" });
const spare = makeLocation({ id: 4, name: "Spare", target: "/Users/me/Spare" });

function renderHome() {
  return render(
    <MemoryRouter>
      <HomePage />
    </MemoryRouter>,
  );
}

describe("HomePage", () => {
  afterEach(() => {
    cleanup();
    state.locations = [];
    state.flows = [];
    state.runs = [];
    state.active = {};
    state.drives = [];
    state.schedules = [];
  });

  it("puts sources on the desk and destinations on the shelf, with a card per role", () => {
    state.locations = [photos, drive, cloud, spare];
    state.flows = [
      makeFlow({ id: 1, name: "Photos to drive", source: photos, destination: drive }),
      makeFlow({ id: 2, name: "Drive to cloud", source: drive, destination: cloud }),
    ];
    renderHome();

    const desk = screen.getByRole("region", { name: /^On this/ });
    const shelf = screen.getByRole("region", { name: "Where copies go" });
    expect(within(desk).getByText("Photos")).toBeTruthy();
    // The drive is both: a destination for Photos and a source for Cloud.
    expect(within(desk).getAllByText("Backup drive").length).toBeGreaterThan(0);
    expect(within(shelf).getAllByText("Backup drive").length).toBeGreaterThan(0);
    expect(within(shelf).getByText("Cloud")).toBeTruthy();
    // A folder in no Flow waits on the desk.
    expect(within(desk).getByText("Spare")).toBeTruthy();
  });

  it("names the problem and puts a flag on a failed Flow's line", () => {
    state.locations = [photos, drive];
    state.flows = [
      makeFlow({
        id: 1,
        name: "Photos to drive",
        source: photos,
        destination: drive,
        last_run_status: "failed",
      }),
    ];
    renderHome();

    expect(screen.getByRole("button", { name: "Photos to drive: Failed. Open Flow" })).toBeTruthy();
  });

  it("opens Create Flow with the card's Location chosen from its handle", async () => {
    const user = userEvent.setup();
    state.locations = [photos, drive, spare];
    state.flows = [makeFlow({ id: 1, source: photos, destination: drive })];
    renderHome();

    await user.click(screen.getByRole("button", { name: /^Drag onto a drive to back up Spare/ }));

    const dialog = await screen.findByRole("dialog", { name: "Create Flow" });
    expect(within(dialog).getByRole("combobox", { name: "Source" })).toHaveTextContent("Spare");
  });

  it("shows the copy in progress with its count and bar", () => {
    state.locations = [photos, drive];
    state.flows = [
      makeFlow({ id: 1, name: "Photos to drive", source: photos, destination: drive }),
    ];
    state.active = {
      1: {
        operation_id: "op-1",
        flow_id: 1,
        phase: "Copying",
        files_done: 120,
        files_known: 480,
        bytes_done: 10,
        bytes_known: 40,
        total_known: true,
        percent: 25,
        current_path: null,
      },
    };
    renderHome();

    expect(screen.getByText("Copying Photos to drive")).toBeTruthy();
    expect(screen.getByText("120 of 480 files")).toBeTruthy();
    expect(screen.getByRole("progressbar", { name: "Copying Photos to drive" })).toHaveAttribute(
      "aria-valuenow",
      "25",
    );
  });

  it("shows two weeks of runs with today's count and failures", () => {
    state.locations = [photos, drive];
    state.flows = [
      makeFlow({ id: 1, name: "Photos to drive", source: photos, destination: drive }),
    ];
    const today = new Date();
    const run = (id: number, status: "complete" | "failed") => ({
      id,
      flow_id: 1,
      kind: "backup" as const,
      status,
      started_at: today.toISOString(),
      finished_at: today.toISOString(),
      host: "mac",
      files: 1,
      bytes: 1,
      summary: null,
    });
    state.runs = [run(8, "complete"), run(9, "failed")];
    renderHome();

    const rhythm = screen.getByRole("region", { name: "Runs in the last 14 days" });
    expect(within(rhythm).getByText("2 runs · 1 did not finish · 13 quiet days")).toBeTruthy();
    expect(within(rhythm).getByLabelText("Today: 2 runs, 1 did not finish")).toBeTruthy();
  });

  it("lists a folder in no Flow under Needs you and opens Create Flow for it", async () => {
    const user = userEvent.setup();
    state.locations = [photos, drive, spare];
    state.flows = [makeFlow({ id: 1, source: photos, destination: drive })];
    renderHome();

    const needs = screen.getByRole("region", { name: "Needs you" });
    expect(within(needs).getByText("Not copied anywhere · 1")).toBeTruthy();
    // Overview does not list folders in no Flow, so the hub's count leaves them out.
    expect(screen.queryByRole("link", { name: /needs? you/ })).toBeNull();
    await user.click(within(needs).getByRole("button", { name: "Pick a drive for Spare" }));

    const dialog = await screen.findByRole("dialog", { name: "Create Flow" });
    expect(within(dialog).getByRole("combobox", { name: "Source" })).toHaveTextContent("Spare");
  });

  it("shows drive space and the next backup, and says when it waits for its drive", () => {
    const away = { ...drive, reachability: "missing_drive" as const };
    state.locations = [photos, away];
    state.flows = [makeFlow({ id: 1, name: "Photos to drive", source: photos, destination: away })];
    state.drives = [
      {
        key: "/Volumes/Backup",
        name: "Backup drive",
        location_ids: [2],
        connected: false,
        total: 1000,
        free: 250,
        measured_at: "2026-12-01T10:00:00Z",
        flows: [],
      },
    ];
    const next = new Date(Date.now() + 60 * 60 * 1000).toISOString();
    state.schedules = [
      {
        flow_override: null,
        location_override: null,
        global_value: "daily 21:00",
        effective: "daily 21:00",
        effective_source: "global",
        last_attempt_at: null,
        next_due_at: next,
        present: true,
        conditions: { skip_on_battery: false, catch_up: true },
        inherited_conditions: { skip_on_battery: false, catch_up: true },
      },
    ];
    renderHome();

    const space = screen.getByRole("region", { name: "Space on backup drives" });
    expect(within(space).getByRole("meter", { name: "Backup drive: 75% used" })).toBeTruthy();
    expect(within(space).getByText(/free of .* · when last plugged in/)).toBeTruthy();
    const coming = screen.getByRole("region", { name: "Coming up" });
    expect(within(coming).getByRole("link", { name: /Photos to drive/ })).toHaveAttribute(
      "href",
      "/flows/1",
    );
    expect(within(coming).getByText("Needs its drive plugged in")).toBeTruthy();
  });
});
