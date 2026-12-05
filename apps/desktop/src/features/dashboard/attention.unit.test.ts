import { describe, expect, it } from "vitest";

import { buildAttentionItems } from "@/features/dashboard/attention";

import { makeFlow, makeLocation, makeSchedule } from "../../../test/fixtures/flows";

describe("buildAttentionItems", () => {
  it("is empty when every Flow is safe or running", () => {
    const flows = [makeFlow({ id: 1 }), makeFlow({ id: 2, last_run_status: "running" })];
    expect(buildAttentionItems({ flows, cleanup: [] })).toEqual([]);
  });

  it("lists every Flow problem worst first, then cleanup", () => {
    const neverRun = makeFlow({ id: 1, name: "New", last_run_status: null, last_run_at: null });
    const failed = makeFlow({ id: 2, name: "Docs", last_run_status: "failed" });
    const missing = makeFlow({
      id: 3,
      name: "Trip",
      destination: makeLocation({ id: 9, name: "Travel", reachability: "missing_drive" }),
    });
    const items = buildAttentionItems({
      flows: [neverRun, failed, missing],
      cleanup: [
        {
          flow: failed,
          olderThanDays: 1,
          preview: {
            flow_id: 2,
            flow_name: "Docs",
            older_than_days: 1,
            candidate_count: 1,
            bytes_recoverable: 1024,
            candidates: [],
            truncated: false,
            warnings: [],
          },
        },
      ],
    });

    expect(items.map((item) => item.id)).toEqual(["flow-3", "flow-2", "flow-1", "cleanup-2"]);
    expect(items[0]?.action).toEqual({ label: "Review Location", to: "/locations" });
    expect(items[1]?.action).toEqual({ label: "Open Flow", to: "/flows/2" });
    expect(items[3]).toMatchObject({
      badge: "Cleanup ready",
      reason: "1 deleted file older than 1 day · 1 KB recoverable",
      action: { label: "Review", to: "/flows/2?tab=settings" },
    });
  });
});

describe("buildAttentionItems: schedules, verify and drives", () => {
  const now = new Date("2026-12-04T12:00:00Z");
  const hoursAgo = (hours: number) => new Date(now.getTime() - hours * 3_600_000).toISOString();
  const verifyDone = {
    flow_override: null,
    location_override: null,
    global_value: null,
    effective_days: 30,
    effective_source: "global" as const,
    last_full_verify_at: hoursAgo(24),
    due: false,
  };

  it("flags a scheduled backup that is late by more than the grace", () => {
    const flows = [makeFlow({ id: 1, name: "Docs" }), makeFlow({ id: 2, name: "Music" })];
    const items = buildAttentionItems({
      flows,
      cleanup: [],
      schedules: [
        makeSchedule({ next_due_at: hoursAgo(5) }),
        makeSchedule({ next_due_at: hoursAgo(1) }),
      ],
      verify: [verifyDone, verifyDone],
      now,
    });

    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({
      id: "overdue-1",
      badge: "Overdue",
      reason: "The scheduled backup was due 5 hours ago and did not run.",
    });
  });

  it("says an unplugged drive's backup is due, once, on the Flow's own row", () => {
    const flow = makeFlow({
      id: 3,
      destination: makeLocation({ id: 9, name: "Travel", reachability: "missing_drive" }),
    });
    const items = buildAttentionItems({
      flows: [flow],
      cleanup: [],
      schedules: [makeSchedule({ next_due_at: hoursAgo(26) })],
      now,
    });

    expect(items.map((item) => item.id)).toEqual(["flow-3"]);
    expect(items[0]?.reason).toMatch(/A backup was due yesterday\.$/);
  });

  it("flags copies never verified, and a full verify that is due", () => {
    const flows = [makeFlow({ id: 1, name: "Docs" }), makeFlow({ id: 2, name: "Music" })];
    const items = buildAttentionItems({
      flows,
      cleanup: [],
      verify: [
        { ...verifyDone, last_full_verify_at: null },
        { ...verifyDone, last_full_verify_at: hoursAgo(24 * 40), due: true },
      ],
      now,
    });

    expect(items.map((item) => [item.id, item.badge])).toEqual([
      ["verify-1", "Never verified"],
      ["verify-2", "Verify due"],
    ]);
    expect(items[1]?.reason).toBe("The last full verify was last month. One is due.");
  });

  it("does not ask to verify a Flow that never backed up", () => {
    const flow = makeFlow({ id: 1, last_run_status: null, last_run_at: null });
    const items = buildAttentionItems({
      flows: [flow],
      cleanup: [],
      verify: [{ ...verifyDone, last_full_verify_at: null }],
      now,
    });

    expect(items.map((item) => item.id)).toEqual(["flow-1"]);
  });

  it("flags a drive with less than a tenth free", () => {
    const items = buildAttentionItems({
      flows: [],
      cleanup: [],
      drives: [
        {
          key: "/Volumes/Archive HDD",
          name: "Archive HDD",
          location_ids: [4],
          connected: false,
          total: 1000,
          free: 50,
          measured_at: hoursAgo(1),
          flows: [],
        },
      ],
      now,
    });

    expect(items).toEqual([
      expect.objectContaining({
        id: "drive-full-/Volumes/Archive HDD",
        badge: "Almost full",
        title: "Archive HDD",
        reason: "50 B free of 1,000 B. New backups may not fit.",
        action: { label: "Review Location", to: "/locations" },
      }),
    ]);
  });
});
