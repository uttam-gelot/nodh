import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  DefaultScheduleSetting,
  ScheduledBackupsSetting,
} from "@/features/settings/scheduled-backups";
import type {
  GlobalBackupSchedule,
  ScheduleJobState,
  ScheduleJobStatus,
} from "@/schemas/backup-schedule";
import { mutationResult, nativeError, queryResult } from "../../../test/fixtures/query-results";
import { settingRow } from "../../../test/fixtures/setting-row";

let status = queryResult<ScheduleJobStatus | undefined>(jobStatus("off"));
let setOn = mutationResult();
let global = queryResult<GlobalBackupSchedule | undefined>(defaultSchedule("daily:21"));
let save = mutationResult();

// A Radix Select opened inside a Radix Dialog loops focus under jsdom.
vi.mock("@/components/ui/select", async () => ({
  Select: (await import("../../../test/fixtures/native-select")).NativeSelect,
}));

vi.mock("@/app/queries", () => ({
  useScheduleJobStatus: () => status,
  useSetScheduleJobOn: () => setOn,
  useGlobalBackupSchedule: () => global,
  useSaveBackupSchedule: () => save,
}));

function defaultSchedule(value: string | null): GlobalBackupSchedule {
  return { value, conditions: { skip_on_battery: true, catch_up: true } };
}

function jobStatus(state: ScheduleJobState): ScheduleJobStatus {
  return { state };
}

afterEach(() => {
  cleanup();
  status = queryResult<ScheduleJobStatus | undefined>(jobStatus("off"));
  setOn = mutationResult();
  global = queryResult<GlobalBackupSchedule | undefined>(defaultSchedule("daily:21"));
  save = mutationResult();
});

function row() {
  render(
    <dl>
      <ScheduledBackupsSetting />
    </dl>,
  );
  return settingRow("Scheduled backups");
}

describe("ScheduledBackupsSetting", () => {
  it("turns the hourly job on when it is off", async () => {
    const user = userEvent.setup();
    const r = row();

    expect(within(r).getByText(/nothing runs them/)).toBeTruthy();
    await user.click(within(r).getByRole("button", { name: "Turn on" }));
    expect(setOn.mutate).toHaveBeenCalledWith(true);
  });

  it("turns the hourly job off when it is on", async () => {
    status = queryResult<ScheduleJobStatus | undefined>(jobStatus("on"));
    const user = userEvent.setup();
    const r = row();

    expect(within(r).getByText(/also when this app is closed/)).toBeTruthy();
    await user.click(within(r).getByRole("button", { name: "Turn off" }));
    expect(setOn.mutate).toHaveBeenCalledWith(false);
  });

  it("offers no action where the job is not available", () => {
    status = queryResult<ScheduleJobStatus | undefined>(jobStatus("unavailable"));
    const r = row();

    expect(within(r).getByText(/Not available in this build/)).toBeTruthy();
    expect(within(r).queryByRole("button")).toBeNull();
  });

  it("shows the native error when the job cannot be added", () => {
    setOn = mutationResult({
      isError: true,
      error: nativeError("nodh could not turn on scheduled backups. launchctl failed."),
    });
    row();

    expect(screen.getByRole("alert").textContent).toContain(
      "nodh could not turn on scheduled backups.",
    );
  });
});

describe("DefaultScheduleSetting", () => {
  function defaultRow() {
    render(
      <dl>
        <DefaultScheduleSetting />
      </dl>,
    );
    return settingRow("Default schedule");
  }

  it("saves a new default with its conditions", async () => {
    const user = userEvent.setup();
    const r = defaultRow();

    expect(within(r).getByText("Waits for power on battery.")).toBeTruthy();
    await user.click(within(r).getByRole("button", { name: "Change" }));
    const dialog = screen.getByRole("dialog", { name: "Default schedule" });
    const kind = within(dialog).getByRole("combobox", { name: "Back up" });
    expect(within(kind).queryByRole("option", { name: "Use the default" })).toBeNull();

    await user.selectOptions(kind, "When the drive connects");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));

    expect(save.mutate).toHaveBeenCalledWith(
      {
        scope: "global",
        id: null,
        value: "connect:24",
        conditions: { skip_on_battery: true, catch_up: true },
      },
      expect.anything(),
    );
  });

  it("says Manually when no default is set", () => {
    global = queryResult<GlobalBackupSchedule | undefined>(defaultSchedule(null));
    const r = defaultRow();

    expect(within(r).getByText("Manually")).toBeTruthy();
  });
});
