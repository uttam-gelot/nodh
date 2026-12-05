import { ChevronRight } from "lucide-react";
import { Link } from "react-router-dom";

import { RelativeTime } from "@/features/flows/relative-time";
import {
  formatDuration,
  runFailureReason,
  runKindIcon,
  runKindLabel,
  runStatusLabel,
  runSummary,
} from "@/features/runs/run-text";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { FlowRunSummary } from "@/schemas/flow-runs";

/**
 * The latest operations of every Flow. Each row opens that Flow's Runs tab, where the
 * full history is. The row text comes from the same helpers as the Runs tab, so a run
 * reads the same on both screens.
 */
export function RecentRuns({ runs, flows }: { runs: FlowRunSummary[]; flows: FlowSummary[] }) {
  const names = new Map(flows.map((flow) => [flow.id, flow.name]));

  return (
    <ol className="recent-runs" aria-label="Recent operations">
      {runs.map((run) => {
        const flowName = names.get(run.flow_id) ?? "Removed Flow";
        const title = `${runKindLabel(run.kind)} · ${flowName}`;
        return (
          <li key={run.id}>
            <Link
              className="recent-runs__row"
              to={`/flows/${run.flow_id}?tab=runs`}
              aria-label={`${title}, ${runStatusLabel(run.status)}`}
            >
              <span className={`flow-runs__icon flow-runs__icon--${run.status}`} aria-hidden="true">
                {runKindIcon(run.kind)}
              </span>
              <span className="recent-runs__text">
                <strong>{title}</strong>
                <small data-tone={run.status === "failed" ? "danger" : undefined}>
                  {run.status === "failed" ? runFailureReason(run) : runSummary(run)}
                </small>
              </span>
              <span className="recent-runs__meta">
                <RelativeTime value={run.started_at} />
                <small>{formatDuration(run.started_at, run.finished_at)}</small>
              </span>
              <ChevronRight className="recent-runs__chevron" size={15} aria-hidden="true" />
            </Link>
          </li>
        );
      })}
    </ol>
  );
}
