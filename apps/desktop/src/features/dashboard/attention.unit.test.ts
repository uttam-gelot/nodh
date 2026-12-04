import { describe, expect, it } from "vitest";

import { buildAttentionItems } from "@/features/dashboard/attention";

import { makeFlow, makeLocation } from "../../../test/fixtures/flows";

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
