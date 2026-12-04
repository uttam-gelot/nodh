import { CheckCircle2, LoaderCircle, TriangleAlert } from "lucide-react";
import { Link } from "react-router-dom";

import { useBackupSchedules } from "@/app/queries";
import { Button } from "@/components/ui/button";
import {
  getDashboardVerdict,
  pickNextScheduled,
  type DashboardVerdict,
} from "@/features/dashboard/dashboard-verdict";
import { RelativeTime } from "@/features/flows/relative-time";
import { runTimeText } from "@/features/schedule/schedule-text";
import type { FlowSummary } from "@/schemas/app-bootstrap";

function VerdictIcon({ verdict }: { verdict: DashboardVerdict }) {
  const props = { size: 22, "aria-hidden": true } as const;
  if (verdict.kind === "running")
    return <LoaderCircle className="dashboard-hero__spin" {...props} />;
  if (verdict.kind === "attention") return <TriangleAlert {...props} />;
  return <CheckCircle2 {...props} />;
}

function plural(count: number, singular: string) {
  return `${count} ${count === 1 ? singular : `${singular}s`}`;
}

function NextBackupLine({ flows }: { flows: FlowSummary[] }) {
  const schedules = useBackupSchedules(flows);
  const now = new Date();
  const next = pickNextScheduled(flows, schedules, now);
  if (!next) return <p>No backup is scheduled. Set a schedule in a Flow's Settings.</p>;
  return (
    <p>
      Next backup: <strong>{next.flow.name}</strong>, {runTimeText(next.at, now)}
    </p>
  );
}

function VerdictDetail({ verdict, flows }: { verdict: DashboardVerdict; flows: FlowSummary[] }) {
  switch (verdict.kind) {
    case "attention":
      return (
        <p>
          <strong>{verdict.worst.name}</strong>: {verdict.reason}
        </p>
      );
    case "running":
      return <p>Progress shows under Running now. Other Flows stay as they are.</p>;
    case "safe":
      return (
        <>
          <p>
            {plural(flows.length, "Flow")}.{" "}
            {verdict.latestRunAt ? (
              <>
                Latest backup <RelativeTime value={verdict.latestRunAt} />.
              </>
            ) : null}
          </p>
          <NextBackupLine flows={flows} />
        </>
      );
  }
}

/**
 * The first thing on the Dashboard: one sentence that says whether the backups are safe,
 * the reason when they are not, and the one action that fixes the worst problem.
 *
 * The content is keyed on the verdict kind, so a change of state replays a short fade
 * and the user sees that something changed. A refresh with the same state does not.
 */
export function StatusHero({ flows }: { flows: FlowSummary[] }) {
  const verdict = getDashboardVerdict(flows);

  return (
    <section
      className={`dashboard-hero dashboard-hero--${verdict.tone}`}
      aria-labelledby="dashboard-hero-title"
    >
      <div className="dashboard-hero__body" key={verdict.kind}>
        <span className="dashboard-hero__icon">
          <VerdictIcon verdict={verdict} />
        </span>
        <div className="dashboard-hero__text" role="status" aria-atomic="true">
          <h2 id="dashboard-hero-title">{verdict.title}</h2>
          <VerdictDetail verdict={verdict} flows={flows} />
        </div>
      </div>
      {verdict.kind === "attention" ? (
        <Button asChild variant="secondary">
          <Link to={verdict.action.to}>{verdict.action.label}</Link>
        </Button>
      ) : null}
    </section>
  );
}
