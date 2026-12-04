import { Link } from "react-router-dom";

import {
  useBackupSchedules,
  useDriveSpace,
  usePruneEligibility,
  useVerifyAllSettingsList,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { StatusBadge } from "@/components/ui/status-badge";
import { buildAttentionItems } from "@/features/dashboard/attention";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/**
 * Everything the user can fix, in one list, worst first. Each row has one action. The
 * list is not drawn when it is empty: the status hero already says that all is well.
 */
export function AttentionList({ flows }: { flows: FlowSummary[] }) {
  const cleanup = usePruneEligibility(flows);
  const schedules = useBackupSchedules(flows);
  const verify = useVerifyAllSettingsList(flows);
  const drives = useDriveSpace();
  const items = buildAttentionItems({
    flows,
    cleanup,
    schedules,
    verify,
    drives: drives.data ?? [],
  });

  if (items.length === 0) return null;

  return (
    <section className="dashboard-section" aria-labelledby="dashboard-attention-heading">
      <div className="dashboard-section__header">
        <h2 id="dashboard-attention-heading">
          Needs attention <span className="dashboard-section__count">{items.length}</span>
        </h2>
      </div>
      <ul className="dashboard-attention" role="list">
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
    </section>
  );
}
