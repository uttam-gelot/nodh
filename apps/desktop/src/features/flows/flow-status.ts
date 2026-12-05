import type { StatusTone } from "@/components/ui/status-badge";
import { reachabilityCopy } from "@/features/flows/flow-location";
import { grantAccessHint } from "@/lib/platform";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";

export type FlowStatus = {
  tone: StatusTone;
  label: string;
  reason: string;
  attentionRank: number;
};

/** A full sentence that names the Location and what the user can do about it. */
function unreachableReason(role: "Source" | "Destination", location: LocationSummary) {
  if (location.reachability === "missing_drive") {
    return `${role} ${location.name} is not connected. Connect it to back up.`;
  }
  if (location.reachability === "missing_folder") {
    return `${role} folder for ${location.name} was not found at ${location.target}.`;
  }
  if (location.reachability === "needs_access") {
    return `nodh cannot open ${role.toLowerCase()} ${location.name}. ${grantAccessHint()}`;
  }
  return `${role} ${location.name} cannot be reached.`;
}

export function getFlowStatus(flow: FlowSummary): FlowStatus {
  if (flow.destination.reachability !== "reachable") {
    return {
      tone: "missing",
      label: reachabilityCopy(flow.destination),
      reason: unreachableReason("Destination", flow.destination),
      attentionRank: 10,
    };
  }
  if (flow.source.reachability !== "reachable") {
    return {
      tone: "missing",
      label: reachabilityCopy(flow.source),
      reason: unreachableReason("Source", flow.source),
      attentionRank: 9,
    };
  }
  if (flow.last_run_status === "failed") {
    return {
      tone: "failed",
      label: "Failed",
      reason: "The last backup did not complete.",
      attentionRank: 8,
    };
  }
  if (flow.last_run_status === "interrupted") {
    return {
      tone: "needs-backup",
      label: "Interrupted",
      reason: "The last backup stopped before it finished.",
      attentionRank: 7,
    };
  }
  if (flow.last_run_status === "running") {
    return {
      tone: "running",
      label: "Running",
      reason: "Backup is currently running.",
      attentionRank: 2,
    };
  }
  if (flow.last_run_status === "complete") {
    return {
      tone: "safe",
      label: "Last backup complete",
      reason: "The last backup completed.",
      attentionRank: 0,
    };
  }
  return {
    tone: "neutral",
    label: "No backup yet",
    reason: "This Flow has not run yet.",
    attentionRank: 6,
  };
}

/**
 * Outcome of the most recent run only. Unlike {@link getFlowStatus}, it ignores whether the
 * Locations are reachable now, so "Latest backup" never shows a drive state as a run result.
 */
export function getLastRunStatus(flow: FlowSummary): Pick<FlowStatus, "tone" | "label"> {
  switch (flow.last_run_status) {
    case "complete":
      return { tone: "safe", label: "Complete" };
    case "failed":
      return { tone: "failed", label: "Failed" };
    case "interrupted":
      return { tone: "needs-backup", label: "Interrupted" };
    case "running":
      return { tone: "running", label: "Running" };
    default:
      return { tone: "neutral", label: "No backup yet" };
  }
}

export function sortFlowsByAttention(flows: FlowSummary[]) {
  return [...flows].sort((left, right) => {
    const rankDelta = getFlowStatus(right).attentionRank - getFlowStatus(left).attentionRank;
    if (rankDelta !== 0) return rankDelta;

    const leftTime = left.last_run_at ? new Date(left.last_run_at).getTime() : 0;
    const rightTime = right.last_run_at ? new Date(right.last_run_at).getTime() : 0;
    return rightTime - leftTime;
  });
}

export type SafetySummary = {
  tone: StatusTone;
  label: string;
};

/**
 * One-line answer to "am I safe?" for the sidebar. It must never claim more safety than
 * the Flow statuses support, so any Flow that is not safe wins over the safe ones.
 */
export function summarizeSafety(flows: FlowSummary[]): SafetySummary {
  if (flows.length === 0) {
    return { tone: "neutral", label: "No Flows yet" };
  }
  const statuses = flows.map(getFlowStatus);
  const attention = statuses.filter(
    (status) => status.tone !== "safe" && status.tone !== "running",
  ).length;
  if (attention > 0) {
    return {
      tone: statuses.some((status) => status.tone === "failed" || status.tone === "missing")
        ? "failed"
        : "needs-backup",
      label: attention === 1 ? "1 Flow needs attention" : `${attention} Flows need attention`,
    };
  }
  if (statuses.some((status) => status.tone === "running")) {
    return { tone: "running", label: "Backup running" };
  }
  return {
    tone: "safe",
    label: flows.length === 1 ? "1 Flow backed up" : `All ${flows.length} Flows backed up`,
  };
}
