import { useState } from "react";

import {
  useGlobalBackupSchedule,
  useSaveBackupSchedule,
  useScheduleJobStatus,
  useSetScheduleJobOn,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { Dialog, DialogTrigger } from "@/components/ui/dialog";
import { ScheduleDialogContent } from "@/features/schedule/schedule-dialog";
import { conditionsText, scheduleText } from "@/features/schedule/schedule-text";
import { getUserFacingMessage } from "@/lib/errors";
import {
  formatBackupSchedule,
  parseBackupSchedule,
  type BackupSchedule,
  type ScheduleJobState,
} from "@/schemas/backup-schedule";

/** The sentence under the label for each state. */
function describe(state: ScheduleJobState): string {
  switch (state) {
    case "on":
      return "On. At the start of every hour, nodh backs up each Flow that is due, also when this app is closed.";
    case "off":
      return "Off. Flows keep their schedules, but nothing runs them. Turn this on to back up each Flow when its schedule says, also when this app is closed.";
    case "unavailable":
      return "Not available in this build. The macOS app and the Linux .deb package can run scheduled backups.";
  }
}

/**
 * The Settings row that adds or removes the hourly operating-system job.
 *
 * The job runs `nodh schedule run-due` through the command-line tool bundled with the
 * app, so a scheduled backup does not need the app to stay open. Each Flow sets its own
 * schedule, or uses the default below; this switch only says whether anything runs them.
 */
export function ScheduledBackupsSetting() {
  const status = useScheduleJobStatus();
  const setOn = useSetScheduleJobOn();

  const state = status.data?.state;
  const error = status.isError ? status.error : setOn.isError ? setOn.error : null;

  return (
    <div className="setting-row">
      <dt>Scheduled backups</dt>
      <dd className="setting-row__info">
        <div className="setting-row__hint">
          {state ? describe(state) : status.isPending ? "Loading…" : null}
        </div>
        {error ? (
          <p className="setting-row__error" role="alert">
            {getUserFacingMessage(error)}
          </p>
        ) : null}
      </dd>
      <dd className="setting-row__control">
        {state === "on" || state === "off" ? (
          <Button
            variant="secondary"
            size="small"
            disabled={setOn.isPending}
            onClick={() => setOn.mutate(state === "off")}
          >
            {state === "on" ? "Turn off" : "Turn on"}
          </Button>
        ) : null}
      </dd>
    </div>
  );
}

/**
 * The Settings row for the default schedule: what every Flow without a schedule of its
 * own uses. Change opens the same editor a Flow uses.
 */
export function DefaultScheduleSetting() {
  const global = useGlobalBackupSchedule();
  const save = useSaveBackupSchedule();
  const [open, setOpen] = useState(false);
  const data = global.data;
  const schedule: BackupSchedule = (data?.value ? parseBackupSchedule(data.value) : null) ?? {
    kind: "off",
  };

  const onOpenChange = (next: boolean) => {
    if (save.isPending) return;
    save.reset();
    setOpen(next);
  };

  return (
    <div className="setting-row">
      <dt>Default schedule</dt>
      <dd className="setting-row__info">
        {data ? (
          <>
            <p className="setting-row__value">
              <strong>{scheduleText(schedule)}</strong>
            </p>
            <div className="setting-row__hint">
              <span>Flows without a schedule of their own use this.</span>
              {conditionsText(schedule, data.conditions).map((line) => (
                <span key={line}>{line}</span>
              ))}
            </div>
          </>
        ) : global.isPending ? (
          <div className="setting-row__hint">Loading…</div>
        ) : null}
        {global.isError ? (
          <p className="setting-row__error" role="alert">
            {getUserFacingMessage(global.error)}
          </p>
        ) : null}
      </dd>
      <dd className="setting-row__control">
        {data ? (
          <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogTrigger asChild>
              <Button variant="secondary" size="small">
                Change
              </Button>
            </DialogTrigger>
            {open ? (
              <ScheduleDialogContent
                title="Default schedule"
                description="For every Flow without a schedule of its own. A Flow can set its own on its Settings tab."
                initial={{ choice: schedule, conditions: data.conditions }}
                isPending={save.isPending}
                error={save.error ? getUserFacingMessage(save.error) : null}
                onSave={(choice, conditions) => {
                  if (choice.kind === "inherit") return;
                  save.mutate(
                    {
                      scope: "global",
                      id: null,
                      value: formatBackupSchedule(choice),
                      conditions,
                    },
                    { onSuccess: () => setOpen(false) },
                  );
                }}
                onCancel={() => onOpenChange(false)}
              />
            ) : null}
          </Dialog>
        ) : null}
      </dd>
    </div>
  );
}
