import { useScheduleJobStatus, useSetScheduleJobOn } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { getUserFacingMessage } from "@/lib/errors";
import type { ScheduleJobState } from "@/schemas/backup-schedule";

/** The sentence under the label for each state. */
function describe(state: ScheduleJobState): string {
  switch (state) {
    case "on":
      return "On. Every hour, nodh backs up each Flow that is due, also when this app is closed. Set how often on each Flow's Settings tab.";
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
 * interval; this switch only says whether anything runs them.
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
