import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { QUICK_SEARCH_TARGET, QuickSearch } from "@/features/search/quick-search";
import { setPlatform } from "@/lib/platform";

function CurrentPath() {
  const location = useLocation();
  return <output aria-label="Current path">{location.pathname + location.search}</output>;
}

function renderShell(page = <p>Dashboard</p>) {
  return render(
    <MemoryRouter future={{ v7_startTransition: true, v7_relativeSplatPath: true }}>
      <QuickSearch />
      <CurrentPath />
      <Routes>
        <Route path="*" element={page} />
      </Routes>
    </MemoryRouter>,
  );
}

describe("QuickSearch", () => {
  beforeEach(() => setPlatform("macos"));
  afterEach(() => {
    cleanup();
    setPlatform("other");
  });

  it("opens with ⌘K and sends the words to Browse", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Meta>}k{/Meta}");
    const field = screen.getByRole("searchbox", { name: "Search backed-up files" });
    expect(field).toHaveFocus();
    await user.type(field, "tax 2025{Enter}");

    expect(screen.getByLabelText("Current path")).toHaveTextContent("/files?query=tax%202025");
    expect(screen.queryByRole("dialog")).toBeNull();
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

  it("focuses the page's own search field when it has one", async () => {
    const user = userEvent.setup();
    renderShell(<input aria-label="Browse search" {...{ [QUICK_SEARCH_TARGET]: "" }} />);

    await user.keyboard("{Meta>}k{/Meta}");

    expect(screen.getByRole("textbox", { name: "Browse search" })).toHaveFocus();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("ignores Ctrl+K on macOS", async () => {
    const user = userEvent.setup();
    renderShell();

    await user.keyboard("{Control>}k{/Control}");

    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
