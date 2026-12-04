import { useId, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, CalendarClock } from "lucide-react";

import {
  useBackupScheduleSettings,
  useSaveBackupSchedule,
  useScheduleJobStatus,
  useUnsetBackupSchedule,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { Dialog, DialogTrigger } from "@/components/ui/dialog";
import { RelativeTime } from "@/features/flows/relative-time";
import {
  ScheduleDialogContent,
  type InheritedSchedule,
  type ScheduleChoice,
} from "@/features/schedule/schedule-dialog";
import { conditionsText, scheduleText } from "@/features/schedule/schedule-text";
import { getUserFacingMessage } from "@/lib/errors";
import {
  formatBackupSchedule,
  parseBackupSchedule,
  type BackupSchedule,
  type BackupScheduleSettings,
  type ScheduleConditions,
} from "@/schemas/backup-schedule";
import type { FlowSummary } from "@/schemas/app-bootstrap";

const OFF: BackupSchedule = { kind: "off" };

function parseOrOff(text: string | null): BackupSchedule {
  return (text === null ? null : parseBackupSchedule(text)) ?? OFF;
}

/** The schedule this Flow falls back to when it has none of its own. */
function inheritedOf(data: BackupScheduleSettings): InheritedSchedule {
  const fromLocation = data.location_override !== null;
  return {
    schedule: parseOrOff(fromLocation ? data.location_override : data.global_value),
    conditions: data.inherited_conditions,
    source: fromLocation ? "the destination Location" : "Settings",
  };
}

function sourceText(source: BackupScheduleSettings["effective_source"]) {
  switch (source) {
    case "flow":
      return "Set for this Flow";
    case "location":
      return "From the destination Location";
    case "global":
      return "Default from Settings";
    case "default":
      return "Default";
  }
}

function NextBackup({
  data,
  schedule,
}: {
  data: BackupScheduleSettings;
  schedule: BackupSchedule;
}) {
  const nextDue = data.next_due_at;
  if (schedule.kind === "off" || nextDue === null) return <>Only when you click Run Backup</>;
  if (!data.present) {
    return schedule.kind === "connect" ? (
      <>When the source and the backup drive are both connected</>
    ) : (
      <span className="flow-detail-settings__due">
        Due. Waiting for the source and the backup drive to connect
      </span>
    );
  }
  if (Date.parse(nextDue) <= Date.now()) {
    return <span className="flow-detail-settings__due">Due now. It starts within the hour</span>;
  }
  return <RelativeTime value={nextDue} />;
}

/**
 * The Flow Settings section that shows when this Flow backs up on its own. "Change
 * schedule" opens the editor. Its "Use the default" choice removes the Flow's own
 * schedule and conditions.
 */
export function BackupScheduleSection({ flow }: { flow: FlowSummary }) {
  const settings = useBackupScheduleSettings(flow.id);
  const job = useScheduleJobStatus();
  const save = useSaveBackupSchedule();
  const unset = useUnsetBackupSchedule();
  const [open, setOpen] = useState(false);
  const headingId = useId();
  const data = settings.data;

  const isPending = save.isPending || unset.isPending;
  const mutationError = save.error ?? unset.error;

  const onOpenChange = (next: boolean) => {
    if (isPending) return;
    save.reset();
    unset.reset();
    setOpen(next);
  };

  const onSave = (choice: ScheduleChoice, conditions: ScheduleConditions) => {
    const done = { onSuccess: () => setOpen(false) };
    if (choice.kind === "inherit") {
      unset.mutate({ scope: "flow", id: flow.id }, done);
    } else {
      save.mutate(
        { scope: "flow", id: flow.id, value: formatBackupSchedule(choice), conditions },
        done,
      );
    }
  };

  const schedule = parseOrOff(data?.effective ?? null);
  const conditionLines = data ? conditionsText(schedule, data.conditions) : [];
  const jobOff = job.data?.state === "off" && schedule.kind !== "off";

  return (
    <section className="flow-detail-section" aria-labelledby={headingId}>
      <div className="flow-detail-section__header">
        <div>
          <h2 id={headingId}>Schedule</h2>
          <p>When nodh backs up this Flow on its own, also when this app is closed.</p>
        </div>
        {data ? (
          <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogTrigger asChild>
              <Button type="button" variant="secondary">
                <CalendarClock size={15} aria-hidden="true" /> Change schedule
              </Button>
            </DialogTrigger>
            {open ? (
              <ScheduleDialogContent
                title="Backup schedule"
                description={`When nodh backs up ${flow.name} on its own.`}
                initial={{
                  choice: data.flow_override === null ? { kind: "inherit" } : schedule,
                  conditions: data.conditions,
                }}
                inherited={inheritedOf(data)}
                lastAttemptAt={data.last_attempt_at}
                isPending={isPending}
                error={mutationError ? getUserFacingMessage(mutationError) : null}
                onSave={onSave}
                onCancel={() => onOpenChange(false)}
              />
            ) : null}
          </Dialog>
        ) : null}
      </div>

      {data ? (
        <dl className="flow-detail-settings__list schedule-summary">
          <div>
            <dt>Backs up</dt>
            <dd className="schedule-summary__value">
              <strong>{scheduleText(schedule)}</strong>
              <span className="setting-row__tag">{sourceText(data.effective_source)}</span>
            </dd>
          </div>
          <div>
            <dt>Next backup</dt>
            <dd>
              <NextBackup data={data} schedule={schedule} />
            </dd>
          </div>
          <div>
            <dt>Last backup</dt>
            <dd>
              {data.last_attempt_at ? <RelativeTime value={data.last_attempt_at} /> : "Never"}
            </dd>
          </div>
          {conditionLines.length ? (
            <div>
              <dt>Conditions</dt>
              <dd>{conditionLines.join(" ")}</dd>
            </div>
          ) : null}
        </dl>
      ) : settings.isPending ? (
        <p className="schedule-summary__loading">Loading…</p>
      ) : null}

      {jobOff ? (
        <p className="schedule-summary__warning" role="note">
          <AlertTriangle size={15} aria-hidden="true" />
          <span>
            Scheduled backups are off, so this schedule does not run. Turn them on in{" "}
            <Link to="/settings" state={{ tab: "backups" }}>
              Settings › Backups
            </Link>
            .
          </span>
        </p>
      ) : null}

      {settings.isError ? (
        <p className="setting-row__error" role="alert">
          {getUserFacingMessage(settings.error)}
        </p>
      ) : null}
    </section>
  );
}
