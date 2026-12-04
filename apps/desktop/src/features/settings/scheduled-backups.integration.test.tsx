import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ScheduledBackupsSetting } from "@/features/settings/scheduled-backups";
import type { ScheduleJobState, ScheduleJobStatus } from "@/schemas/backup-schedule";
import { mutationResult, nativeError, queryResult } from "../../../test/fixtures/query-results";
import { settingRow } from "../../../test/fixtures/setting-row";

let status = queryResult<ScheduleJobStatus | undefined>(jobStatus("off"));
let setOn = mutationResult();

vi.mock("@/app/queries", () => ({
  useScheduleJobStatus: () => status,
  useSetScheduleJobOn: () => setOn,
}));

function jobStatus(state: ScheduleJobState): ScheduleJobStatus {
  return { state };
}

afterEach(() => {
  cleanup();
  status = queryResult<ScheduleJobStatus | undefined>(jobStatus("off"));
  setOn = mutationResult();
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
