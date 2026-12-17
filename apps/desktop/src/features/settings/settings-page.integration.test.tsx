import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { SettingsPage } from "@/features/settings/settings-page";
import type { S3KeySet } from "@/schemas/s3-keys";
import { settingRow } from "../../../test/fixtures/setting-row";

const setPruneDays = vi.fn();
const unsetPruneDays = vi.fn();
let globalPruneDays: number | null = null;
const setStopBehavior = vi.fn();
const unsetStopBehavior = vi.fn();
const globalStopBehavior: string | null = null;
let keySets: S3KeySet[] = [];
const setGlobalExcludes = vi.fn();
let globalExcludes: string[] = [];

function keySet(overrides: Partial<S3KeySet> = {}): S3KeySet {
  return {
    prefix: "NODH_S3_ARCHIVE",
    location_ids: [1],
    location_names: ["Archive"],
    source: "file",
    masked_id: "AKIA…7Q2X",
    problem: null,
    ...overrides,
  };
}

vi.mock("@/app/queries", () => ({
  useAppBootstrap: () => ({
    data: { app_version: "1.2.3" },
    isSuccess: true,
    isError: false,
  }),
  useGlobalExcludes: () => ({
    data: globalExcludes,
    isPending: false,
    isError: false,
  }),
  useSetGlobalExcludes: () => ({
    mutateAsync: setGlobalExcludes,
    isPending: false,
    isError: false,
  }),
  useGlobalPruneDays: () => ({
    data: globalPruneDays,
    isPending: false,
  }),
  useS3Keys: () => ({ data: keySets, isPending: false, isError: false }),
  useReplaceS3Keys: () => ({
    data: undefined,
    isPending: false,
    isSuccess: false,
    isError: false,
    mutate: vi.fn(),
    reset: vi.fn(),
  }),
  useSetPruneDays: () => ({
    mutateAsync: setPruneDays,
    isPending: false,
  }),
  useUnsetPruneDays: () => ({
    mutateAsync: unsetPruneDays,
    isPending: false,
  }),
  useGlobalStopBehavior: () => ({
    data: globalStopBehavior,
    isPending: false,
  }),
  useSetStopBehavior: () => ({
    mutateAsync: setStopBehavior,
    isPending: false,
  }),
  useUnsetStopBehavior: () => ({
    mutateAsync: unsetStopBehavior,
    isPending: false,
  }),
  useGlobalAdvancedBackupOverrides: () => ({
    data: {
      writers: null,
      files_cache: null,
      ignore_inode: null,
      clone_files: null,
      durability: null,
    },
    isPending: false,
  }),
  useSetAdvancedBackupSetting: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useUnsetAdvancedBackupSetting: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useCliInstallStatus: () => ({
    data: {
      state: "unavailable",
      method: "symlink",
      link_path: "/Users/me/.local/bin/nodh",
      bin_dir: "",
    },
    isPending: false,
    isError: false,
  }),
  useSetCliInstalled: () => ({ mutate: vi.fn(), isPending: false, isError: false }),
  useScheduleJobStatus: () => ({
    data: { state: "off" },
    isPending: false,
    isError: false,
  }),
  useSetScheduleJobOn: () => ({ mutate: vi.fn(), isPending: false, isError: false }),
  useGlobalBackupSchedule: () => ({
    data: { value: "daily:21", conditions: { skip_on_battery: true, catch_up: true } },
    isPending: false,
    isError: false,
  }),
  useSaveBackupSchedule: () => ({
    mutate: vi.fn(),
    reset: vi.fn(),
    isPending: false,
    error: null,
  }),
}));

afterEach(() => {
  cleanup();
  setPruneDays.mockReset();
  unsetPruneDays.mockReset();
  setStopBehavior.mockReset();
  unsetStopBehavior.mockReset();
  globalPruneDays = null;
  keySets = [];
  globalExcludes = [];
  setGlobalExcludes.mockReset();
  window.localStorage.clear();
});

function renderPage(state?: unknown) {
  return render(
    <MemoryRouter initialEntries={[{ pathname: "/settings", state }]}>
      <SettingsPage />
    </MemoryRouter>,
  );
}

