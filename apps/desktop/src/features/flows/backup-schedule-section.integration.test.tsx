import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { BackupScheduleSection } from "@/features/flows/backup-schedule-section";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type {
  BackupScheduleSettings,
  ScheduleJobState,
  ScheduleJobStatus,
} from "@/schemas/backup-schedule";
import { mutationResult, queryResult } from "../../../test/fixtures/query-results";

const CONDITIONS = { skip_on_battery: false, catch_up: true };

let settings = queryResult<BackupScheduleSettings | undefined>(scheduleSettings());
let job = queryResult<ScheduleJobStatus | undefined>({ state: "on" });
let saveSchedule = mutationResult();
let unsetSchedule = mutationResult();

vi.mock("@/components/ui/select", async () => ({
  Select: (await import("../../../test/fixtures/native-select")).NativeSelect,
}));

vi.mock("@/app/queries", () => ({
  useBackupScheduleSettings: () => settings,
  useScheduleJobStatus: () => job,
  useSaveBackupSchedule: () => saveSchedule,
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
    conditions: CONDITIONS,
    inherited_conditions: CONDITIONS,
    ...overrides,
  };
}

function useSettings(overrides: Partial<BackupScheduleSettings>) {
  settings = queryResult<BackupScheduleSettings | undefined>(scheduleSettings(overrides));
}

function jobState(state: ScheduleJobState) {
  job = queryResult<ScheduleJobStatus | undefined>({ state });
}

const flow = { id: 7, name: "Photos" } as FlowSummary;

function renderSection() {
  render(
    <MemoryRouter>
      <BackupScheduleSection flow={flow} />
    </MemoryRouter>,
  );
}

async function openDialog(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "Change schedule" }));
  return screen.getByRole("dialog", { name: "Backup schedule" });
}

async function pickKind(user: ReturnType<typeof userEvent.setup>, name: string) {
  await user.selectOptions(screen.getByRole("combobox", { name: "Back up" }), name);
}

afterEach(() => {
  cleanup();
  useSettings({});
  jobState("on");
  saveSchedule = mutationResult();
  unsetSchedule = mutationResult();
});

describe("BackupScheduleSection", () => {
  it("summarizes the schedule, where it comes from, and its conditions", () => {
    useSettings({
      flow_override: "daily:21",
      effective: "daily:21",
      effective_source: "flow",
      next_due_at: "2999-01-01T21:00:00Z",
      conditions: { skip_on_battery: true, catch_up: false },
    });
    renderSection();

    expect(screen.getByText(/^Every day at/)).toBeTruthy();
    expect(screen.getByText("Set for this Flow")).toBeTruthy();
    expect(screen.getByText("Never")).toBeTruthy();
    expect(
      screen.getByText("Waits for power on battery. A missed time waits for the next one."),
    ).toBeTruthy();
  });

  it("says a due schedule waits for its drive", () => {
    useSettings({
      flow_override: "every:6",
      effective: "every:6",
      effective_source: "flow",
      next_due_at: "2000-01-01T00:00:00Z",
      present: false,
    });
    renderSection();

    expect(screen.getByText(/Waiting for the source and the backup drive/)).toBeTruthy();
  });

  it("links to Settings while scheduled backups are off", () => {
    jobState("off");
    useSettings({ global_value: "daily:21", effective: "daily:21", effective_source: "global" });
    renderSection();

    expect(screen.getByText("Default from Settings")).toBeTruthy();
    const note = screen.getByRole("note");
    expect(note).toHaveTextContent(/Scheduled backups are off/);
    expect(within(note).getByRole("link", { name: "Settings › Backups" })).toBeTruthy();
  });

  it("saves a weekly schedule with its conditions", async () => {
    const user = userEvent.setup();
    renderSection();
    const dialog = await openDialog(user);

    expect(within(dialog).getByRole("combobox", { name: "Back up" })).toHaveTextContent(
      "Use the default",
    );
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();

    await pickKind(user, "On chosen days");
    await user.click(within(dialog).getByRole("button", { name: "Weekends" }));
    await user.click(within(dialog).getByRole("button", { name: "Saturday" }));
    await user.click(within(dialog).getByRole("button", { name: "Monday" }));
    await user.click(
      within(dialog).getByRole("checkbox", { name: /Wait until the computer is plugged in/ }),
    );
    await user.click(within(dialog).getByRole("button", { name: "Save" }));

    expect(saveSchedule.mutate).toHaveBeenCalledWith(
      {
        scope: "flow",
        id: 7,
        value: "weekly:mon,sun:21",
        conditions: { skip_on_battery: true, catch_up: true },
      },
      expect.anything(),
    );
  });

  it("cannot save a weekly schedule with no days", async () => {
    const user = userEvent.setup();
    useSettings({
      flow_override: "weekly:sat:9",
      effective: "weekly:sat:9",
      effective_source: "flow",
    });
    renderSection();
    const dialog = await openDialog(user);

    await user.click(within(dialog).getByRole("button", { name: "Saturday" }));
    expect(within(dialog).getByText("Pick at least one day.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("shows the default it falls back to, and clears the Flow's own schedule", async () => {
    const user = userEvent.setup();
    useSettings({
      flow_override: "connect:24",
      global_value: "daily:3",
      effective: "connect:24",
      effective_source: "flow",
    });
    renderSection();
    const dialog = await openDialog(user);

    await pickKind(user, "Use the default");
    expect(within(dialog).getByText(/Every day at .*, from Settings\./)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Save" }));

    expect(unsetSchedule.mutate).toHaveBeenCalledWith({ scope: "flow", id: 7 }, expect.anything());
    expect(saveSchedule.mutate).not.toHaveBeenCalled();
  });

  it("shows the next start times for an interval", async () => {
    const user = userEvent.setup();
    useSettings({ flow_override: "every:6", effective: "every:6", effective_source: "flow" });
    renderSection();
    const dialog = await openDialog(user);

    expect(within(dialog).getByText("Next backups, about")).toBeTruthy();
    expect(within(dialog).getAllByRole("listitem")).toHaveLength(3);
    expect(within(dialog).queryByRole("checkbox", { name: /Catch up/ })).toBeNull();
  });
});
