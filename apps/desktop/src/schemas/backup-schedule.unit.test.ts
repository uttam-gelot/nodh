import { describe, expect, it } from "vitest";

import { backupScheduleSettingsSchema, scheduleJobStatusSchema } from "@/schemas/backup-schedule";

function settings(overrides: Record<string, unknown> = {}) {
  return {
    flow_override: "24",
    location_override: null,
    global_value: null,
    effective_hours: 24,
    effective_source: "flow",
    last_attempt_at: "2026-12-01T08:00:00Z",
    next_due_at: "2026-12-02T08:00:00Z",
    present: true,
    ...overrides,
  };
}

describe("backupScheduleSettingsSchema", () => {
  it("accepts a native payload", () => {
    expect(backupScheduleSettingsSchema.parse(settings())).toEqual(settings());
  });

  it("accepts a schedule that is off everywhere", () => {
    const off = settings({
      flow_override: null,
      effective_hours: null,
      effective_source: "default",
      next_due_at: null,
    });
    expect(backupScheduleSettingsSchema.parse(off)).toEqual(off);
  });

  it("rejects an interval of zero or above one leap year", () => {
    expect(backupScheduleSettingsSchema.safeParse(settings({ effective_hours: 0 })).success).toBe(
      false,
    );
    expect(
      backupScheduleSettingsSchema.safeParse(settings({ effective_hours: 8785 })).success,
    ).toBe(false);
  });
});

describe("scheduleJobStatusSchema", () => {
  it("rejects an unknown state", () => {
    expect(scheduleJobStatusSchema.safeParse({ state: "installed" }).success).toBe(false);
  });
});
