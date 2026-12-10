import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { validateFlowPair } from "@/features/flows/create-flow-dialog";
import { FlowsPage } from "@/features/flows/flows-page";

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
  useCatalogStats: () => ({
    data: {
      flows: [
        {
          flow_id: 7,
          verified: { files: 1, bytes: 1024 },
          copied: { files: 3, bytes: 3072 },
          pending: { files: 0, bytes: 0 },
          failed: { files: 0, bytes: 0 },
          deleted_from_source: { files: 1, bytes: 1024 },
        },
      ],
      categories: [],
      last_verified_at: null,
    },
    isPending: false,
  }),
  useDriveSpace: () => ({
    data: [
      {
        key: "/Volumes/Travel Drive",
        name: "Travel Drive",
        location_ids: [2],
        connected: false,
        total: 100 * 1024 ** 3,
        free: 40 * 1024 ** 3,
        measured_at: "2026-08-20T10:00:00Z",
        flows: [],
      },
    ],
    isPending: false,
    isSuccess: true,
  }),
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

  it("shows what each Flow backed up, how much is verified and room on its drive", () => {
    renderPage();

    const tile = screen.getByRole("link", { name: /Documents to Travel Drive/ });
    expect(tile).toHaveTextContent("Backed up 4 files · 4 KB");
    expect(tile).toHaveTextContent("Verified 25%");
    expect(tile).toHaveTextContent("On destination 5 KB");
    expect(tile).toHaveTextContent("Free when last seen 40 GB of 100 GB");
    expect(tile).toHaveTextContent("Last run Never");
    expect(tile).toHaveTextContent("Into folder Documents to Travel Drive");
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
