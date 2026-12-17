import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { LocationsPage } from "@/features/locations/locations-page";
import { settingRow } from "../../../test/fixtures/setting-row";
import {
  mutationResult,
  nameCheckFailed,
  nameCheckOk,
  nativeError,
  queryResult,
} from "../../../test/fixtures/query-results";

const forgetLocation = vi.hoisted(() => vi.fn());
const probeLocation = vi.hoisted(() => vi.fn());
const updateLocation = vi.hoisted(() => vi.fn());
const setDeleteDays = vi.hoisted(() => vi.fn());
const deleteDays = vi.hoisted(() => ({ current: null as number | null }));
type NameCheckState = { current: (name: string) => unknown };
type UpdateState = { isError: boolean; error: unknown };
const nameCheck = vi.hoisted((): NameCheckState => ({ current: () => ({}) }));
const updateState = vi.hoisted((): UpdateState => ({ isError: false, error: null }));

const archiveKeys = {
  prefix: "NODH_S3_ARCHIVE",
  location_ids: [2],
  location_names: ["Archive"],
  source: "file",
  masked_id: "AKIA…7Q2X",
  problem: null,
};
/** What the S3 hooks answer. Set again before every test. */
const s3 = {
  preview: mutationResult(),
  add: mutationResult(),
  replace: mutationResult(),
  keys: queryResult([archiveKeys]),
};

vi.mock("@/components/ui/select", async () => ({
  Select: (await import("../../../test/fixtures/native-select")).NativeSelect,
}));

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
  usePreviewS3Location: () => s3.preview,
  useAddS3Location: () => s3.add,
  useS3Keys: () => s3.keys,
  useReplaceS3Keys: () => s3.replace,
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
  s3.preview = mutationResult();
  s3.add = mutationResult();
  s3.replace = mutationResult();
  s3.keys = queryResult([archiveKeys]);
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

  async function openS3Form(user: ReturnType<typeof userEvent.setup>) {
    await user.click(screen.getByRole("button", { name: "Add Location" }));
    await user.click(screen.getByRole("radio", { name: /S3-compatible/ }));
  }

  it("tests an Amazon bucket with the typed keys and hides the secret", async () => {
    const user = userEvent.setup();
    renderPage();
    await openS3Form(user);

    const test = screen.getByRole("button", { name: "Test connection" });
    expect(screen.queryByRole("textbox", { name: "Endpoint" })).toBeNull();
    await user.type(screen.getByRole("textbox", { name: "Bucket" }), "my-backups");
    await user.type(screen.getByRole("textbox", { name: "Region" }), "us-east-1");
    await user.type(screen.getByRole("textbox", { name: "Access key ID" }), "AKIA1");
    expect(test).toBeDisabled();
    const secret = screen.getByLabelText("Secret access key");
    await user.type(secret, "hush");
    expect(secret).toHaveAttribute("type", "password");
    await user.click(test);

    expect(s3.preview.mutate).toHaveBeenCalledWith({
      bucket: "my-backups",
      region: "us-east-1",
      path_style: false,
      name: "",
      keys: { access_key_id: "AKIA1", secret_access_key: "hush" },
    });
  });

  it("fills in what the chosen provider gives every bucket", async () => {
    const user = userEvent.setup();
    renderPage();
    await openS3Form(user);

    await user.selectOptions(screen.getByLabelText("Storage provider"), "Cloudflare R2");

    expect(screen.getByRole("textbox", { name: "Region (optional)" })).toHaveValue("auto");
    expect(screen.getByRole("textbox", { name: "Endpoint" })).toHaveValue("");
    expect(screen.getByText(/Object Read & Write/)).toBeTruthy();
    expect(screen.queryByRole("checkbox", { name: "Use path-style addressing" })).toBeNull();

    await user.selectOptions(screen.getByLabelText("Storage provider"), "Other or self-hosted");
    expect(screen.getByRole("checkbox", { name: "Use path-style addressing" })).toBeChecked();
  });

  it("forgets a passed test when a field changes", async () => {
    const user = userEvent.setup();
    s3.preview = mutationResult({ data: { name: "my-backups", capability_summary: "Works." } });
    renderPage();
    await openS3Form(user);
    s3.preview.reset.mockClear();

    await user.type(screen.getByRole("textbox", { name: "Bucket" }), "x");

    expect(s3.preview.reset).toHaveBeenCalled();
  });

  it("shares the keys of another Location", async () => {
    const user = userEvent.setup();
    renderPage();
    await openS3Form(user);

    await user.type(screen.getByRole("textbox", { name: "Bucket" }), "second");
    await user.type(screen.getByRole("textbox", { name: "Region" }), "us-east-1");
    await user.click(screen.getByRole("radio", { name: "Same as another Location" }));
    expect(screen.getByRole("option", { name: "Archive (AKIA…7Q2X)" })).toBeTruthy();
    expect(screen.queryByLabelText("Secret access key")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Test connection" }));

    expect(s3.preview.mutate).toHaveBeenCalledWith({
      bucket: "second",
      region: "us-east-1",
      path_style: false,
      name: "",
      keys_from: 2,
    });
  });

  it("does not offer to share keys when no Location has any", async () => {
    const user = userEvent.setup();
    s3.keys = queryResult([]);
    renderPage();
    await openS3Form(user);

    expect(screen.queryByRole("radio", { name: "Same as another Location" })).toBeNull();
    expect(screen.getByLabelText("Secret access key")).toBeTruthy();
  });

  it("says that nothing is saved when the bucket refuses the keys", async () => {
    const user = userEvent.setup();
    s3.preview = mutationResult({ isError: true, error: nativeError("S3 answered 403.") });
    renderPage();
    await openS3Form(user);

    expect(screen.getByRole("alert")).toHaveTextContent("S3 answered 403. Nothing is saved yet.");
    expect(screen.getByRole("button", { name: "Save Location" })).toBeDisabled();
  });

  it("replaces the keys of a Location and names every Location they are for", async () => {
    const user = userEvent.setup();
    s3.keys = queryResult([
      { ...archiveKeys, location_ids: [2, 9], location_names: ["Archive", "Photos bucket"] },
    ]);
    renderPage();
    await user.click(screen.getByText("Archive"));
    expect(screen.getByText("Also used by Photos bucket")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Replace keys" }));
    const dialog = screen.getByRole("dialog", { name: "Replace keys" });
    expect(dialog).toHaveTextContent("For Archive and Photos bucket.");
    await user.type(within(dialog).getByLabelText("Access key ID"), "AKIA2");
    await user.type(within(dialog).getByLabelText("Secret access key"), "new");
    await user.click(within(dialog).getByRole("button", { name: "Test and save" }));

    expect(s3.replace.mutate).toHaveBeenCalledWith(
      { location_id: 2, keys: { access_key_id: "AKIA2", secret_access_key: "new" } },
      expect.anything(),
    );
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
