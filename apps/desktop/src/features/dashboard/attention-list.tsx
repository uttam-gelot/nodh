import { Link } from "react-router-dom";

import {
  useBackupSchedules,
  useDriveSpace,
  usePruneEligibility,
  useVerifyAllSettingsList,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { StatusBadge } from "@/components/ui/status-badge";
import { buildAttentionItems, type AttentionItem } from "@/features/dashboard/attention";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/** Everything the user can fix, worst first, from every source the Dashboard reads. */
export function useAttentionItems(flows: FlowSummary[]): AttentionItem[] {
  const cleanup = usePruneEligibility(flows);
  const schedules = useBackupSchedules(flows);
  const verify = useVerifyAllSettingsList(flows);
  const drives = useDriveSpace();
  return buildAttentionItems({
    flows,
    cleanup,
    schedules,
    verify,
    drives: drives.data ?? [],
  });
}

/**
 * The rows under the status hero. Each row names one problem and has one action. The
 * hero draws them in its own card, so one problem never shows twice on the Dashboard.
 */
export function AttentionRows({ items }: { items: AttentionItem[] }) {
  return (
    <ul className="dashboard-attention" aria-label="Needs attention">
      {items.map((item) => (
        <li key={item.id} className="dashboard-attention__item">
          <StatusBadge tone={item.tone}>{item.badge}</StatusBadge>
          <span className="dashboard-attention__text">
            <strong>{item.title}</strong>
            <small>{item.reason}</small>
          </span>
          <Button asChild variant="secondary" size="small">
            <Link to={item.action.to} aria-label={`${item.action.label}: ${item.title}`}>
              {item.action.label}
            </Link>
          </Button>
        </li>
      ))}
    </ul>
  );
}
