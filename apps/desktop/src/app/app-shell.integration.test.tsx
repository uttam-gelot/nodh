import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AppShell, navigationItems } from "@/app/app-shell";
import { PlaceholderPage } from "@/app/page-shell";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";

vi.mock("@/app/lifecycle-controller", () => ({
  LifecycleController: () => null,
}));

vi.mock("@/app/delete-source-offer-host", () => ({
  DeleteSourceOfferHost: () => null,
}));

const flowsState = vi.hoisted<{ data: FlowSummary[] | undefined; isError: boolean }>(() => ({
  data: [],
  isError: false,
}));

const staleRunSweep = vi.hoisted(() => vi.fn());

vi.mock("@/app/queries", () => ({
  useFlows: () => flowsState,
  useStaleRunSweep: staleRunSweep,
}));

const location = (overrides: Partial<LocationSummary>): LocationSummary => ({
  id: 1,
  name: "Photos",
  kind: "local",
  location_type: "folder",
  target: "/Users/me/Photos",
  reachability: "reachable",
  in_use: true,
  capability_summary: "Full metadata fidelity",
  capability_report: [],
  probed_at: "2026-11-16T08:00:00.000Z",
  credential_env: null,
  ...overrides,
});

const flow = (overrides: Partial<FlowSummary>): FlowSummary => ({
  id: 1,
  name: "Photos to T7",
  source: location({ id: 1 }),
  destination: location({ id: 2, name: "Samsung T7", location_type: "external_drive" }),
  destination_prefix: "Photos to T7",
  excludes: [],
  last_run_status: "complete",
  last_run_at: "2026-11-16T10:00:00.000Z",
  ...overrides,
});

function renderShell(initialEntry = "/locations") {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <Routes>
        <Route element={<AppShell />}>
          <Route
            path="/"
            element={<PlaceholderPage title="Dashboard" description="Dashboard description" />}
          />
          <Route
            path="/locations"
            element={<PlaceholderPage title="Locations" description="Locations description" />}
          />
        </Route>
      </Routes>
    </MemoryRouter>,
  );
}

describe("AppShell", () => {
  afterEach(() => {
    cleanup();
    flowsState.data = [];
    flowsState.isError = false;
    staleRunSweep.mockClear();
  });

  it("exposes the six primary workspaces in product order", () => {
    expect(navigationItems.map(({ label }) => label)).toEqual([
      "Home",
      "Overview",
      "Flows",
      "Browse",
      "Locations",
      "Settings",
    ]);
  });

  it("marks the current workspace and keeps all navigation links keyboard reachable", () => {
    renderShell();

    expect(screen.getByRole("heading", { name: "Locations" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Locations" })).toHaveAttribute("aria-current", "page");
    expect(screen.getAllByRole("link")).toHaveLength(8);
  });

  it("derives the safety status from Flow statuses", () => {
    flowsState.data = [flow({ id: 1 }), flow({ id: 2, name: "Documents" })];
    renderShell();
    expect(screen.getByText("All 2 Flows backed up")).toBeTruthy();
  });

  it("never reports safe while a Flow needs attention", () => {
    flowsState.data = [
      flow({ id: 1 }),
      flow({
        id: 2,
        destination: location({ id: 3, name: "T7", reachability: "missing_drive" }),
      }),
    ];
    renderShell();
    expect(screen.getByText("1 Flow needs attention")).toBeTruthy();
    expect(screen.queryByText(/backed up/)).toBeNull();
  });

  it("closes runs a killed app left open as soon as the shell mounts", () => {
    renderShell();
    expect(staleRunSweep).toHaveBeenCalled();
  });

  it("does not claim setup is required when Flows exist", () => {
    flowsState.data = [flow({})];
    renderShell();
    expect(screen.queryByText("Setup required")).toBeNull();
  });
});
