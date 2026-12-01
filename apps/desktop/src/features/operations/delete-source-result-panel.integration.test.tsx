import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { DeleteSourceResultPanel } from "@/features/operations/delete-source-control";
import type { DeleteSourceRunResult } from "@/schemas/backup-operation";

vi.mock("@/app/queries", () => ({}));

afterEach(() => cleanup());

function result(overrides: Partial<DeleteSourceRunResult>): DeleteSourceRunResult {
  return {
    operation_id: "delete-source-flow-4",
    flow_id: 4,
    flow_name: "Photos",
    status: "complete",
    message: "Deleted 3 source file(s).",
    older_than_days: 30,
    mode: "trash",
    deleted: 3,
    bytes_freed: 4096,
    skipped_stale: 0,
    skipped_unsafe: 0,
    failed: 0,
    failed_paths: [],
    kept: [],
    warnings: [],
    ...overrides,
  };
}

describe("DeleteSourceResultPanel", () => {
  it("counts every kept file and lists each one with its reason", () => {
    const kept = Array.from({ length: 12 }, (_, index) => ({
      path: `photos/${index}.jpg`,
      reason: index === 0 ? "destination copy is missing" : "Changed since the preview",
    }));
    render(
      <DeleteSourceResultPanel
        result={result({ skipped_stale: 11, skipped_unsafe: 1, kept })}
        onDismiss={() => undefined}
      />,
    );

    const keptMetric = screen.getByText("Kept").closest("div");
    expect(keptMetric).toHaveTextContent("12");
    expect(screen.getByText("Kept in source (12)")).toBeTruthy();
    expect(screen.getByText("photos/0.jpg: destination copy is missing")).toBeTruthy();
    expect(screen.getByText("photos/11.jpg: Changed since the preview")).toBeTruthy();
    expect(screen.queryByText(/^Notes/)).toBeNull();
  });
});
