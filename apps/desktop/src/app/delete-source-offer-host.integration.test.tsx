import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { DeleteSourceOfferHost } from "@/app/delete-source-offer-host";
import { useBackupOperationStore } from "@/app/backup-operations";
import type { BackupRunResult, DeleteSourceDaysSettings } from "@/schemas/backup-operation";

const flows = [
  {
    id: 7,
    name: "nightly",
    source: { id: 1, name: "source", location_type: "folder" },
    destination: { id: 2, name: "destination", location_type: "folder" },
  },
];

vi.mock("@/app/queries", () => ({
  useFlows: () => ({ data: flows, isPending: false, isError: false }),
}));

const getDeleteSourceDaysSettings = vi.fn<(flowId: number) => Promise<DeleteSourceDaysSettings>>();
const previewDeleteSource =
  vi.fn<(flowId: number, olderThanDays: number) => Promise<{ candidate_count: number }>>();

vi.mock("@/app/api", () => ({
  getDeleteSourceDaysSettings: (flowId: number) => getDeleteSourceDaysSettings(flowId),
  previewDeleteSource: (flowId: number, olderThanDays: number) =>
    previewDeleteSource(flowId, olderThanDays),
}));

vi.mock("@/features/operations/delete-source-control", () => ({
  DeleteSourceDialog: ({ flow }: { flow: { name: string } }) => (
    <div role="dialog">Delete source offer for {flow.name}</div>
  ),
}));

function baseResult(overrides: Partial<BackupRunResult>): BackupRunResult {
  return {
    operation_id: "backup-flow-7",
    flow_id: 7,
    flow_name: "nightly",
    status: "complete",
    message: "Backup complete.",
    files_copied: 3,
    bytes_copied: 1024,
    files_seen: 3,
    files_failed: 0,
    failed_paths: [],
    warnings: [],
    ...overrides,
  };
}

describe("DeleteSourceOfferHost", () => {
  afterEach(() => {
    cleanup();
    useBackupOperationStore.setState({ activeByFlow: {}, resultByFlow: {}, errorByFlow: {} });
    getDeleteSourceDaysSettings.mockReset();
    previewDeleteSource.mockReset();
  });

  it("offers deletion after a successful single-Flow backup with an eligible file", async () => {
    getDeleteSourceDaysSettings.mockResolvedValue({
      flow_override: 30,
      location_override: null,
      global_value: null,
      effective: 30,
      effective_source: "flow",
    });
    previewDeleteSource.mockResolvedValue({ candidate_count: 1 });

    render(<DeleteSourceOfferHost />);
    useBackupOperationStore.getState().setResult(baseResult({}));

    await waitFor(() => expect(screen.getByRole("dialog")).toBeTruthy());
    expect(screen.getByText("Delete source offer for nightly")).toBeTruthy();
  });

  it("never offers deletion for a batch auto-backup result, even with eligible files", async () => {
    getDeleteSourceDaysSettings.mockResolvedValue({
      flow_override: 30,
      location_override: null,
      global_value: null,
      effective: 30,
      effective_source: "flow",
    });
    previewDeleteSource.mockResolvedValue({ candidate_count: 1 });

    render(<DeleteSourceOfferHost />);
    useBackupOperationStore.getState().setResult(baseResult({ operation_id: "auto-backup" }));

    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(getDeleteSourceDaysSettings).not.toHaveBeenCalled();
  });

  it("never offers deletion when the backup failed", async () => {
    render(<DeleteSourceOfferHost />);
    useBackupOperationStore.getState().setResult(baseResult({ status: "failed" }));

    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(getDeleteSourceDaysSettings).not.toHaveBeenCalled();
  });

  it("never offers deletion when the operator stopped the backup", async () => {
    render(<DeleteSourceOfferHost />);
    useBackupOperationStore.getState().setResult(baseResult({ status: "stopped" }));

    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(getDeleteSourceDaysSettings).not.toHaveBeenCalled();
  });

  it("never offers deletion when delete_source_days is not set anywhere", async () => {
    getDeleteSourceDaysSettings.mockResolvedValue({
      flow_override: null,
      location_override: null,
      global_value: null,
      effective: null,
      effective_source: "none",
    });

    render(<DeleteSourceOfferHost />);
    useBackupOperationStore.getState().setResult(baseResult({}));

    await waitFor(() => expect(getDeleteSourceDaysSettings).toHaveBeenCalledWith(7));
    expect(previewDeleteSource).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("never offers deletion when no candidates clear the age cutoff", async () => {
    getDeleteSourceDaysSettings.mockResolvedValue({
      flow_override: 30,
      location_override: null,
      global_value: null,
      effective: 30,
      effective_source: "flow",
    });
    previewDeleteSource.mockResolvedValue({ candidate_count: 0 });

    render(<DeleteSourceOfferHost />);
    useBackupOperationStore.getState().setResult(baseResult({}));

    await waitFor(() => expect(previewDeleteSource).toHaveBeenCalledWith(7, 30));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
