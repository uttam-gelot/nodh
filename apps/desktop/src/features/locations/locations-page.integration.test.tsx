import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { LocationsPage } from "@/features/locations/locations-page";
import { settingRow } from "../../../test/fixtures/setting-row";
import { nameCheckFailed, nameCheckOk, nativeError } from "../../../test/fixtures/query-results";

const forgetLocation = vi.hoisted(() => vi.fn());
const probeLocation = vi.hoisted(() => vi.fn());
const updateLocation = vi.hoisted(() => vi.fn());
const setDeleteDays = vi.hoisted(() => vi.fn());
const deleteDays = vi.hoisted(() => ({ current: null as number | null }));
type NameCheckState = { current: (name: string) => unknown };
type UpdateState = { isError: boolean; error: unknown };
const nameCheck = vi.hoisted((): NameCheckState => ({ current: () => ({}) }));
const updateState = vi.hoisted((): UpdateState => ({ isError: false, error: null }));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

const locations = [
  {
    id: 1,
    name: "Documents",
    kind: "local" as const,
    location_type: "external_drive" as const,
    target: "/Volumes/Documents",
    reachability: "reachable" as const,
    in_use: true,
    capability_summary: "Full metadata fidelity",
    capability_report: ["APFS: full metadata fidelity."],
    probed_at: "2026-08-22T10:00:00Z",
    credential_env: null,
  },
  {
    id: 2,
    name: "Archive",
    kind: "s3" as const,
    location_type: "s3" as const,
    target: "s3://archive",
    reachability: "not_reachable" as const,
    in_use: false,
    capability_summary: "Metadata stored in index",
    capability_report: ["Restore requires the backup index."],
    probed_at: null,
    credential_env: "NODH_S3_ARCHIVE",
  },
];

