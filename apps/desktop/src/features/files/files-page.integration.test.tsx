import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { FilesPage } from "@/features/files/files-page";
import { byFullText } from "../../../test/full-text";

const fixtures = vi.hoisted(() => {
  const source = {
    id: 1,
    name: "Documents",
    kind: "local" as const,
    location_type: "folder" as const,
    target: "/Users/me/Documents",
    reachability: "reachable" as const,
    in_use: true,
    capability_summary: "Full metadata fidelity",
    capability_report: [],
    probed_at: null,
    credential_env: null,
  };
  const destination = {
    id: 2,
    name: "Travel Drive",
    kind: "local" as const,
    location_type: "external_drive" as const,
    target: "/Volumes/Travel Drive",
    reachability: "reachable" as const,
    in_use: true,
    capability_summary: "Full metadata fidelity",
    capability_report: [],
    probed_at: null,
    credential_env: null,
  };

  return {
    browseInput: undefined as
      { flow_id?: number; prefix?: string; query?: string; limit?: number } | undefined,
    flows: [
      {
        id: 7,
        name: "Photo Archive",
        source,
        destination,
        destination_prefix: "Photo Archive",
        excludes: [],
        last_run_status: "complete" as const,
        last_run_at: "2026-08-22T10:00:00Z",
      },
    ],
    result: {
      scope: "all_backups" as const,
      flow_id: null,
      prefix: null,
      query: null,
      returned: 3,
      limit: 500,
      truncated: false,
      entries: [
        {
          id: 101,
          flow_id: 7,
          flow_name: "Photo Archive",
          destination_name: "Travel Drive",
          path: "2026",
          name: "2026",
          parent: "",
          kind: "folder" as const,
          state: "verified" as const,
          size: 5_295_308,
          modified_ms: 1_787_331_600_000,
          meta_offloaded: false,
          error: null,
          state_changed_at: null,
          destination_path: "/Volumes/Travel Drive/data/Photo Archive/2026",
          destination_reachable: true,
          tags: ["tax"],
          note: "Annual archive",
        },
        {
          id: 102,
          flow_id: 7,
          flow_name: "Photo Archive",
          destination_name: "Travel Drive",
          path: "2026/report.pdf",
          name: "report.pdf",
          parent: "2026",
          kind: "file" as const,
          state: "verified" as const,
          size: 52_428,
          modified_ms: 1_787_331_600_000,
          meta_offloaded: false,
          error: null,
          state_changed_at: null,
          destination_path: "/Volumes/Travel Drive/data/Photo Archive/2026/report.pdf",
          destination_reachable: true,
          tags: ["tax", "important"],
          note: "Keep for accountant",
        },
        {
          id: 103,
          flow_id: 7,
          flow_name: "Photo Archive",
          destination_name: "Travel Drive",
          path: "2026/raw.nef",
          name: "raw.nef",
          parent: "2026",
          kind: "file" as const,
          state: "copied" as const,
          size: 5_242_880,
          modified_ms: 1_787_331_600_000,
          meta_offloaded: true,
          error: null,
          state_changed_at: null,
          destination_path: "/Volumes/Travel Drive/data/Photo Archive/2026/raw.nef",
          destination_reachable: false,
          tags: [],
          note: null,
        },
      ],
    },
  };
});

const openFile = vi.hoisted(() => vi.fn());

vi.mock("@/app/queries", () => ({
  useFlows: () => ({
    data: fixtures.flows,
    isPending: false,
    isError: false,
    error: null,
  }),
  useBrowseFiles: (input: typeof fixtures.browseInput) => {
    fixtures.browseInput = input;
    return {
      data: fixtures.result,
      isPending: false,
      isError: false,
      error: null,
    };
  },
  useAddFileTag: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useRemoveFileTag: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useSaveFileNote: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useRevealFileInDestination: () => ({
    mutateAsync: vi.fn(),
    isPending: false,
  }),
  useOpenFileInDestination: () => ({
    mutate: openFile,
    isPending: false,
  }),
}));

