import { CheckCircle2, LoaderCircle, TriangleAlert } from "lucide-react";
import { useBackupSchedules } from "@/app/queries";
import type { AttentionItem } from "@/features/dashboard/attention";
import { AttentionRows } from "@/features/dashboard/attention-list";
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
      // The rows below name each problem and its fix.
      return null;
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
 * then every problem the user can fix, each with its action. One card holds both, so
 * the Dashboard says each problem once.
 *
 * The content is keyed on the verdict kind, so a change of state replays a short fade
 * and the user sees that something changed. A refresh with the same state does not.
 */
export function StatusHero({ flows, items }: { flows: FlowSummary[]; items: AttentionItem[] }) {
  const verdict = getDashboardVerdict(flows);
  // The rows under the title can name a Location, a drive or a check, not only a Flow.
  // Count what is listed, so the title and the list never disagree.
  const title =
    verdict.kind === "attention" && items.length > 0
      ? items.length === 1
        ? "1 issue needs attention"
        : `${items.length} issues need attention`
      : verdict.title;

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
          <h2 id="dashboard-hero-title">{title}</h2>
          <VerdictDetail verdict={verdict} flows={flows} />
        </div>
      </div>
      {items.length > 0 ? <AttentionRows items={items} /> : null}
    </section>
  );
}
