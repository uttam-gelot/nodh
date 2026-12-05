import { describe, expect, it } from "vitest";

import { driveReading, driveSegments } from "@/features/locations/drive-space";
import type { DriveSpace } from "@/schemas/drive-space";

function drive(overrides: Partial<DriveSpace> = {}): DriveSpace {
  return {
    key: "/Volumes/Archive",
    name: "Archive",
    location_ids: [1],
    connected: true,
    total: 1_000,
    free: 400,
    measured_at: "2026-12-01T00:00:00Z",
    flows: [],
    ...overrides,
  };
}

describe("driveReading", () => {
  it("returns null for a drive that was never measured", () => {
    expect(driveReading(drive({ total: null, free: null, measured_at: null }))).toBeNull();
  });

  it("marks a drive with less than a tenth free as almost full", () => {
    expect(driveReading(drive({ free: 99 }))?.almostFull).toBe(true);
    expect(driveReading(drive({ free: 100 }))?.almostFull).toBe(false);
  });

  it("marks a reading from an unplugged drive as not live", () => {
    expect(driveReading(drive({ connected: false }))?.live).toBe(false);
  });
});

describe("driveSegments", () => {
  const name = (id: number) => `Flow ${id}`;

  it("splits used space into backups and other files, then free space", () => {
    const value = drive({ flows: [{ flow_id: 7, bytes: 450 }] });
    const segments = driveSegments(value, driveReading(value)!, name);

    expect(segments.map((segment) => [segment.label, segment.value])).toEqual([
      ["Flow 7", 450],
      ["Other files", 150],
      ["Free", 400],
    ]);
  });

  it("names the three largest Flows and folds the rest when there are more than four", () => {
    const value = drive({
      flows: [1, 2, 3, 4, 5].map((id) => ({ flow_id: id, bytes: id * 10 })),
    });
    const labels = driveSegments(value, driveReading(value)!, name).map((s) => s.label);

    expect(labels).toEqual(["Flow 5", "Flow 4", "Flow 3", "Other Flows", "Other files", "Free"]);
  });

  it("never shows negative other files when backups exceed the used space", () => {
    const value = drive({ flows: [{ flow_id: 1, bytes: 900 }] });
    const other = driveSegments(value, driveReading(value)!, name).find(
      (segment) => segment.key === "other-files",
    );

    expect(other?.value).toBe(0);
  });
});
