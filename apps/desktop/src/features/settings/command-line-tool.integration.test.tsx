import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { CommandLineToolSetting } from "@/features/settings/command-line-tool";
import type { CliInstallStatus, CliState } from "@/schemas/cli-install";
import { mutationResult, nativeError, queryResult } from "../../../test/fixtures/query-results";
import { settingRow } from "../../../test/fixtures/setting-row";

let status = queryResult<CliInstallStatus | undefined>(cliStatus("not_installed"));
let setInstalled = mutationResult();

vi.mock("@/app/queries", () => ({
  useCliInstallStatus: () => status,
  useSetCliInstalled: () => setInstalled,
}));

function cliStatus(state: CliState): CliInstallStatus {
  return {
    state,
    method: "symlink",
    link_path: "/Users/me/.local/bin/nodh",
    bin_dir: "/Users/me/.local/bin",
  };
}

afterEach(() => {
  cleanup();
  status = queryResult<CliInstallStatus | undefined>(cliStatus("not_installed"));
  setInstalled = mutationResult();
});

function row() {
  render(
    <dl>
      <CommandLineToolSetting />
    </dl>,
  );
  return settingRow("Command-line tool");
}

describe("CommandLineToolSetting", () => {
  it("installs the tool when it is not linked", async () => {
    const user = userEvent.setup();
    const r = row();

    expect(within(r).getByText(/Links the nodh tool from this app/)).toBeTruthy();
    await user.click(within(r).getByRole("button", { name: "Install" }));
    expect(setInstalled.mutate).toHaveBeenCalledWith(true);
  });

  it("removes the link when it is installed", async () => {
    status = queryResult<CliInstallStatus | undefined>(cliStatus("installed"));
    const user = userEvent.setup();
    const r = row();

    expect(within(r).getByText(/Linked at \/Users\/me\/\.local\/bin\/nodh/)).toBeTruthy();
    await user.click(within(r).getByRole("button", { name: "Remove" }));
    expect(setInstalled.mutate).toHaveBeenCalledWith(false);
  });

  it("offers no action when another file is at the link path", () => {
    status = queryResult<CliInstallStatus | undefined>(cliStatus("conflict"));
    const r = row();

    expect(within(r).getByText(/A different file is at/)).toBeTruthy();
    expect(within(r).queryByRole("button")).toBeNull();
  });

  it("offers no action in a build without the tool", () => {
    status = queryResult<CliInstallStatus | undefined>(cliStatus("unavailable"));
    const r = row();

    expect(within(r).getByText(/cannot link the command-line tool/)).toBeTruthy();
    expect(within(r).queryByRole("button")).toBeNull();
  });

  it("describes adding the app folder to PATH on Windows", () => {
    status = queryResult<CliInstallStatus | undefined>({
      state: "not_installed",
      method: "user_path",
      link_path: "C:\\Users\\me\\AppData\\Local\\Nodh\\nodh.exe",
      bin_dir: "C:\\Users\\me\\AppData\\Local\\Nodh",
    });
    const r = row();

    expect(
      within(r).getByText(/Adds C:\\Users\\me\\AppData\\Local\\Nodh, which holds the nodh tool/),
    ).toBeTruthy();
    expect(within(r).getByRole("button", { name: "Install" })).toBeTruthy();
  });

  it("shows the native message when the install fails", () => {
    setInstalled = mutationResult({
      isError: true,
      error: nativeError("nodh could not make the link. The disk is full."),
    });
    row();

    expect(screen.getByRole("alert")).toHaveTextContent(
      "nodh could not make the link. The disk is full.",
    );
  });

  it("disables the button while a change runs", () => {
    setInstalled = mutationResult({ isPending: true });
    const r = row();

    expect(within(r).getByRole("button", { name: "Install" })).toBeDisabled();
  });
});
