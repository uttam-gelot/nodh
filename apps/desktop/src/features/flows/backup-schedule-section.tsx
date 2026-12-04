import { useEffect, useId, useState } from "react";

import {
  useBackupScheduleSettings,
  useScheduleJobStatus,
  useSetBackupSchedule,
  useUnsetBackupSchedule,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { Select, type SelectOption } from "@/components/ui/select";
import { SegmentedControl, SegmentedControlItem, ToggleChips } from "@/components/ui/toggle-group";
import { RelativeTime } from "@/features/flows/relative-time";
import { formatHours } from "@/features/settings/inheritable-setting";
import { getUserFacingMessage } from "@/lib/errors";
import {
  WEEKDAYS,
  formatBackupSchedule,
  parseBackupSchedule,
  type BackupSchedule,
  type BackupScheduleKind,
  type BackupScheduleSettings,
  type Weekday,
} from "@/schemas/backup-schedule";
import type { FlowSummary } from "@/schemas/app-bootstrap";

const KIND_OPTIONS: { value: BackupScheduleKind; label: string }[] = [
  { value: "off", label: "Off" },
  { value: "every", label: "Every few hours" },
  { value: "daily", label: "Daily" },
  { value: "weekly", label: "Weekly" },
  { value: "connect", label: "When the drive connects" },
];

const INTERVAL_HOURS = [1, 2, 3, 4, 6, 8, 12, 24, 48, 168];
const CONNECT_GAP_HOURS = [1, 6, 12, 24, 72, 168];

const DAY_LABELS: Record<Weekday, { short: string; long: string }> = {
  mon: { short: "Mon", long: "Monday" },
  tue: { short: "Tue", long: "Tuesday" },
  wed: { short: "Wed", long: "Wednesday" },
  thu: { short: "Thu", long: "Thursday" },
  fri: { short: "Fri", long: "Friday" },
  sat: { short: "Sat", long: "Saturday" },
  sun: { short: "Sun", long: "Sunday" },
};

const WORKDAYS: Weekday[] = ["mon", "tue", "wed", "thu", "fri"];

/** The default each kind starts from when a person switches to it. */
const DEFAULT_HOUR = 21;

/** "21:00" or "9:00 PM", as this computer's locale writes an hour. */
export function formatHourOfDay(hour: number) {
  return new Date(2000, 0, 1, hour).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });
}

function dayList(days: Weekday[]) {
  if (days.length === 7) return "every day";
  if (days.length === 5 && WORKDAYS.every((day) => days.includes(day))) return "weekdays";
  if (days.length === 2 && days.includes("sat") && days.includes("sun")) return "weekends";
  return days.map((day) => DAY_LABELS[day].long).join(", ");
}

/** One sentence that says when a schedule runs, for the summary line. */
export function describeSchedule(schedule: BackupSchedule) {
  switch (schedule.kind) {
    case "off":
      return "Off. nodh backs up this Flow only when you start a backup.";
    case "every":
      return `Every ${formatHours(schedule.hours)}, counted from the start of the last backup.`;
    case "daily":
      return `Every day at ${formatHourOfDay(schedule.hour)}.`;
    case "weekly":
      return `On ${dayList(schedule.days)} at ${formatHourOfDay(schedule.hour)}.`;
    case "connect":
      return `When the backup drive connects, if the last backup is more than ${formatHours(schedule.minGapHours)} old. A drive that stays connected backs up again after that time.`;
  }
}

/** Keeps the hour and the days when a person moves between kinds. */
function switchKind(from: BackupSchedule, kind: BackupScheduleKind): BackupSchedule {
  const hour = "hour" in from ? from.hour : DEFAULT_HOUR;
  switch (kind) {
    case "off":
      return { kind };
    case "every":
      return { kind, hours: from.kind === "connect" ? from.minGapHours : 24 };
    case "daily":
      return { kind, hour };
    case "weekly":
      return { kind, days: from.kind === "weekly" ? from.days : [...WORKDAYS], hour };
    case "connect":
      return { kind, minGapHours: from.kind === "every" ? from.hours : 24 };
  }
}

function hourOptions(): SelectOption[] {
  return Array.from({ length: 24 }, (_, hour) => ({
    value: String(hour),
    label: formatHourOfDay(hour),
  }));
}

