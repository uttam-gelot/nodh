import type { PruneEligibleFlow } from "@/app/queries";
import type { StatusTone } from "@/components/ui/status-badge";
import { flowFixAction, type VerdictAction } from "@/features/dashboard/dashboard-verdict";
import { getFlowStatus, sortFlowsByAttention } from "@/features/flows/flow-status";
import { formatBytes } from "@/lib/format";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/** One thing on the Dashboard that the user can fix, with the one action that fixes it. */
export type AttentionItem = {
  /** Stable across refreshes, so React keeps the row and does not replay its entrance. */
  id: string;
  tone: StatusTone;
  badge: string;
  title: string;
  reason: string;
  action: VerdictAction;
};

/** A Flow at or above this rank needs the user. Below it, the Flow is safe or running. */
const ATTENTION_RANK = 6;

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

/**
 * Every "do something" item for the Dashboard, worst first. Flow problems come first, in
 * the same order as the Flows page. Cleanup is optional housekeeping, so it comes last.
 */
export function buildAttentionItems({
  flows,
  cleanup,
}: {
  flows: FlowSummary[];
  cleanup: PruneEligibleFlow[];
}): AttentionItem[] {
  const flowItems = sortFlowsByAttention(flows)
    .map((flow) => ({ flow, status: getFlowStatus(flow) }))
    .filter(({ status }) => status.attentionRank >= ATTENTION_RANK)
    .map(({ flow, status }): AttentionItem => ({
      id: `flow-${flow.id}`,
      tone: status.tone,
      badge: status.label,
      title: flow.name,
      reason: status.reason,
      action: flowFixAction(flow),
    }));

  const cleanupItems = cleanup.map(({ flow, preview, olderThanDays }): AttentionItem => ({
    id: `cleanup-${flow.id}`,
    tone: "neutral",
    badge: "Cleanup ready",
    title: flow.name,
    reason: `${plural(preview.candidate_count, "deleted file")} older than ${plural(olderThanDays, "day")} · ${formatBytes(preview.bytes_recoverable)} recoverable`,
    action: { label: "Review", to: `/flows/${flow.id}?tab=settings` },
  }));

  return [...flowItems, ...cleanupItems];
}
