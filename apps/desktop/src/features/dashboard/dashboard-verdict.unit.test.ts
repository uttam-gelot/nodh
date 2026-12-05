import { describe, expect, it } from "vitest";

import { getDashboardVerdict, pickNextScheduled } from "@/features/dashboard/dashboard-verdict";
import { summarizeSafety } from "@/features/flows/flow-status";

import { makeFlow, makeLocation, makeSchedule } from "../../../test/fixtures/flows";

const missingDrive = makeLocation({ id: 9, name: "Travel", reachability: "missing_drive" });

describe("getDashboardVerdict", () => {
  it("says safe and keeps the latest backup time", () => {
    const verdict = getDashboardVerdict([
      makeFlow({ id: 1, last_run_at: "2026-08-21T10:00:00Z" }),
      makeFlow({ id: 2, last_run_at: "2026-08-22T10:00:00Z" }),
    ]);
    expect(verdict).toMatchObject({
      kind: "safe",
      title: "Everything is backed up",
      latestRunAt: "2026-08-22T10:00:00Z",
    });
  });

  it("leads with the worst Flow and sends a missing drive to Locations", () => {
    const failed = makeFlow({ id: 1, name: "Docs", last_run_status: "failed" });
    const missing = makeFlow({ id: 2, name: "Trip", destination: missingDrive });
    const verdict = getDashboardVerdict([failed, missing]);
    expect(verdict).toMatchObject({
      kind: "attention",
      tone: "failed",
      title: "2 Flows need attention",
      worst: { name: "Trip" },
      action: { label: "Review Location", to: "/locations" },
    });
  });

  it("opens the Flow when the fix is in the Flow", () => {
    const verdict = getDashboardVerdict([makeFlow({ id: 7, last_run_status: "interrupted" })]);
    expect(verdict).toMatchObject({
      kind: "attention",
      action: { label: "Open Flow", to: "/flows/7" },
    });
  });

  it("names the running Flow, or counts them", () => {
    const one = getDashboardVerdict([
      makeFlow({ id: 1, name: "Photos", last_run_status: "running" }),
      makeFlow({ id: 2 }),
    ]);
    expect(one.title).toBe("Backing up Photos");
    const two = getDashboardVerdict([
      makeFlow({ id: 1, last_run_status: "running" }),
      makeFlow({ id: 2, last_run_status: "running" }),
    ]);
    expect(two.title).toBe("Backing up 2 Flows");
  });

  it("never disagrees with the sidebar", () => {
    const cases = [
      [makeFlow({})],
      [makeFlow({ last_run_status: "running" })],
      [makeFlow({ last_run_status: null, last_run_at: null })],
      [makeFlow({ destination: missingDrive })],
    ];
    for (const flows of cases) {
      expect(getDashboardVerdict(flows).tone).toBe(summarizeSafety(flows).tone);
    }
  });
});

describe("pickNextScheduled", () => {
  const now = new Date("2026-12-04T12:00:00Z");

  it("picks the earliest future time", () => {
    const flows = [makeFlow({ id: 1, name: "A" }), makeFlow({ id: 2, name: "B" })];
    const next = pickNextScheduled(
      flows,
      [
        makeSchedule({ next_due_at: "2026-12-05T21:00:00Z" }),
        makeSchedule({ next_due_at: "2026-12-04T21:00:00Z" }),
      ],
      now,
    );
    expect(next?.flow.name).toBe("B");
  });

  it("skips a time that has passed, an unset one, and one still loading", () => {
    const flows = [makeFlow({ id: 1 }), makeFlow({ id: 2 }), makeFlow({ id: 3 })];
    const next = pickNextScheduled(
      flows,
      [makeSchedule({ next_due_at: "2026-12-04T11:00:00Z" }), makeSchedule(), undefined],
      now,
    );
    expect(next).toBeNull();
  });
});