vi.mock("@/app/queries", () => ({
  useGlobalExcludes: () => ({ data: ["*.log"], isPending: false, error: null }),
  useSkippedGlobalExcludes: () => ({ data: [], isPending: false, error: null }),
  useSetSkippedGlobalExcludes: () => ({
    mutate: vi.fn(),
    isPending: false,
    error: null,
  }),
  useCatalogStats: () => ({ data: undefined, isPending: true }),
  useFlows: () => ({ data: [], isPending: false }),
  useDriveSpace: () => ({
    data: [
      {
        key: "/Volumes/Documents",
        name: "Documents",
        location_ids: [1],
        connected: false,
        total: 1000 * 1024 ** 3,
        free: 400 * 1024 ** 3,
        measured_at: "2026-08-20T10:00:00Z",
        flows: [],
      },
    ],
    isPending: false,
    isSuccess: true,
    isError: false,
  }),
  useLocations: () => ({
    data: locations,
    isPending: false,
    isSuccess: true,
    isError: false,
    refetch: vi.fn(),
  }),
  usePreviewLocalLocation: () => ({
    data: undefined,
    isPending: false,
    isError: false,
    reset: vi.fn(),
    mutate: vi.fn(),
  }),
  useAddLocalLocation: () => ({
    isPending: false,
    isError: false,
    reset: vi.fn(),
    mutate: vi.fn(),
  }),
  usePreviewS3Location: () => ({
    data: undefined,
    isPending: false,
    isError: false,
    reset: vi.fn(),
    mutate: vi.fn(),
  }),
  useAddS3Location: () => ({
    isPending: false,
    isError: false,
    reset: vi.fn(),
    mutate: vi.fn(),
  }),
  useAutoBackupPreview: () => ({
    data: {
      targets: [],
      skipped: [],
      mounted_devices: 0,
      runnable_flows: 0,
    },
    isPending: false,
    isError: false,
    isFetching: false,
    error: null,
    refetch: vi.fn(),
  }),
  useRunAutoBackup: () => ({
    isPending: false,
    data: undefined,
    mutateAsync: vi.fn(),
  }),
  useRequestStopOperation: () => ({
    isPending: false,
    mutateAsync: vi.fn(),
  }),
  useLocationDeleteSourceDays: () => ({
    data: deleteDays.current,
    isPending: false,
  }),
  useForgetLocation: () => ({ mutateAsync: forgetLocation, isPending: false }),
  useProbeLocation: () => ({
    mutate: probeLocation,
    isPending: false,
    isError: false,
    error: null,
  }),
  useSetDeleteSourceDays: () => ({
    mutateAsync: setDeleteDays,
    isPending: false,
  }),
  useUnsetDeleteSourceDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useLocationPruneDays: () => ({
    data: null,
    isPending: false,
  }),
  useSetPruneDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useUnsetPruneDays: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useLocationStopBehavior: () => ({
    data: null,
    isPending: false,
  }),
  useSetStopBehavior: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useUnsetStopBehavior: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useLocationAdvancedBackupOverrides: () => ({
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
  useNameCheck: (_kind: string, name: string) => nameCheck.current(name),
  useUpdateLocation: () => ({
    mutate: updateLocation,
    isPending: false,
    isError: updateState.isError,
    error: updateState.error,
  }),
}));

beforeEach(() => {
  nameCheck.current = () => nameCheckOk();
  updateState.isError = false;
  updateState.error = null;
  deleteDays.current = null;
  setDeleteDays.mockReset();
});

afterEach(() => cleanup());

function renderPage() {
  return render(
    <MemoryRouter>
      <LocationsPage />
    </MemoryRouter>,
  );
}

describe("LocationsPage", () => {
  it("renders saved locations and opens the selected inspector", async () => {
    const user = userEvent.setup();
    renderPage();

    expect(screen.getByRole("heading", { name: "Locations" })).toBeTruthy();
    expect(screen.getByText("Documents")).toBeTruthy();
    expect(screen.getByText("External drive")).toBeTruthy();
    expect(screen.getByText("s3://archive")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Back Up Plugged-In Drives" })).toBeTruthy();

    await user.click(screen.getByText("Documents"));

    expect(screen.getByRole("heading", { name: "Documents" })).toBeTruthy();
    expect(screen.getByText("Capabilities")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Forget Location" })).toBeDisabled();
    expect(screen.getByText("A Flow uses this Location. Forget that Flow first.")).toBeTruthy();
  });

  it("shows the last saved space on an external drive card, and none on S3", () => {
    renderPage();

    const drive = screen.getByRole("button", { name: /Documents/ });
    expect(drive).toHaveTextContent(/Free when last seen 400 GB of 1,?000 GB/);
    expect(screen.getByRole("button", { name: /Archive/ })).not.toHaveTextContent("Free");
  });

  it("enables Forget Location once it is not referenced by any Flow", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByText("Archive"));

    expect(screen.getByRole("heading", { name: "Archive" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Forget Location" })).toBeEnabled();
    expect(screen.queryByText("A Flow uses this Location. Forget that Flow first.")).toBeNull();
  });

  it("forgets an unused Location after confirmation and re-probes on request", async () => {
    const user = userEvent.setup();
    forgetLocation.mockResolvedValue(undefined);
    renderPage();

    await user.click(screen.getByText("Archive"));
    await user.click(screen.getByRole("button", { name: "Check Again" }));
    expect(probeLocation).toHaveBeenCalledWith(2);

    await user.click(screen.getByRole("button", { name: "Forget Location" }));
    expect(forgetLocation).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Forget Location" }));
    expect(forgetLocation).toHaveBeenCalledWith(2);
  });

  it("shows a visible reason when no plugged-in Flow is ready to auto-backup", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Back Up Plugged-In Drives" }));

    const dialog = screen.getByRole("dialog", { name: "Back Up Plugged-In Drives" });
    expect(within(dialog).getByText("No plugged-in Flow is ready.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Start Backup" })).toBeDisabled();
  });

  it("filters locations by search text", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.type(screen.getByRole("searchbox", { name: "Search Locations" }), "archive");

    expect(screen.queryByText("Documents")).toBeNull();
    expect(screen.getByText("Archive")).toBeTruthy();
  });

  it("opens filters as a compact menu", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Location filters" }));

    expect(screen.getByRole("menu", { name: "Location filters" })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Kind" })).toBeTruthy();
    expect(screen.getAllByRole("menuitemcheckbox")).toHaveLength(6);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows Locations of every checked kind", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Location filters" }));
    await user.click(screen.getByRole("menuitemcheckbox", { name: "External drive" }));
    await user.click(screen.getByRole("menuitemcheckbox", { name: "S3" }));
    await user.keyboard("{Escape}");

    expect(screen.getAllByRole("listitem")).toHaveLength(2);
  });

  it("opens the add Location dialog with save disabled until probing succeeds", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Add Location" }));

    expect(screen.getByRole("dialog", { name: "Add Location" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save Location" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Browse" })).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "Folder or drive" })).not.toHaveAttribute(
      "readonly",
    );
    expect(screen.getByRole("radio", { name: /S3-compatible/ })).toBeTruthy();
  });

  it("names the variables of the typed credential prefix and the file they go in", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Add Location" }));
    await user.click(screen.getByRole("radio", { name: /S3-compatible/ }));
    await user.type(screen.getByRole("textbox", { name: "Credential prefix" }), "MY_KEYS");

    expect(screen.getByText(/MY_KEYS_SECRET_ACCESS_KEY.*credentials\.env/)).toBeTruthy();
  });

  it("shows a taken name under the name field and keeps Save Location disabled", async () => {
    const user = userEvent.setup();
    nameCheck.current = (name) =>
      name === "Documents"
        ? nameCheckFailed(
            'Another Location is already called "Documents". Choose a different name.',
          )
        : nameCheckOk();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Add Location" }));
    await user.type(screen.getByRole("textbox", { name: "Location name" }), "Documents");

    expect(
      await screen.findByText(
        'Another Location is already called "Documents". Choose a different name.',
      ),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save Location" })).toBeDisabled();
  });

  it("renames a Location in place, without a second window", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByText("Archive"));
    await user.click(screen.getByRole("button", { name: "Rename Archive" }));

    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    const dialog = screen.getByRole("dialog", { name: "Archive" });
    const field = within(dialog).getByRole("textbox", { name: "Name" });
    await user.clear(field);
    await user.type(field, "Cold storage");
    const save = within(dialog).getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toBeEnabled());
    await user.click(save);

    expect(updateLocation).toHaveBeenCalledWith(
      { locationId: 2, name: "Cold storage" },
      expect.anything(),
    );
  });

  it("blocks a rename to a name that is already taken", async () => {
    const user = userEvent.setup();
    nameCheck.current = (name) =>
      name === "Documents"
        ? nameCheckFailed(
            'Another Location is already called "Documents". Choose a different name.',
          )
        : nameCheckOk();
    renderPage();

    await user.click(screen.getByText("Archive"));
    await user.click(screen.getByRole("button", { name: "Rename Archive" }));
    const dialog = screen.getByRole("dialog", { name: "Archive" });
    const field = within(dialog).getByRole("textbox", { name: "Name" });
    await user.clear(field);
    await user.type(field, "Documents");

    expect(
      await within(dialog).findByText(
        'Another Location is already called "Documents". Choose a different name.',
      ),
    ).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("shows why a rename failed under the name field", async () => {
    const user = userEvent.setup();
    updateState.isError = true;
    updateState.error = nativeError("nodh could not save the new name. The disk is full.");
    renderPage();

    await user.click(screen.getByText("Archive"));
    await user.click(screen.getByRole("button", { name: "Rename Archive" }));

    expect(
      within(screen.getByRole("dialog")).getByText(
        "nodh could not save the new name. The disk is full.",
      ),
    ).toBeTruthy();
  });

  it("shows a Location's own defaults on the Defaults for Flows tab", async () => {
    deleteDays.current = 30;
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByText("Documents"));
    const details = screen.getByRole("dialog", { name: "Documents" });
    await user.click(within(details).getByRole("tab", { name: "Defaults for Flows" }));

    const row = settingRow("Delete source after backup");
    expect(within(row).getByText("30 days")).toBeTruthy();
    expect(within(row).getByText("Set here")).toBeTruthy();
  });

  it("saves a Location default from its row", async () => {
    setDeleteDays.mockResolvedValue(undefined);
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByText("Documents"));
    await user.click(screen.getByRole("tab", { name: "Defaults for Flows" }));
    const row = settingRow("Delete source after backup");
    await user.click(within(row).getByRole("button", { name: "Set" }));
    await user.type(within(row).getByLabelText("Delete source after backup"), "14{Enter}");

    expect(setDeleteDays).toHaveBeenCalledWith({ scope: "location", id: 1, days: 14 });
  });
});
