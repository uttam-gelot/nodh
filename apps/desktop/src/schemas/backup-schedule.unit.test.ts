import { describe, expect, it } from "vitest";

import {
  backupScheduleSettingsSchema,
  formatBackupSchedule,
  parseBackupSchedule,
  scheduleConditionsSchema,
  scheduleJobStatusSchema,
} from "@/schemas/backup-schedule";

function settings(overrides: Record<string, unknown> = {}) {
  return {
    flow_override: "daily:21",
    location_override: null,
    global_value: null,
    effective: "daily:21",
    effective_source: "flow",
    last_attempt_at: "2026-12-01T08:00:00Z",
    next_due_at: "2026-12-02T08:00:00Z",
    present: true,
    conditions: { skip_on_battery: true, catch_up: true },
    inherited_conditions: { skip_on_battery: false, catch_up: true },
    ...overrides,
  };
}

describe("parseBackupSchedule", () => {
  it("reads each form and writes it back the same", () => {
    for (const text of [
      "off",
      "every:6",
      "daily:0",
      "daily:23",
      "weekly:mon,thu:9",
      "weekly:mon,tue,wed,thu,fri,sat,sun:21",
      "connect:24",
    ]) {
      const parsed = parseBackupSchedule(text);
      expect(parsed, text).not.toBeNull();
      expect(formatBackupSchedule(parsed!)).toBe(text);
    }
  });

  it("puts weekdays in Monday-first order", () => {
    expect(parseBackupSchedule("weekly:sun,mon:7")).toEqual({
      kind: "weekly",
      days: ["mon", "sun"],
      hour: 7,
    });
  });

  it("returns null for text nodh rejects", () => {
    for (const bad of [
      "",
      "6",
      "Off",
      "every:0",
      "every:8785",
      "every:1.5",
      "daily:24",
      "weekly::9",
      "weekly:monday:9",
      "weekly:mon",
      "connect:",
      "hourly:1",
    ]) {
      expect(parseBackupSchedule(bad), bad).toBeNull();
    }
  });
});

describe("backupScheduleSettingsSchema", () => {
  it("accepts a native payload", () => {
    expect(backupScheduleSettingsSchema.parse(settings())).toEqual(settings());
  });

  it("accepts a schedule that is off everywhere", () => {
    const off = settings({
      flow_override: null,
      effective: null,
      effective_source: "default",
      next_due_at: null,
    });
    expect(backupScheduleSettingsSchema.parse(off)).toEqual(off);
  });
});

describe("scheduleConditionsSchema", () => {
  it("needs both flags", () => {
    expect(scheduleConditionsSchema.safeParse({ skip_on_battery: true }).success).toBe(false);
    expect(
      scheduleConditionsSchema.safeParse({ skip_on_battery: true, catch_up: false }).success,
    ).toBe(true);
  });
});

describe("scheduleJobStatusSchema", () => {
  it("rejects an unknown state", () => {
    expect(scheduleJobStatusSchema.safeParse({ state: "installed" }).success).toBe(false);
  });
});
