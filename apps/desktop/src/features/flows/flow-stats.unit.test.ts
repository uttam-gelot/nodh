import { describe, expect, it } from "vitest";

import { flowNumbers, locationNumbers } from "@/features/flows/flow-stats";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { CatalogStats } from "@/schemas/catalog-stats";

const total = (files: number, bytes: number) => ({ files, bytes });

const stats: CatalogStats = {
  flows: [
    {
      flow_id: 1,
      verified: total(1, 100),
      copied: total(3, 300),
      pending: total(9, 900),
      failed: total(0, 0),
      deleted_from_source: total(2, 50),
    },
    {
      flow_id: 2,
      verified: total(0, 0),
      copied: total(2, 20),
      pending: total(0, 0),
      failed: total(0, 0),
      deleted_from_source: total(0, 0),
    },
  ],
  categories: [],
  last_verified_at: null,
};

function flow(id: number, sourceId: number, destinationId: number) {
  return { id, source: { id: sourceId }, destination: { id: destinationId } } as FlowSummary;
}

describe("flowNumbers", () => {
  it("counts copied files as protected and kept copies as stored", () => {
    expect(flowNumbers(stats, 1)).toEqual({
      protected: total(4, 400),
      verifiedPercent: 25,
      storedBytes: 450,
    });
  });

  it("has no numbers for a Flow the catalog does not know", () => {
    expect(flowNumbers(stats, 9)).toBeNull();
  });
});

describe("locationNumbers", () => {
  it("sums every Flow that reads from or writes to the Location", () => {
    const flows = [flow(1, 10, 20), flow(2, 11, 20)];
    expect(locationNumbers(stats, flows, 20)).toEqual({
      source: { flows: 0, protected: total(0, 0) },
      destination: { flows: 2, storedBytes: 470 },
    });
    expect(locationNumbers(stats, flows, 10).source).toEqual({
      flows: 1,
      protected: total(4, 400),
    });
  });
});
