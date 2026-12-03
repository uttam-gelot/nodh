import { afterEach, describe, expect, it, vi } from "vitest";

import { getCliInstallStatus, installCli, uninstallCli } from "@/app/api";
import { TauriCommandError, ValidationError } from "@/lib/errors";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

const installed = {
  state: "installed",
  method: "symlink",
  link_path: "/Users/me/.local/bin/nodh",
  bin_dir: "/Users/me/.local/bin",
};

afterEach(() => invokeMock.mockReset());

describe("command-line tool api", () => {
  it.each([
    ["get_cli_install_status", getCliInstallStatus],
    ["install_cli", installCli],
    ["uninstall_cli", uninstallCli],
  ] as const)("%s returns the validated status", async (command, call) => {
    invokeMock.mockResolvedValueOnce(installed);

    await expect(call()).resolves.toEqual(installed);
    expect(invokeMock).toHaveBeenCalledWith(command, undefined);
  });

  it("rejects a payload with an unknown state", async () => {
    invokeMock.mockResolvedValueOnce({ ...installed, state: "linked" });

    await expect(getCliInstallStatus()).rejects.toBeInstanceOf(ValidationError);
  });

  it("passes a native refusal through as a typed error", async () => {
    invokeMock.mockRejectedValueOnce({
      code: "catalog",
      message: { message: "A different file is at /Users/me/.local/bin/nodh.", details: null },
    });

    await expect(installCli()).rejects.toBeInstanceOf(TauriCommandError);
  });
});
