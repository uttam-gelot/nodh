import { describe, expect, it } from "vitest";

import { formatRelativeTime } from "@/lib/format";

const now = Date.parse("2026-08-21T12:00:00Z");

describe("formatRelativeTime", () => {
  it("says just now for the last minute", () => {
    expect(formatRelativeTime("2026-08-21T11:59:30Z", now)).toBe("just now");
  });

  it("counts hours and days in the past", () => {
    expect(formatRelativeTime("2026-08-21T09:00:00Z", now)).toBe("3 hours ago");
    expect(formatRelativeTime("2026-08-20T12:00:00Z", now)).toBe("yesterday");
    expect(formatRelativeTime("2026-08-07T12:00:00Z", now)).toBe("2 weeks ago");
  });

  it("returns null for a timestamp that does not parse", () => {
    expect(formatRelativeTime("not a date", now)).toBeNull();
  });
});
