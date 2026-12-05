import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { CatalogStats, StatTotal } from "@/schemas/catalog-stats";

/** The catalog numbers of one Flow, as its card shows them. */
export type FlowNumbers = {
  /** Copied to the destination, verified or not. */
  protected: StatTotal;
  /** Share of protected files read back and checked, 0–100, or null with none. */
  verifiedPercent: number | null;
  /** Bytes nodh keeps on the destination, copies of deleted source files included. */
  storedBytes: number;
};

/** The Flow's numbers, or null when the catalog has none for it yet. */
export function flowNumbers(stats: CatalogStats, flowId: number): FlowNumbers | null {
  const flow = stats.flows.find((row) => row.flow_id === flowId);
  if (!flow) return null;
  const files = flow.verified.files + flow.copied.files;
  return {
    protected: { files, bytes: flow.verified.bytes + flow.copied.bytes },
    verifiedPercent: files === 0 ? null : (flow.verified.files / files) * 100,
    storedBytes: flow.verified.bytes + flow.copied.bytes + flow.deleted_from_source.bytes,
  };
}

/** What the Flows that use one Location move through it, by role. */
export type LocationNumbers = {
  /** Flows that back up from here, and what they protect. */
  source: { flows: number; protected: StatTotal };
  /** Flows that back up to here, and what they keep here. */
  destination: { flows: number; storedBytes: number };
};

export function locationNumbers(
  stats: CatalogStats,
  flows: FlowSummary[],
  locationId: number,
): LocationNumbers {
  const numbers: LocationNumbers = {
    source: { flows: 0, protected: { files: 0, bytes: 0 } },
    destination: { flows: 0, storedBytes: 0 },
  };
  for (const flow of flows) {
    const row = flowNumbers(stats, flow.id);
    if (flow.source.id === locationId) {
      numbers.source.flows += 1;
      numbers.source.protected.files += row?.protected.files ?? 0;
      numbers.source.protected.bytes += row?.protected.bytes ?? 0;
    }
    if (flow.destination.id === locationId) {
      numbers.destination.flows += 1;
      numbers.destination.storedBytes += row?.storedBytes ?? 0;
    }
  }
  return numbers;
}