afterEach(() => {
  cleanup();
  fixtures.browseInput = undefined;
  openFile.mockClear();
});

function renderPage(url = "/files") {
  return render(
    <MemoryRouter initialEntries={[url]}>
      <FilesPage />
    </MemoryRouter>,
  );
}

describe("FilesPage", () => {
  it("renders the default tree browse surface", () => {
    renderPage();

    expect(screen.getByRole("heading", { name: "Browse" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "File browse scope" })).toHaveTextContent(
      "All backups",
    );
    expect(screen.getByRole("button", { name: /Tree/ })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getAllByText("Photo Archive on Travel Drive")).toHaveLength(3);
    expect(screen.getByText("report.pdf")).toBeTruthy();
    expect(fixtures.browseInput).toMatchObject({ limit: 500, sort: "path", descending: false });
  });

  it("starts with the state filter from the URL, so the Dashboard can link to it", () => {
    renderPage("/files?state=failed&view=list");

    expect(fixtures.browseInput).toMatchObject({ states: ["failed"] });
    expect(screen.getByRole("button", { name: /List/ })).toHaveAttribute("aria-pressed", "true");
  });

  it("opens a file from quick search: its Flow, its name and the file selected", () => {
    renderPage("/files?flow=7&query=2026&file=101&view=list");

    expect(fixtures.browseInput).toMatchObject({ flow_id: 7, query: "2026" });
    expect(screen.getByRole("heading", { name: "2026" })).toBeTruthy();
  });

  it("ignores a state in the URL that Browse does not know", () => {
    renderPage("/files?state=nonsense");

    expect(fixtures.browseInput).toMatchObject({ states: [] });
  });

  it("updates the browse query from search and flow scope", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.type(screen.getByRole("searchbox", { name: "Search backed-up files" }), "report");
    expect(fixtures.browseInput).toMatchObject({ query: "report", limit: 500 });

    await user.click(screen.getByRole("button", { name: "File browse scope" }));
    await user.click(screen.getByRole("menuitem", { name: /Photo Archive/ }));

    expect(fixtures.browseInput).toMatchObject({ flow_id: 7, query: "report", limit: 500 });
  });

  it("filters the visible results without leaving the page", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "File filters" }));
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Folder" }));

    expect(fixtures.browseInput).toMatchObject({ kinds: ["folder"] });
    expect(screen.getAllByText("2026")).toHaveLength(2);
    expect(screen.getByText("5 MB")).toBeTruthy();
    expect(screen.queryByText("report.pdf")).toBeNull();
    expect(screen.getByText("1 of 3 entries")).toBeTruthy();
  });

  it("widens the result when a second kind in the same group is checked", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "File filters" }));
    await user.click(screen.getByRole("menuitemcheckbox", { name: "Folder" }));
    await user.click(screen.getByRole("menuitemcheckbox", { name: "File" }));

    expect(fixtures.browseInput).toMatchObject({ kinds: ["folder", "file"] });
    expect(screen.getByText("3 of 3 entries")).toBeTruthy();
  });

  it("keeps every typed letter in the tag filter field", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "File filters" }));
    const tag = screen.getByRole("textbox", { name: "Tag" });
    await user.click(tag);
    await user.keyboard("print");

    expect((tag as HTMLInputElement).value).toBe("print");
    expect(document.activeElement).toBe(tag);
    expect(fixtures.browseInput).toMatchObject({ tags: ["print"] });
  });

  it("collapses tree folders from a disclosure control", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Collapse 2026" }));

    expect(screen.getByRole("button", { name: "Expand 2026" })).toBeTruthy();
    expect(screen.queryByText("report.pdf")).toBeNull();
    expect(screen.queryByText("raw.nef")).toBeNull();
  });

  it("selects a folder on a single click so it can be tagged", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /^2026\s+2026/ }));

    expect(screen.getByRole("heading", { name: "2026" })).toBeTruthy();
    expect(screen.getByLabelText("Add tag")).toBeTruthy();
    expect(fixtures.browseInput).not.toMatchObject({ prefix: "2026" });
  });

  it("opens a folder into its Flow and path on double-click", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.dblClick(screen.getByRole("button", { name: /^2026\s+2026/ }));

    expect(fixtures.browseInput).toMatchObject({ flow_id: 7, prefix: "2026", limit: 500 });
  });

  it("opens a folder from the list view with Enter", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /List/ }));
    screen.getByRole("row", { name: /^2026/ }).focus();
    await user.keyboard("{Enter}");

    expect(fixtures.browseInput).toMatchObject({ flow_id: 7, prefix: "2026", limit: 500 });
  });

  it("opens an inspector for the selected backed-up file", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /report.pdf/ }));

    expect(screen.getByRole("heading", { name: "report.pdf" })).toBeTruthy();
    expect(screen.getAllByText(byFullText("2026/report.pdf"))).toHaveLength(2);
    expect(screen.getByRole("link", { name: /Open Flow Restore/ })).toHaveAttribute(
      "href",
      "/flows/7?restore=1",
    );
    expect(screen.getByText("Keep for accountant")).toBeTruthy();
    expect(screen.getAllByText("important").length).toBeGreaterThan(0);
    expect(
      screen.getByText("/Volumes/Travel Drive/data/Photo Archive/2026/report.pdf"),
    ).toBeTruthy();
    expect(screen.getByText("Flow", { selector: "dt" })).toBeTruthy();
    expect(screen.queryByText(/Metadata stored in index|Full metadata/)).toBeNull();
  });

  it("shows Save note only after the note changes", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /report.pdf/ }));
    expect(screen.queryByRole("button", { name: "Save note" })).toBeNull();

    await user.type(screen.getByRole("textbox", { name: "Note" }), " soon");
    expect(screen.getByRole("button", { name: "Save note" })).toBeEnabled();
  });

  it("keeps duplicate tags from being submitted", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /report.pdf/ }));
    await user.type(screen.getByLabelText("Add tag"), "tax");
    await user.click(screen.getByRole("button", { name: /^Add$/ }));

    expect(screen.getByText("That tag is already on this entry.")).toBeTruthy();
  });

  it("switches to grid view without leaving the browse screen", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /Grid/ }));

    expect(screen.getByRole("button", { name: /Grid/ })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("raw.nef")).toBeTruthy();
  });

  it("shows list columns and sorts results without clearing selection", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: /List/ }));

    expect(screen.getByRole("table", { name: "Backed-up files" })).toBeTruthy();
    expect(screen.getByRole("columnheader", { name: /Modified/ })).toBeTruthy();
    expect(screen.getByRole("columnheader", { name: "Tags" })).toBeTruthy();
    expect(screen.getByRole("columnheader", { name: "Note" })).toBeTruthy();

    await user.click(screen.getByRole("row", { name: /raw.nef/ }));
    await user.click(screen.getByRole("button", { name: "Sort backed-up files" }));
    await user.click(screen.getByRole("menuitem", { name: "Size" }));

    expect(screen.getByRole("heading", { name: "raw.nef" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Sort backed-up files" })).toHaveTextContent("Size");
  });
  it("opens a file on double-click", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.dblClick(screen.getByRole("button", { name: /report.pdf/ }));

    expect(openFile).toHaveBeenCalledWith(102, expect.anything());
  });

  it("asks to open a file whose backup drive is unplugged, so the original can open", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.dblClick(screen.getByRole("button", { name: /raw.nef/ }));

    expect(openFile).toHaveBeenCalledWith(103, expect.anything());
    expect(screen.getByRole("heading", { name: "raw.nef" })).toBeTruthy();
  });
  it("says so when no app opened the file and nodh showed it in the file browser", async () => {
    openFile.mockImplementationOnce(
      (_id: number, options: { onSuccess: (outcome: string) => void }) =>
        options.onSuccess("revealed"),
    );
    const user = userEvent.setup();
    renderPage();

    await user.dblClick(screen.getByRole("button", { name: /report.pdf/ }));

    expect(
      screen.getByText("No app opened report.pdf, so nodh showed it in the file browser instead."),
    ).toHaveAttribute("role", "status");
  });
});
