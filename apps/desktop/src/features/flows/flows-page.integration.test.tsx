import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { FlowsPage, validateFlowPair } from "@/features/flows/flows-page";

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
  reachability: "missing_drive" as const,
  in_use: true,
  capability_summary: "Full metadata fidelity",
  capability_report: [],
  probed_at: null,
  credential_env: null,
};

vi.mock("@/app/queries", () => ({
  useFlows: () => ({
    data: [
      {
        id: 7,
        name: "Documents to Travel Drive",
        source,
        destination,
        destination_prefix: "Documents to Travel Drive",
        excludes: [],
        last_run_status: null,
        last_run_at: null,
      },
    ],
    isPending: false,
    isError: false,
  }),
  useLocations: () => ({ data: [source, destination], isPending: false, isError: false }),
  useAddFlow: () => ({ isPending: false, isError: false, reset: vi.fn(), mutate: vi.fn() }),
}));

afterEach(() => cleanup());

function renderPage() {
  return render(
    <MemoryRouter>
      <FlowsPage />
    </MemoryRouter>,
  );
}

describe("FlowsPage", () => {
  it("renders a directional Flow tile", () => {
    renderPage();

    expect(screen.getByRole("heading", { name: "Flows" })).toBeTruthy();
    expect(screen.getByRole("link", { name: /Documents to Travel Drive/ })).toHaveAttribute(
      "href",
      "/flows/7",
    );
    expect(screen.getByText("Source")).toBeTruthy();
    expect(screen.getByText("Destination")).toBeTruthy();
    expect(screen.getByText("Drive not connected")).toBeTruthy();
  });

  it("requires acknowledgement before creating a Flow with an unavailable Location", async () => {
    const user = userEvent.setup();
    renderPage();

    await user.click(screen.getByRole("button", { name: "Create Flow" }));
    await user.click(screen.getByRole("combobox", { name: "Source" }));
    await user.click(screen.getByRole("menuitem", { name: /Documents/ }));
    await user.click(screen.getByRole("combobox", { name: "Destination" }));
    await user.click(screen.getByRole("menuitem", { name: /Travel Drive/ }));

    expect(screen.getByRole("alert")).toHaveTextContent(
      "cannot run until the Location is available",
    );
    expect(screen.getByRole("button", { name: "Create Flow" })).toBeDisabled();

    await user.click(screen.getByRole("checkbox", { name: /understand this Flow/ }));
    expect(screen.getByRole("button", { name: "Create Flow" })).toBeEnabled();
  });

  it("rejects nested local Locations", () => {
    expect(
      validateFlowPair(source, {
        ...destination,
        id: 3,
        location_type: "folder",
        target: "/Users/me/Documents/backup",
      }),
    ).toContain("inside the Source");
  });
});
