import { describe, expect, it } from "vitest";

import { bucketRunsByDay, summarizeActivity } from "@/features/dashboard/activity";
import type { FlowRunSummary } from "@/schemas/flow-runs";

function makeRun(overrides: Partial<FlowRunSummary>): FlowRunSummary {
  return {
    id: 1,
    flow_id: 1,
    kind: "backup",
    status: "complete",
    started_at: new Date(2026, 11, 4, 9).toISOString(),
    finished_at: null,
    host: "laptop",
    files: 1,
    bytes: 100,
    summary: null,
    ...overrides,
  };
}

const now = new Date(2026, 11, 4, 18);

describe("bucketRunsByDay", () => {
  it("returns one bucket per local day, oldest first, today last", () => {
    const days = bucketRunsByDay([], now, 30);
    expect(days).toHaveLength(30);
    expect(days.at(-1)?.key).toBe("2026-12-04");
    expect(days[0]?.key).toBe("2026-11-05");
  });

  it("adds backup bytes to their day and counts failures of any kind", () => {
    const days = bucketRunsByDay(
      [
        makeRun({ id: 1, bytes: 300 }),
        makeRun({ id: 2, bytes: 200, started_at: new Date(2026, 11, 4, 1).toISOString() }),
        makeRun({ id: 3, kind: "verify", status: "failed", bytes: 999 }),
        makeRun({ id: 4, started_at: new Date(2026, 11, 2, 9).toISOString(), bytes: 50 }),
        makeRun({ id: 5, started_at: new Date(2026, 9, 1).toISOString() }),
      ],
      now,
      30,
    );
    const today = days.at(-1);
    expect(today).toMatchObject({ bytes: 500, backups: 2, failed: 1 });
    expect(days.at(-3)).toMatchObject({ bytes: 50, backups: 1, failed: 0 });
    expect(days.at(-2)).toMatchObject({ bytes: 0, backups: 0 });
    expect(summarizeActivity(days)).toEqual({
      bytes: 550,
      backups: 3,
      failed: 1,
      daysWithBackup: 2,
    });
  });
});
