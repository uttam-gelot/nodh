import { describe, expect, it } from "vitest";

import {
  destinationDrives,
  formatPercent,
  totalByState,
  verifiedPercent,
} from "@/features/dashboard/catalog-summary";
import type { CatalogStats } from "@/schemas/catalog-stats";

import { makeFlow, makeLocation } from "../../../test/fixtures/flows";

const zero = { files: 0, bytes: 0 };

function flowStats(id: number, verified: number, copied: number) {
  return {
    flow_id: id,
    verified: { files: verified, bytes: verified * 10 },
    copied: { files: copied, bytes: copied * 10 },
    pending: zero,
    failed: { files: 1, bytes: 5 },
    deleted_from_source: zero,
  };
}

const stats: CatalogStats = {
  flows: [flowStats(1, 90, 5), flowStats(2, 4, 1)],
  categories: [],
  last_verified_at: null,
};

describe("catalog summary", () => {
  it("adds states over every Flow and counts copied files as protected", () => {
    const totals = totalByState(stats);
    expect(totals.protected).toEqual({ files: 100, bytes: 1000 });
    expect(totals.failed).toEqual({ files: 2, bytes: 10 });
    expect(verifiedPercent(stats)).toBe(94);
  });

  it("has no verified share when nothing is protected", () => {
    expect(verifiedPercent({ ...stats, flows: [] })).toBeNull();
  });

  it("never rounds an unchecked file up to 100% or a checked one down to 0%", () => {
    expect(formatPercent(99.97)).toBe("99%");
    expect(formatPercent(0.2)).toBe("<1%");
    expect(formatPercent(0)).toBe("0%");
    expect(formatPercent(100)).toBe("100%");
  });

  it("counts each destination once and lists the ones not connected", () => {
    const drive = makeLocation({ id: 7, name: "T7", reachability: "reachable" });
    const hdd = makeLocation({ id: 8, name: "Old HDD", reachability: "missing_drive" });
    const drives = destinationDrives([
      makeFlow({ id: 1, destination: drive }),
      makeFlow({ id: 2, destination: drive }),
      makeFlow({ id: 3, destination: hdd }),
    ]);
    expect(drives).toMatchObject({ total: 2, connected: 1 });
    expect(drives.missing.map((location) => location.name)).toEqual(["Old HDD"]);
  });
});
