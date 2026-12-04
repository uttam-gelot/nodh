import type { PruneEligibleFlow } from "@/app/queries";
import type { StatusTone } from "@/components/ui/status-badge";
import { flowFixAction, type VerdictAction } from "@/features/dashboard/dashboard-verdict";
import { getFlowStatus, sortFlowsByAttention } from "@/features/flows/flow-status";
import { driveReading, freeText } from "@/features/locations/drive-space";
import { formatBytes, formatRelativeTime } from "@/lib/format";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { VerifyAllSettings } from "@/schemas/backup-operation";
import type { BackupScheduleSettings } from "@/schemas/backup-schedule";
import type { DriveSpace } from "@/schemas/drive-space";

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

/**
 * How long past its time a scheduled backup may be before it counts as overdue. The OS
 * job starts on the hour and a backup may wait for the computer to wake, so a backup a
 * few minutes late is normal.
 */
export const OVERDUE_GRACE_MS = 2 * 60 * 60 * 1000;

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

/** When a scheduled backup was due, if that time passed more than the grace ago. */
function overdueSince(schedule: BackupScheduleSettings | undefined, now: Date): string | null {
  const due = schedule?.next_due_at;
  if (!due) return null;
  const time = Date.parse(due);
  if (Number.isNaN(time) || now.getTime() - time <= OVERDUE_GRACE_MS) return null;
  return formatRelativeTime(due, now.getTime());
}

/** Inputs for {@link buildAttentionItems}. Lists are in the order of `flows`. */
export type AttentionInput = {
  flows: FlowSummary[];
  cleanup: PruneEligibleFlow[];
  schedules?: (BackupScheduleSettings | undefined)[];
  verify?: (VerifyAllSettings | undefined)[];
  drives?: DriveSpace[];
  now?: Date;
};

/**
 * Every "do something" item for the Dashboard, worst first:
 *
 * 1. Flow problems, in the same order as the Flows page. A Flow whose drive is not
 *    connected says so when its scheduled backup is also overdue.
 * 2. Scheduled backups that are overdue.
 * 3. Drives that are almost full.
 * 4. Flows whose copies were never verified, or whose full verify is overdue.
 * 5. Cleanup, which is optional housekeeping.
 *
 * A Flow shows at most once in groups 1 and 2, so the list never repeats one problem.
 */
export function buildAttentionItems({
  flows,
  cleanup,
  schedules = [],
  verify = [],
  drives = [],
  now = new Date(),
}: AttentionInput): AttentionItem[] {
  const indexOf = new Map(flows.map((flow, index) => [flow.id, index]));
  const overdue = (flow: FlowSummary) => overdueSince(schedules[indexOf.get(flow.id) ?? -1], now);

  const flowItems = sortFlowsByAttention(flows)
    .map((flow) => ({ flow, status: getFlowStatus(flow) }))
    .filter(({ status }) => status.attentionRank >= ATTENTION_RANK)
    .map(({ flow, status }): AttentionItem => {
      const dueAgo = status.tone === "missing" ? overdue(flow) : null;
      return {
        id: `flow-${flow.id}`,
        tone: status.tone,
        badge: status.label,
        title: flow.name,
        reason: dueAgo ? `${status.reason} A backup was due ${dueAgo}.` : status.reason,
        action: flowFixAction(flow),
      };
    });
  const listed = new Set(flowItems.map((item) => item.id));
  const calm = flows.filter(
    (flow) => !listed.has(`flow-${flow.id}`) && flow.last_run_status !== "running",
  );

  const overdueItems = calm.flatMap((flow): AttentionItem[] => {
    const dueAgo = overdue(flow);
    if (!dueAgo) return [];
    return [
      {
        id: `overdue-${flow.id}`,
        tone: "needs-backup",
        badge: "Overdue",
        title: flow.name,
        reason: `The scheduled backup was due ${dueAgo} and did not run.`,
        action: { label: "Open Flow", to: `/flows/${flow.id}` },
      },
    ];
  });

  const driveItems = drives.flatMap((drive): AttentionItem[] => {
    const reading = driveReading(drive);
    if (!reading?.almostFull) return [];
    return [
      {
        id: `drive-full-${drive.location_id}`,
        tone: "needs-backup",
        badge: "Almost full",
        title: drive.name,
        reason: `${freeText(reading)}. New backups may not fit.`,
        action: { label: "Review Location", to: "/locations" },
      },
    ];
  });

  const verifyItems = calm.flatMap((flow): AttentionItem[] => {
    const settings = verify[indexOf.get(flow.id) ?? -1];
    if (!settings || flow.last_run_at === null) return [];
    const action = { label: "Open Flow", to: `/flows/${flow.id}` };
    if (settings.last_full_verify_at === null) {
      return [
        {
          id: `verify-${flow.id}`,
          tone: "neutral",
          badge: "Never verified",
          title: flow.name,
          reason: "No full verify has checked these copies against the source yet.",
          action,
        },
      ];
    }
    if (!settings.due) return [];
    const ago = formatRelativeTime(settings.last_full_verify_at, now.getTime());
    return [
      {
        id: `verify-${flow.id}`,
        tone: "neutral",
        badge: "Verify due",
        title: flow.name,
        reason: `The last full verify was ${ago ?? "too long ago"}. One is due.`,
        action,
      },
    ];
  });

  const cleanupItems = cleanup.map(({ flow, preview, olderThanDays }): AttentionItem => ({
    id: `cleanup-${flow.id}`,
    tone: "neutral",
    badge: "Cleanup ready",
    title: flow.name,
    reason: `${plural(preview.candidate_count, "deleted file")} older than ${plural(olderThanDays, "day")} · ${formatBytes(preview.bytes_recoverable)} recoverable`,
    action: { label: "Review", to: `/flows/${flow.id}?tab=settings` },
  }));

  return [...flowItems, ...overdueItems, ...driveItems, ...verifyItems, ...cleanupItems];
}
