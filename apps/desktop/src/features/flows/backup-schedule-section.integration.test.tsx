import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { BackupScheduleSection } from "@/features/flows/backup-schedule-section";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type {
  BackupScheduleSettings,
  ScheduleJobState,
  ScheduleJobStatus,
} from "@/schemas/backup-schedule";
import { mutationResult, queryResult } from "../../../test/fixtures/query-results";

let settings = queryResult<BackupScheduleSettings | undefined>(scheduleSettings());
let job = queryResult<ScheduleJobStatus | undefined>({ state: "on" });
let setSchedule = mutationResult();
let unsetSchedule = mutationResult();

vi.mock("@/app/queries", () => ({
  useBackupScheduleSettings: () => settings,
  useScheduleJobStatus: () => job,
  useSetBackupSchedule: () => setSchedule,
  useUnsetBackupSchedule: () => unsetSchedule,
}));

function scheduleSettings(overrides: Partial<BackupScheduleSettings> = {}): BackupScheduleSettings {
  return {
    flow_override: null,
    location_override: null,
    global_value: null,
    effective: null,
    effective_source: "default",
    last_attempt_at: null,
    next_due_at: null,
    present: true,
    ...overrides,
  };
}

function jobState(state: ScheduleJobState) {
  job = queryResult<ScheduleJobStatus | undefined>({ state });
}

const flow = { id: 7, name: "Photos" } as FlowSummary;

afterEach(() => {
  cleanup();
  settings = queryResult<BackupScheduleSettings | undefined>(scheduleSettings());
  jobState("on");
  setSchedule = mutationResult();
  unsetSchedule = mutationResult();
});

describe("BackupScheduleSection", () => {
  it("starts off, and shows the fields only for the chosen kind", async () => {
    const user = userEvent.setup();
    render(<BackupScheduleSection flow={flow} />);

    expect(screen.getByRole("radio", { name: "Off" })).toHaveAttribute("data-state", "on");
    expect(screen.getByText(/Not set anywhere, so it is off\./)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Save schedule" })).toBeNull();

    await user.click(screen.getByRole("radio", { name: "Daily" }));
    expect(screen.getByLabelText("At")).toBeTruthy();
    expect(screen.queryByRole("toolbar", { name: "On" })).toBeNull();

    await user.click(screen.getByRole("radio", { name: "Weekly" }));
    expect(screen.getByRole("toolbar", { name: "On" })).toBeTruthy();
    expect(screen.getByLabelText("At")).toBeTruthy();
  });

  it("saves a weekly schedule as nodh text, keeping the hour picked for daily", async () => {
    const user = userEvent.setup();
    render(<BackupScheduleSection flow={flow} />);

    await user.click(screen.getByRole("radio", { name: "Weekly" }));
    await user.click(screen.getByRole("button", { name: "Weekends" }));
    await user.click(screen.getByRole("button", { name: "Saturday" }));
    await user.click(screen.getByRole("button", { name: "Monday" }));
    expect(screen.getByText(/On Monday, Sunday at/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Save schedule" }));
    expect(setSchedule.mutate).toHaveBeenCalledWith({
      scope: "flow",
      id: 7,
      value: "weekly:mon,sun:21",
    });
  });

  it("cannot save a weekly schedule with no days", async () => {
    const user = userEvent.setup();
    settings = queryResult<BackupScheduleSettings | undefined>(
      scheduleSettings({
        flow_override: "weekly:sat:9",
        effective: "weekly:sat:9",
        effective_source: "flow",
      }),
    );
    render(<BackupScheduleSection flow={flow} />);

    await user.click(screen.getByRole("button", { name: "Saturday" }));
    expect(screen.getByText("Pick at least one day.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save schedule" })).toBeDisabled();

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("button", { name: "Save schedule" })).toBeNull();
  });

  it("shows when the saved schedule runs and that it waits for its drive", () => {
    settings = queryResult<BackupScheduleSettings | undefined>(
      scheduleSettings({
        flow_override: "every:6",
        effective: "every:6",
        effective_source: "flow",
        next_due_at: "2000-01-01T00:00:00Z",
        present: false,
      }),
    );
    render(<BackupScheduleSection flow={flow} />);

    expect(screen.getByRole("radio", { name: "Every few hours" })).toHaveAttribute(
      "data-state",
      "on",
    );
    expect(screen.getByText(/Every 6 hours, counted from the start/)).toBeTruthy();
    expect(screen.getByText(/Last backup: never\./)).toBeTruthy();
    expect(screen.getByText(/runs when the source and the backup drive/)).toBeTruthy();
    expect(screen.queryByText(/Scheduled backups are off in Settings/)).toBeNull();
  });

  it("says nothing runs the schedule while scheduled backups are off in Settings", () => {
    jobState("off");
    settings = queryResult<BackupScheduleSettings | undefined>(
      scheduleSettings({
        global_value: "daily:21",
        effective: "daily:21",
        effective_source: "global",
        next_due_at: "2999-01-01T21:00:00Z",
      }),
    );
    render(<BackupScheduleSection flow={flow} />);

    expect(screen.getByText(/From the global default in Settings\./)).toBeTruthy();
    expect(screen.getByText(/Scheduled backups are off in Settings/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Use the default" })).toBeNull();
  });

  it("clears the Flow's own schedule to use the default", async () => {
    const user = userEvent.setup();
    settings = queryResult<BackupScheduleSettings | undefined>(
      scheduleSettings({
        flow_override: "connect:24",
        global_value: "daily:3",
        effective: "connect:24",
        effective_source: "flow",
      }),
    );
    render(<BackupScheduleSection flow={flow} />);

    expect(screen.getByText(/When the backup drive connects/)).toBeTruthy();
    expect(screen.getByText(/Every day at/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Use the default" }));
    expect(unsetSchedule.mutate).toHaveBeenCalledWith({ scope: "flow", id: 7 });
  });
});
