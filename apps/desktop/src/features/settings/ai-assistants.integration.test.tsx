import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AiAssistantsSettings } from "@/features/settings/ai-assistants";
import type { CliInstallStatus, CliState } from "@/schemas/cli-install";
import { queryResult } from "../../../test/fixtures/query-results";
import { settingRow } from "../../../test/fixtures/setting-row";

function cliStatus(state: CliState): CliInstallStatus {
  return {
    state,
    method: "symlink",
    link_path: "/Users/me/.local/bin/nodh",
    bin_dir: "/Users/me/.local/bin",
  };
}

let status = queryResult<CliInstallStatus | undefined>(cliStatus("installed"));

vi.mock("@/app/queries", () => ({
  useCliInstallStatus: () => status,
}));

afterEach(() => {
  cleanup();
  status = queryResult<CliInstallStatus | undefined>(cliStatus("installed"));
});

function renderRows() {
  render(
    <dl>
      <AiAssistantsSettings />
    </dl>,
  );
}

describe("AiAssistantsSettings", () => {
  it("copies the Claude Code command with the full tool path", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    renderRows();

    await user.click(
      within(settingRow("Claude Code")).getByRole("button", { name: "Copy setup for Claude Code" }),
    );

    expect(writeText).toHaveBeenCalledWith("claude mcp add nodh -- /Users/me/.local/bin/nodh mcp");
    expect(within(settingRow("Claude Code")).getByText("Copied")).toBeTruthy();
  });

  it("asks for the command-line tool first when it is not installed", () => {
    status = queryResult<CliInstallStatus | undefined>(cliStatus("not_installed"));
    renderRows();

    const row = settingRow("Cursor");
    expect(within(row).getByText(/Install the command-line tool above first/)).toBeTruthy();
    expect(within(row).getByRole("button", { name: "Copy setup for Cursor" })).toBeDisabled();
  });

  it("says so when the clipboard refuses the text", async () => {
    const user = userEvent.setup();
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new Error("denied"));
    renderRows();

    await user.click(
      within(settingRow("Cursor")).getByRole("button", { name: "Copy setup for Cursor" }),
    );

    expect(within(settingRow("Cursor")).getByRole("alert")).toHaveTextContent(
      "nodh could not copy to the clipboard.",
    );
  });
});
