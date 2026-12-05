import type { Segment } from "@/components/ui/segment-bar";
import { formatBytes } from "@/lib/format";
import type { DriveSpace } from "@/schemas/drive-space";

/** Below this share of free space a drive is "almost full". */
export const ALMOST_FULL_RATIO = 0.1;

/** Flows named one by one in the bar. More than this fold into "Other Flows". */
const MAX_NAMED_FLOWS = 4;

/** Steps of the brand color, one per named Flow, darkest first. */
const FLOW_SHADES = [100, 72, 52, 36].map(
  (percent) => `color-mix(in oklab, var(--primary) ${percent}%, var(--surface))`,
);

/** A measured drive: how much is free, and whether that reading is live. */
export type DriveReading = {
  total: number;
  free: number;
  measuredAt: string;
  live: boolean;
  almostFull: boolean;
};

/** The drive's reading, or null when it was never measured. */
export function driveReading(drive: DriveSpace): DriveReading | null {
  if (drive.total === null || drive.free === null || drive.measured_at === null) return null;
  return {
    total: drive.total,
    free: drive.free,
    measuredAt: drive.measured_at,
    live: drive.connected,
    almostFull: drive.total > 0 && drive.free / drive.total < ALMOST_FULL_RATIO,
  };
}

/**
 * C2: the drive split into nodh's copies by Flow, everything else on it, and free space.
 * Flows with the most data get a name and link to their Flow. The rest fold into one
 * part, so the bar never needs a fifth shade.
 */
export function driveSegments(
  drive: DriveSpace,
  reading: DriveReading,
  flowName: (flowId: number) => string,
): Segment[] {
  const flows = drive.flows.filter((flow) => flow.bytes > 0).sort((a, b) => b.bytes - a.bytes);
  const named = flows.length > MAX_NAMED_FLOWS ? flows.slice(0, MAX_NAMED_FLOWS - 1) : flows;
  const folded = flows.slice(named.length).reduce((sum, flow) => sum + flow.bytes, 0);
  const used = Math.max(reading.total - reading.free, 0);
  const backups = flows.reduce((sum, flow) => sum + flow.bytes, 0);

  const segments: Segment[] = named.map((flow, index) => ({
    key: `flow-${flow.flow_id}`,
    label: flowName(flow.flow_id),
    value: flow.bytes,
    color: FLOW_SHADES[index] ?? FLOW_SHADES[FLOW_SHADES.length - 1]!,
    detail: formatBytes(flow.bytes),
    to: `/flows/${flow.flow_id}`,
  }));
  if (folded > 0) {
    segments.push({
      key: "other-flows",
      label: "Other Flows",
      value: folded,
      color: FLOW_SHADES[FLOW_SHADES.length - 1]!,
      detail: formatBytes(folded),
    });
  }
  const otherFiles = Math.max(used - backups, 0);
  segments.push(
    {
      key: "other-files",
      label: "Other files",
      value: otherFiles,
      color: "var(--border-strong)",
      detail: formatBytes(otherFiles),
    },
    {
      key: "free",
      label: "Free",
      value: reading.free,
      color: "var(--muted)",
      detail: formatBytes(reading.free),
    },
  );
  return segments;
}

/** "120 GB free of 2 TB". */
export function freeText(reading: DriveReading) {
  return `${formatBytes(reading.free)} free of ${formatBytes(reading.total)}`;
}