/** The preset list, plus the current value when a person typed another in the CLI. */
function durationOptions(presets: number[], current: number): SelectOption[] {
  const hours = presets.includes(current) ? presets : [...presets, current].sort((a, b) => a - b);
  return hours.map((value) => ({ value: String(value), label: formatHours(value) }));
}

function scopeText(source: BackupScheduleSettings["effective_source"]) {
  switch (source) {
    case "flow":
      return "Set for this Flow.";
    case "location":
      return "From the destination's default.";
    case "global":
      return "From the global default in Settings.";
    case "default":
      return "Not set anywhere, so it is off.";
  }
}

function inheritedText(data: BackupScheduleSettings) {
  const wider = data.location_override ?? data.global_value;
  const parsed = wider === null ? null : parseBackupSchedule(wider);
  return parsed ? describeSchedule(parsed) : "Off.";
}

function ScheduleFields({
  value,
  onChange,
  disabled,
}: {
  value: BackupSchedule;
  onChange: (next: BackupSchedule) => void;
  disabled: boolean;
}) {
  const hourId = useId();
  const daysId = useId();
  const durationId = useId();

  switch (value.kind) {
    case "off":
      return null;
    case "every":
      return (
        <div className="schedule-editor__field">
          <label htmlFor={durationId}>Back up every</label>
          <Select
            id={durationId}
            value={String(value.hours)}
            options={durationOptions(INTERVAL_HOURS, value.hours)}
            onValueChange={(next) => onChange({ ...value, hours: Number(next) })}
            disabled={disabled}
          />
        </div>
      );
    case "connect":
      return (
        <div className="schedule-editor__field">
          <label htmlFor={durationId}>At most once every</label>
          <Select
            id={durationId}
            value={String(value.minGapHours)}
            options={durationOptions(CONNECT_GAP_HOURS, value.minGapHours)}
            onValueChange={(next) => onChange({ ...value, minGapHours: Number(next) })}
            disabled={disabled}
          />
        </div>
      );
    case "daily":
    case "weekly":
      return (
        <>
          {value.kind === "weekly" ? (
            <div className="schedule-editor__field">
              <span id={daysId}>On</span>
              <ToggleChips
                aria-labelledby={daysId}
                value={value.days}
                onValueChange={(days) =>
                  onChange({
                    ...value,
                    days: WEEKDAYS.filter((day) => days.includes(day)),
                  })
                }
                disabled={disabled}
              >
                {WEEKDAYS.map((day) => (
                  <SegmentedControlItem key={day} value={day} aria-label={DAY_LABELS[day].long}>
                    {DAY_LABELS[day].short}
                  </SegmentedControlItem>
                ))}
              </ToggleChips>
              <div className="schedule-editor__presets">
                <Button
                  variant="ghost"
                  size="small"
                  disabled={disabled}
                  onClick={() => onChange({ ...value, days: [...WORKDAYS] })}
                >
                  Weekdays
                </Button>
                <Button
                  variant="ghost"
                  size="small"
                  disabled={disabled}
                  onClick={() => onChange({ ...value, days: ["sat", "sun"] })}
                >
                  Weekends
                </Button>
              </div>
            </div>
          ) : null}
          <div className="schedule-editor__field">
            <label htmlFor={hourId}>At</label>
            <Select
              id={hourId}
              value={String(value.hour)}
              options={hourOptions()}
              onValueChange={(next) => onChange({ ...value, hour: Number(next) })}
              disabled={disabled}
            />
            <span className="schedule-editor__note">This computer&apos;s time.</span>
          </div>
        </>
      );
  }
}

function StatusLine({ data, jobOn }: { data: BackupScheduleSettings; jobOn: boolean | null }) {
  const nextDue = data.next_due_at;
  const isDue = nextDue !== null && Date.parse(nextDue) <= Date.now();
  const kind = data.effective ? parseBackupSchedule(data.effective)?.kind : "off";

  return (
    <div className="schedule-editor__status">
      <p>
        Last backup:{" "}
        {data.last_attempt_at ? <RelativeTime value={data.last_attempt_at} /> : "never"}.
        {nextDue === null ? null : isDue ? (
          data.present ? (
            " Due now. It starts within the hour."
          ) : kind === "connect" ? (
            " It starts when the source and the backup drive are both connected."
          ) : (
            " Due now. It runs when the source and the backup drive are both connected."
          )
        ) : (
          <>
            {" "}
            Next: <RelativeTime value={nextDue} />.
          </>
        )}
      </p>
      {nextDue !== null && jobOn === false ? (
        <p className="schedule-editor__warning" role="note">
          Scheduled backups are off in Settings, so nothing runs this schedule.
        </p>
      ) : null}
    </div>
  );
}