describe("SettingsPage", () => {
  it("opens on the General tab with the theme and the app version", () => {
    renderPage();

    expect(screen.getByRole("heading", { name: "General" })).toBeTruthy();
    expect(screen.getByRole("combobox", { name: "Theme" })).toHaveTextContent("Match system");
    expect(within(settingRow("Version")).getByText("nodh 1.2.3")).toBeTruthy();
  });

  it("switches to the Backups tab and sets the global prune_days default", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Backups" }));
    expect(screen.getByText(/asks for a number of days each time/)).toBeTruthy();

    const row = settingRow("Clean up old deleted files");
    await user.click(within(row).getByRole("button", { name: "Set" }));
    const input = within(row).getByLabelText("Clean up old deleted files");
    await user.clear(input);
    await user.type(input, "45{Enter}");

    expect(setPruneDays).toHaveBeenCalledWith({ scope: "global", id: null, days: 45 });
  });

  it("shows the current global default with an edit and clear action once set", async () => {
    globalPruneDays = 21;
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Backups" }));
    const row = settingRow("Clean up old deleted files");
    expect(within(row).getByText("21 days")).toBeTruthy();
    expect(within(row).getByText("Set here")).toBeTruthy();

    await user.click(within(row).getByRole("button", { name: "Reset" }));
    expect(unsetPruneDays).toHaveBeenCalledWith({ scope: "global", id: null });
  });

  it("saves the global exclude list as soon as a pattern is added or removed", async () => {
    globalExcludes = ["*.tmp"];
    setGlobalExcludes.mockResolvedValue(undefined);
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Backups" }));
    await user.type(screen.getByLabelText("Add a pattern"), "  node_modules/**  ");
    await user.click(screen.getByRole("button", { name: "Add" }));
    expect(setGlobalExcludes).toHaveBeenLastCalledWith(["*.tmp", "node_modules/**"]);

    await user.click(screen.getByRole("button", { name: "Remove *.tmp" }));
    expect(setGlobalExcludes).toHaveBeenLastCalledWith([]);
  });

  it("blocks a pattern that is already in the global list", async () => {
    globalExcludes = ["*.tmp"];
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Backups" }));
    await user.type(screen.getByLabelText("Add a pattern"), "*.tmp");

    expect(screen.getByRole("alert")).toHaveTextContent('"*.tmp" is already in the list.');
    expect(screen.getByRole("button", { name: "Add" })).toBeDisabled();
  });

  it("lists a set of S3 keys once, with every Location that uses it", async () => {
    keySets = [keySet({ location_ids: [1, 2], location_names: ["Archive", "Cold Archive"] })];
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "S3 keys" }));

    const row = settingRow("AKIA…7Q2X");
    expect(row).toHaveTextContent("Used by Archive, Cold Archive");
    expect(row).toHaveTextContent("Saved on this computer.");
    expect(within(row).getByRole("button", { name: "Replace keys" })).toBeTruthy();
  });

  it("does not offer to replace keys that come from environment variables", async () => {
    keySets = [keySet({ source: "environment" })];
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "S3 keys" }));

    expect(screen.getByText(/NODH_S3_ARCHIVE_\*/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Replace keys" })).toBeNull();
  });

  it("offers to add keys that are missing", async () => {
    keySets = [keySet({ source: "missing", masked_id: null })];
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "S3 keys" }));

    expect(
      within(settingRow("No keys found")).getByRole("button", { name: "Add keys" }),
    ).toBeTruthy();
  });

  it("shows an empty state when no S3 Location exists", async () => {
    keySets = [];
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "S3 keys" }));

    expect(screen.getByText("No S3 keys yet")).toBeTruthy();
    expect(screen.getByRole("link", { name: "Go to Locations" })).toBeTruthy();
  });

  it("puts the command-line tool and the AI assistants on the Advanced tab", async () => {
    const user = userEvent.setup();
    renderPage();

    expect(screen.queryByText("Command-line tool", { selector: "dt" })).toBeNull();
    await user.click(screen.getByRole("tab", { name: "Advanced" }));

    expect(settingRow("Command-line tool")).toBeTruthy();
    expect(
      within(settingRow("Claude Desktop")).getByRole("button", {
        name: "Copy setup for Claude Desktop",
      }),
    ).toBeDisabled();
  });
  it("says first on the Backups tab that a Location or a Flow can change each default", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("tab", { name: "Backups" }));

    const note = screen.getByRole("note");
    expect(note).toHaveTextContent("These settings are the defaults for every Flow.");
    expect(within(note).getByRole("link", { name: "Locations" })).toHaveAttribute(
      "href",
      "/locations",
    );
  });

  it("opens the tab a link names", () => {
    renderPage({ tab: "backups" });

    expect(screen.getByRole("tab", { name: "Backups" })).toHaveAttribute("aria-selected", "true");
  });

  it("shows the default schedule on the Backups tab", () => {
    renderPage({ tab: "backups" });

    const row = settingRow("Default schedule");
    expect(within(row).getByText(/^Every day at/)).toBeTruthy();
    expect(within(row).getByText("Waits for power on battery.")).toBeTruthy();
    expect(within(row).getByRole("button", { name: "Change" })).toBeEnabled();
  });
});
