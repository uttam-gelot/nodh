import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { QuickSearch } from "@/features/search/quick-search";
import { setPlatform } from "@/lib/platform";
import type { BrowseFileEntry } from "@/schemas/files-browse";

const search = vi.hoisted(() => ({ entries: [] as BrowseFileEntry[], calls: [] as unknown[] }));

vi.mock("@/app/queries", () => ({
  useBrowseFiles: (input: { query: string }, enabled: boolean) => {
    search.calls.push({ input, enabled });
    return {
      isPending: !enabled,
      isError: false,
      error: null,
      data: enabled
        ? { entries: search.entries.filter((entry) => entry.name.includes(input.query)) }
        : undefined,
    };
  },
}));

function entry(overrides: Partial<BrowseFileEntry>): BrowseFileEntry {
  return {
    id: 1,
    flow_id: 3,
    flow_name: "Documents",
    destination_name: "Archive",
    path: "taxes/tax 2025.pdf",
    name: "tax 2025.pdf",
    parent: "taxes",
    kind: "file",
    state: "verified",
    size: 1024,
    modified_ms: 0,
    meta_offloaded: false,
    error: null,
    state_changed_at: null,
    destination_path: null,
    destination_reachable: true,
    tags: [],
    note: null,
    ...overrides,
  };
}

function CurrentPath() {
  const location = useLocation();
  return <output aria-label="Current path">{location.pathname + location.search}</output>;
}

function renderShell() {
  return render(
    <MemoryRouter future={{ v7_startTransition: true, v7_relativeSplatPath: true }}>
      <QuickSearch />
      <CurrentPath />
      <Routes>
        <Route path="*" element={<p>Page</p>} />
      </Routes>
    </MemoryRouter>,
  );
}

describe("QuickSearch", () => {
  beforeEach(() => {
    setPlatform("macos");
    search.entries = [
      entry({ id: 1, name: "tax 2025.pdf" }),
      entry({ id: 2, name: "tax 2024.pdf", flow_id: 4, flow_name: "Old laptop" }),
    ];
  });
  afterEach(() => {
    cleanup();
    setPlatform("other");
  });

  it("shows matching files while typing, with their folder and Flow", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Meta>}k{/Meta}");
    const field = screen.getByRole("combobox", { name: "Search backed-up files" });
    expect(field).toHaveFocus();
    await user.type(field, "tax");

    const list = await screen.findByRole("listbox", { name: "Matching files" });
    await within(list).findByRole("option", { name: /tax 2025/ });
    const options = within(list).getAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual([
      "tax 2025.pdftaxesDocuments",
      "tax 2024.pdftaxesOld laptop",
      "Show all results in Browse",
    ]);
    expect(options[0]).toHaveAttribute("aria-selected", "true");
  });

  it("opens the chosen file in Browse with the arrow keys and Enter", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Meta>}k{/Meta}");
    await user.type(screen.getByRole("combobox"), "tax");
    await screen.findByRole("option", { name: /tax 2025/ });
    await user.keyboard("{ArrowDown}{Enter}");

    expect(screen.getByLabelText("Current path")).toHaveTextContent(
      "/files?flow=4&query=tax+2024.pdf&file=2&view=list",
    );
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("opens all results in Browse from the last option", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Meta>}k{/Meta}");
    await user.type(screen.getByRole("combobox"), "tax");
    await user.click(await screen.findByRole("option", { name: "Show all results in Browse" }));

    expect(screen.getByLabelText("Current path")).toHaveTextContent("/files?query=tax");
  });

  it("says when nothing matches", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Meta>}k{/Meta}");
    await user.type(screen.getByRole("combobox"), "holiday");

    expect(await screen.findByText("No backed-up file matches “holiday”.")).toBeTruthy();
  });

  it("closes with Escape and does not navigate", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Meta>}k{/Meta}");
    expect(screen.getByRole("dialog")).toBeTruthy();
    await user.keyboard("{Escape}");

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByLabelText("Current path")).toHaveTextContent("/");
  });

  it("ignores Ctrl+K on macOS", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Control>}k{/Control}");

    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