/**
 * The Flow Settings section that sets when this Flow backs up on its own.
 *
 * A person picks a kind first, then only the fields that kind needs. The change stays a
 * draft until Save, so moving between kinds to compare them stores nothing.
 */
export function BackupScheduleSection({ flow }: { flow: FlowSummary }) {
  const settings = useBackupScheduleSettings(flow.id);
  const job = useScheduleJobStatus();
  const setValue = useSetBackupSchedule();
  const unsetValue = useUnsetBackupSchedule();
  const data = settings.data;

  const saved: BackupSchedule = (data?.effective ? parseBackupSchedule(data.effective) : null) ?? {
    kind: "off",
  };
  const savedText = formatBackupSchedule(saved);
  const [draft, setDraft] = useState<BackupSchedule>(saved);

  // A save, or an edit elsewhere such as the global default, replaces the draft.
  useEffect(() => {
    setDraft(parseBackupSchedule(savedText) ?? { kind: "off" });
  }, [savedText]);

  const isPending = setValue.isPending || unsetValue.isPending;
  const isDirty = formatBackupSchedule(draft) !== savedText;
  const noDays = draft.kind === "weekly" && draft.days.length === 0;
  const error = setValue.error ?? unsetValue.error ?? (settings.isError ? settings.error : null);
  const headingId = useId();

  const save = () =>
    setValue.mutate({ scope: "flow", id: flow.id, value: formatBackupSchedule(draft) });

  return (
    <section className="flow-detail-section schedule-editor" aria-labelledby={headingId}>
      <div className="flow-detail-section__header">
        <div>
          <h2 id={headingId}>Backup schedule</h2>
          <p>When nodh backs up this Flow on its own, also when this app is closed.</p>
        </div>
      </div>

      {data ? (
        <>
          <SegmentedControl
            aria-label="Schedule"
            value={draft.kind}
            onValueChange={(kind) => setDraft(switchKind(draft, kind as BackupScheduleKind))}
            disabled={isPending}
          >
            {KIND_OPTIONS.map((option) => (
              <SegmentedControlItem key={option.value} value={option.value}>
                {option.label}
              </SegmentedControlItem>
            ))}
          </SegmentedControl>

          <ScheduleFields value={draft} onChange={setDraft} disabled={isPending} />

          <div className="schedule-editor__readout">
            <p className="schedule-editor__summary">
              {noDays ? "Pick at least one day." : describeSchedule(draft)}
              {isDirty ? null : (
                <span className="schedule-editor__source"> {scopeText(data.effective_source)}</span>
              )}
            </p>
            {isDirty ? null : (
              <StatusLine data={data} jobOn={job.data ? job.data.state === "on" : null} />
            )}
          </div>

          {isDirty ? (
            <div className="schedule-editor__actions">
              <Button size="small" disabled={isPending || noDays} onClick={save}>
                Save schedule
              </Button>
              <Button
                variant="secondary"
                size="small"
                disabled={isPending}
                onClick={() => setDraft(saved)}
              >
                Cancel
              </Button>
            </div>
          ) : (
            <>
              {data.flow_override !== null ? (
                <div className="schedule-editor__actions">
                  <Button
                    variant="ghost"
                    size="small"
                    disabled={isPending}
                    onClick={() => unsetValue.mutate({ scope: "flow", id: flow.id })}
                  >
                    Use the default
                  </Button>
                  <span className="schedule-editor__note">{inheritedText(data)}</span>
                </div>
              ) : null}
            </>
          )}
        </>
      ) : settings.isPending ? (
        <p className="schedule-editor__summary">Loading…</p>
      ) : null}

      {error ? (
        <p className="setting-row__error" role="alert">
          {getUserFacingMessage(error)}
        </p>
      ) : null}
    </section>
  );
}
