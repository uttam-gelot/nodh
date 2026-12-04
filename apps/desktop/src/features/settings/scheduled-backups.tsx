import {
  useScheduleConditions,
  useScheduleJobStatus,
  useSetScheduleConditions,
  useSetScheduleJobOn,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/toggle-group";
import { getUserFacingMessage } from "@/lib/errors";
import type { ScheduleConditions, ScheduleJobState } from "@/schemas/backup-schedule";

/** The sentence under the label for each state. */
function describe(state: ScheduleJobState): string {
  switch (state) {
    case "on":
      return "On. Every hour, nodh backs up each Flow that is due, also when this app is closed. Set when on each Flow's Settings tab.";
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

type ConditionRow = {
  key: keyof ScheduleConditions;
  label: string;
  hint: string;
  on: string;
  off: string;
};

const CONDITION_ROWS: ConditionRow[] = [
  {
    key: "skip_on_battery",
    label: "On battery",
    hint: "A laptop on battery can wait until it is plugged in. A backup you start yourself always runs.",
    on: "Wait for power",
    off: "Back up anyway",
  },
  {
    key: "catch_up",
    label: "Missed backups",
    hint: "When the computer was off or asleep at a daily or weekly time, nodh can back up as soon as it is back on, or wait for the next time.",
    on: "Back up when back on",
    off: "Wait for the next time",
  },
];

/**
 * The Settings rows for the conditions every scheduled backup checks. They apply to
 * all Flows, so they live here and not on each Flow.
 */
export function ScheduleConditionsSettings() {
  const conditions = useScheduleConditions();
  const setConditions = useSetScheduleConditions();
  const data = conditions.data;
  const error = conditions.isError
    ? conditions.error
    : setConditions.isError
      ? setConditions.error
      : null;

  return (
    <>
      {CONDITION_ROWS.map((row) => (
        <div className="setting-row" key={row.key}>
          <dt>{row.label}</dt>
          <dd className="setting-row__info">
            <div className="setting-row__hint">{row.hint}</div>
            {error && row.key === "skip_on_battery" ? (
              <p className="setting-row__error" role="alert">
                {getUserFacingMessage(error)}
              </p>
            ) : null}
          </dd>
          <dd className="setting-row__control">
            {data ? (
              <SegmentedControl
                aria-label={row.label}
                value={data[row.key] ? "on" : "off"}
                onValueChange={(next) =>
                  setConditions.mutate({ ...data, [row.key]: next === "on" })
                }
                disabled={setConditions.isPending}
              >
                <SegmentedControlItem value="on">{row.on}</SegmentedControlItem>
                <SegmentedControlItem value="off">{row.off}</SegmentedControlItem>
              </SegmentedControl>
            ) : null}
          </dd>
        </div>
      ))}
    </>
  );
}
