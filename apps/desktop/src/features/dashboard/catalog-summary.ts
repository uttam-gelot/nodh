import type { CatalogStats, FileCategory, StatTotal } from "@/schemas/catalog-stats";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";

function sum(totals: StatTotal[]): StatTotal {
  return totals.reduce(
    (total, next) => ({ files: total.files + next.files, bytes: total.bytes + next.bytes }),
    { files: 0, bytes: 0 },
  );
}

/** File states, summed over every Flow. */
export function totalByState(stats: CatalogStats) {
  const pick = (key: "verified" | "copied" | "pending" | "failed" | "deleted_from_source") =>
    sum(stats.flows.map((flow) => flow[key]));
  const verified = pick("verified");
  const copied = pick("copied");
  return {
    verified,
    copied,
    pending: pick("pending"),
    failed: pick("failed"),
    deletedFromSource: pick("deleted_from_source"),
    /** Safe at the destination: copied, verified or not. */
    protected: sum([verified, copied]),
  };
}

/** Share of protected files that were read back and checked, 0–100, or null with none. */
export function verifiedPercent(stats: CatalogStats): number | null {
  const totals = totalByState(stats);
  if (totals.protected.files === 0) return null;
  return (totals.verified.files / totals.protected.files) * 100;
}

/**
 * Rounds down, so 99.97% reads "99%" and never "100%" while a file is unchecked. A
 * share above zero reads at least "<1%", never "0%".
 */
export function formatPercent(value: number) {
  if (value > 0 && value < 1) return "<1%";
  return `${Math.floor(value)}%`;
}

/** Destination Locations of every Flow, once each, and which are not connected. */
export function destinationDrives(flows: FlowSummary[]) {
  const byId = new Map<number, LocationSummary>();
  for (const flow of flows) byId.set(flow.destination.id, flow.destination);
  const all = [...byId.values()];
  const missing = all.filter((location) => location.reachability !== "reachable");
  return { total: all.length, connected: all.length - missing.length, missing };
}

export const CATEGORY_LABELS: Record<FileCategory, string> = {
  photos: "Photos",
  videos: "Videos",
  documents: "Documents",
  music: "Music",
  code: "Code",
  archives: "Archives",
  other: "Other",
};
