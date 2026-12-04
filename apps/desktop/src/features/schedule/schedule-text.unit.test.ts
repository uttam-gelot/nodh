import { describe, expect, it } from "vitest";

import {
  conditionsText,
  daysText,
  gapText,
  intervalText,
  scheduleText,
  upcomingRuns,
} from "@/features/schedule/schedule-text";

/** Wed 3 Dec 2025, 14:20 local time. */
const NOW = new Date(2025, 11, 3, 14, 20);

describe("daysText", () => {
  it("names common sets of days", () => {
    expect(daysText(["mon", "tue", "wed", "thu", "fri"])).toBe("Weekdays");
    expect(daysText(["sun", "sat"])).toBe("Weekends");
    expect(daysText(["mon", "tue", "wed", "thu", "fri", "sat", "sun"])).toBe("Every day");
  });

  it("lists other days in week order", () => {
    expect(daysText(["fri", "mon", "wed"])).toBe("Mon, Wed and Fri");
    expect(daysText(["tue"])).toBe("Tuesdays");
  });
});

describe("intervalText and gapText", () => {
  it("say hours or whole days", () => {
    expect(intervalText(1)).toBe("Every hour");
    expect(intervalText(6)).toBe("Every 6 hours");
    expect(intervalText(48)).toBe("Every 2 days");
    expect(gapText(24)).toBe("Once a day");
    expect(gapText(168)).toBe("Once a week");
    expect(gapText(72)).toBe("Once every 3 days");
  });
});

describe("scheduleText", () => {
  it("names each kind", () => {
    expect(scheduleText({ kind: "off" })).toBe("Manually");
    expect(scheduleText({ kind: "every", hours: 12 })).toBe("Every 12 hours");
    expect(scheduleText({ kind: "connect", minGapHours: 24 })).toBe(
      "When the drive connects, once a day at most",
    );
    expect(scheduleText({ kind: "weekly", days: ["sat", "sun"], hour: 9 })).toMatch(
      /^Weekends at /,
    );
  });
});

describe("conditionsText", () => {
  const conditions = { skip_on_battery: true, catch_up: false };

  it("mentions catch-up only for a set time", () => {
    expect(conditionsText({ kind: "daily", hour: 3 }, conditions)).toEqual([
      "Waits for power on battery.",
      "A missed time waits for the next one.",
    ]);
    expect(conditionsText({ kind: "every", hours: 6 }, conditions)).toEqual([
      "Waits for power on battery.",
    ]);
    expect(conditionsText({ kind: "off" }, conditions)).toEqual([]);
  });
});

describe("upcomingRuns", () => {
  it("gives the next set times on the chosen days", () => {
    const runs = upcomingRuns(
      { kind: "weekly", days: ["mon", "wed"], hour: 9 },
      { now: NOW, lastAttempt: null },
    );
    // Wednesday 9:00 has passed, so the first run is next Monday.
    expect(runs).toEqual([
      new Date(2025, 11, 8, 9),
      new Date(2025, 11, 10, 9),
      new Date(2025, 11, 15, 9),
    ]);
  });

  it("includes today when the time is still ahead", () => {
    const runs = upcomingRuns({ kind: "daily", hour: 21 }, { now: NOW, lastAttempt: null }, 2);
    expect(runs).toEqual([new Date(2025, 11, 3, 21), new Date(2025, 11, 4, 21)]);
  });

  it("rounds an interval up to the next local hour", () => {
    const lastAttempt = new Date(2025, 11, 3, 10, 40);
    const runs = upcomingRuns({ kind: "every", hours: 6 }, { now: NOW, lastAttempt }, 2);
    expect(runs).toEqual([new Date(2025, 11, 3, 17), new Date(2025, 11, 3, 23)]);
  });

  it("starts an overdue interval at the next hour", () => {
    const lastAttempt = new Date(2025, 11, 1, 8);
    const [first] = upcomingRuns({ kind: "every", hours: 6 }, { now: NOW, lastAttempt });
    expect(first).toEqual(new Date(2025, 11, 3, 15));
  });

  it("has no fixed times for manual or drive-connect schedules", () => {
    expect(upcomingRuns({ kind: "off" }, { now: NOW, lastAttempt: null })).toEqual([]);
    expect(
      upcomingRuns({ kind: "connect", minGapHours: 24 }, { now: NOW, lastAttempt: null }),
    ).toEqual([]);
  });
});
