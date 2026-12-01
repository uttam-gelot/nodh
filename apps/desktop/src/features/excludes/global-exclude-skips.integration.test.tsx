import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { SkipScope } from "@/app/api";
import { GlobalExcludeSkips } from "@/features/excludes/global-exclude-skips";

const saveSkips = vi.fn();
let globalPatterns: string[] = [];
let skips: Record<string, string[]> = {};

vi.mock("@/app/queries", () => ({
  useGlobalExcludes: () => ({ data: globalPatterns, isPending: false, error: null }),
  useSkippedGlobalExcludes: (input: SkipScope | null) => ({
    data: input ? (skips[`${input.scope}:${input.id}`] ?? []) : [],
    isPending: false,
    error: null,
  }),
  useSetSkippedGlobalExcludes: () => ({ mutate: saveSkips, isPending: false, error: null }),
}));

afterEach(() => {
  cleanup();
  saveSkips.mockReset();
  globalPatterns = [];
  skips = {};
});

function renderFlowSkips() {
  render(
    <MemoryRouter>
      <GlobalExcludeSkips target={{ scope: "flow", id: 7 }} source={{ id: 1, name: "Documents" }} />
    </MemoryRouter>,
  );
}

function rule(pattern: string) {
  const item = screen.getByText(pattern).closest("li");
  if (!item) throw new Error(`No row for ${pattern}`);
  return within(item);
}

describe("GlobalExcludeSkips", () => {
  it("skips a global rule for this Flow only", async () => {
    globalPatterns = ["*.log", "build/**"];
    const user = userEvent.setup();
    renderFlowSkips();

    expect(rule("*.log").getByText("Applies")).toBeTruthy();
    await user.click(rule("*.log").getByRole("button", { name: "Skip" }));

    expect(saveSkips).toHaveBeenCalledWith({ scope: "flow", id: 7, patterns: ["*.log"] });
  });

  it("applies a skipped rule again and drops rules no longer in the global list", async () => {
    globalPatterns = ["build/**"];
    skips = { "flow:7": ["build/**", "old-rule"] };
    const user = userEvent.setup();
    renderFlowSkips();

    expect(rule("build/**").getByText("Skipped here")).toBeTruthy();
    await user.click(rule("build/**").getByRole("button", { name: "Apply" }));

    expect(saveSkips).toHaveBeenCalledWith({ scope: "flow", id: 7, patterns: [] });
  });

  it("shows a rule the source Location skips without a button to change it here", () => {
    globalPatterns = ["cache"];
    skips = { "location:1": ["cache"] };
    renderFlowSkips();

    expect(rule("cache").getByText("Skipped by Documents")).toBeTruthy();
    expect(rule("cache").queryByRole("button")).toBeNull();
  });

  it("points to Settings when there are no global rules", () => {
    renderFlowSkips();

    expect(screen.getByRole("link", { name: "Settings" })).toBeTruthy();
  });
});
