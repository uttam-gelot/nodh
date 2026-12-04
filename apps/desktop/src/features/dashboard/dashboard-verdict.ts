import type { StatusTone } from "@/components/ui/status-badge";
import { getFlowStatus, sortFlowsByAttention, summarizeSafety } from "@/features/flows/flow-status";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { BackupScheduleSettings } from "@/schemas/backup-schedule";

/** Where the hero sends the user to fix the worst problem. */
export type VerdictAction = { label: string; to: string };

/**
 * The Dashboard's answer to "am I safe?". The tone and the count come from
 * {@link summarizeSafety}, the same function the sidebar uses, so the two never disagree.
 */
export type DashboardVerdict =
  | {
      kind: "attention";
      tone: StatusTone;
      title: string;
      worst: FlowSummary;
      reason: string;
      action: VerdictAction;
    }
  | { kind: "running"; tone: StatusTone; title: string; running: FlowSummary[] }
  | { kind: "safe"; tone: StatusTone; title: string; latestRunAt: string | null };

/** The fix for one Flow: a missing Location is fixed on Locations, all else in the Flow. */
export function flowFixAction(flow: FlowSummary): VerdictAction {
  return getFlowStatus(flow).tone === "missing"
    ? { label: "Review Location", to: "/locations" }
    : { label: "Open Flow", to: `/flows/${flow.id}` };
}

function latestRunAt(flows: FlowSummary[]) {
  return flows.reduce<string | null>((latest, flow) => {
    if (!flow.last_run_at) return latest;
    if (!latest) return flow.last_run_at;
    return Date.parse(flow.last_run_at) > Date.parse(latest) ? flow.last_run_at : latest;
  }, null);
}

/** Worst state first: a Flow that needs the user beats a run, and a run beats safe. */
export function getDashboardVerdict(flows: FlowSummary[]): DashboardVerdict {
  const summary = summarizeSafety(flows);

  if (summary.tone === "failed" || summary.tone === "needs-backup") {
    const [worst] = sortFlowsByAttention(flows);
    if (worst) {
      return {
        kind: "attention",
        tone: summary.tone,
        title: summary.label,
        worst,
        reason: getFlowStatus(worst).reason,
        action: flowFixAction(worst),
      };
    }
  }

  if (summary.tone === "running") {
    const running = flows.filter((flow) => flow.last_run_status === "running");
    const [first] = running;
    return {
      kind: "running",
      tone: "running",
      title:
        running.length === 1 && first
          ? `Backing up ${first.name}`
          : `Backing up ${running.length} Flows`,
      running,
    };
  }

  return {
    kind: "safe",
    tone: "safe",
    title: "Everything is backed up",
    latestRunAt: latestRunAt(flows),
  };
}

/**
 * The scheduled backup that starts next, across all Flows. A time that has passed is
 * not "next": it is overdue, and the attention list reports it.
 */
export function pickNextScheduled(
  flows: FlowSummary[],
  schedules: (BackupScheduleSettings | undefined)[],
  now: Date,
): { flow: FlowSummary; at: Date } | null {
  let next: { flow: FlowSummary; at: Date } | null = null;
  flows.forEach((flow, index) => {
    const due = schedules[index]?.next_due_at;
    if (!due) return;
    const at = new Date(due);
    if (Number.isNaN(at.getTime()) || at <= now) return;
    if (!next || at < next.at) next = { flow, at };
  });
  return next;
}
