import { useId, useState, type ReactNode } from "react";
import { CalendarClock, MousePointerClick, Plug } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Select, type SelectOption } from "@/components/ui/select";
import { ToggleChip, ToggleChips } from "@/components/ui/toggle-group";
import { formatHours } from "@/features/settings/inheritable-setting";
import {
  DAY_NAMES,
  KIND_LABELS,
  WEEKEND,
  WORKDAYS,
  conditionsText,
  formatHourOfDay,
  gapText,
  intervalText,
  runTimeText,
  scheduleText,
  upcomingRuns,
} from "@/features/schedule/schedule-text";
import {
  WEEKDAYS,
  formatBackupSchedule,
  type BackupSchedule,
  type BackupScheduleKind,
  type ScheduleConditions,
  type Weekday,
} from "@/schemas/backup-schedule";

/** A Flow's choice to follow the default schedule instead of its own. */
export type ScheduleChoice = BackupSchedule | { kind: "inherit" };

/** The default schedule a Flow falls back to, for the "Use the default" choice. */
export type InheritedSchedule = {
  schedule: BackupSchedule;
  conditions: ScheduleConditions;
  /** Where it comes from, e.g. "Settings" or "the destination Location". */
  source: string;
};

const INHERIT = "inherit";
const KINDS: BackupScheduleKind[] = ["off", "every", "daily", "weekly", "connect"];
const INTERVAL_HOURS = [1, 2, 3, 4, 6, 8, 12, 24, 48, 168];
const GAP_HOURS = [1, 6, 12, 24, 72, 168];
const DEFAULT_HOUR = 21;

/** Keeps the time and the days when a person moves between kinds. */
function switchKind(from: ScheduleChoice, kind: BackupScheduleKind): BackupSchedule {
  const hour = "hour" in from ? from.hour : DEFAULT_HOUR;
  switch (kind) {
    case "off":
      return { kind };
    case "every":
      return { kind, hours: from.kind === "connect" ? from.minGapHours : 6 };
    case "daily":
      return { kind, hour };
    case "weekly":
      return { kind, days: from.kind === "weekly" ? from.days : [...WORKDAYS], hour };
    case "connect":
      return { kind, minGapHours: from.kind === "every" ? from.hours : 24 };
  }
}

/** The preset list, plus the current value when a person typed another in the CLI. */
function hourOptions(presets: number[], current: number, label: (hours: number) => string) {
  const hours = presets.includes(current) ? presets : [...presets, current].sort((a, b) => a - b);
  return hours.map((value) => ({ value: String(value), label: label(value) }));
}

const HOURS_OF_DAY: SelectOption[] = Array.from({ length: 24 }, (_, hour) => ({
  value: String(hour),
  label: formatHourOfDay(hour),
}));

function choiceKey(choice: ScheduleChoice) {
  return choice.kind === "inherit" ? INHERIT : formatBackupSchedule(choice);
}

function sameConditions(a: ScheduleConditions, b: ScheduleConditions) {
  return a.skip_on_battery === b.skip_on_battery && a.catch_up === b.catch_up;
}

function Field({
  label,
  htmlFor,
  labelId,
  children,
  hint,
}: {
  label: string;
  htmlFor?: string;
  labelId?: string;
  children: ReactNode;
  hint?: ReactNode;
}) {
  return (
    <div className="schedule-form__field">
      {htmlFor ? (
        <label htmlFor={htmlFor} className="schedule-form__label">
          {label}
        </label>
      ) : (
        <span id={labelId} className="schedule-form__label">
          {label}
        </span>
      )}
      <div className="schedule-form__control">
        {children}
        {hint ? <p className="schedule-form__hint">{hint}</p> : null}
      </div>
    </div>
  );
}

/** The fields one kind of schedule needs, and nothing else. */
function KindFields({
  value,
  onChange,
}: {
  value: BackupSchedule;
  onChange: (next: BackupSchedule) => void;
}) {
  const id = useId();

  switch (value.kind) {
    case "off":
      return null;
    case "every":
      return (
        <Field label="How often" htmlFor={id} hint="Counted from the start of the last backup.">
          <Select
            id={id}
            value={String(value.hours)}
            options={hourOptions(INTERVAL_HOURS, value.hours, intervalText)}
            onValueChange={(next) => onChange({ ...value, hours: Number(next) })}
          />
        </Field>
      );
    case "connect":
      return (
        <Field
          label="At most"
          htmlFor={id}
          hint="A drive that stays connected backs up again after this time."
        >
          <Select
            id={id}
            value={String(value.minGapHours)}
            options={hourOptions(GAP_HOURS, value.minGapHours, gapText)}
            onValueChange={(next) => onChange({ ...value, minGapHours: Number(next) })}
          />
        </Field>
      );
    case "daily":
    case "weekly":
      return (
        <>
          {value.kind === "weekly" ? (
            <DaysField value={value} onChange={onChange} labelId={`${id}-days`} />
          ) : null}
          <Field label="At" htmlFor={id} hint="This computer's time.">
            <Select
              id={id}
              className="schedule-form__time"
              value={String(value.hour)}
              options={HOURS_OF_DAY}
              onValueChange={(next) => onChange({ ...value, hour: Number(next) })}
            />
          </Field>
        </>
      );
  }
}

const DAY_PRESETS: { label: string; days: Weekday[] }[] = [
  { label: "Weekdays", days: WORKDAYS },
  { label: "Weekends", days: WEEKEND },
  { label: "Every day", days: [...WEEKDAYS] },
];

function DaysField({
  value,
  onChange,
  labelId,
}: {
  value: Extract<BackupSchedule, { kind: "weekly" }>;
  onChange: (next: BackupSchedule) => void;
  labelId: string;
}) {
  return (
    <Field
      label="On"
      labelId={labelId}
      hint={
        value.days.length === 0 ? (
          <span className="schedule-form__invalid" role="alert">
            Pick at least one day.
          </span>
        ) : undefined
      }
    >
      <ToggleChips
        aria-labelledby={labelId}
        value={value.days}
        onValueChange={(days) =>
          onChange({ ...value, days: WEEKDAYS.filter((day) => days.includes(day)) })
        }
      >
        {WEEKDAYS.map((day) => (
          <ToggleChip key={day} value={day} aria-label={DAY_NAMES[day].long}>
            {DAY_NAMES[day].short}
          </ToggleChip>
        ))}
      </ToggleChips>
      <div className="schedule-form__presets" role="group" aria-label="Pick days">
        {DAY_PRESETS.map((preset) => (
          <button
            key={preset.label}
            type="button"
            className="schedule-form__preset"
            aria-pressed={
              value.days.length === preset.days.length &&
              preset.days.every((day) => value.days.includes(day))
            }
            onClick={() => onChange({ ...value, days: [...preset.days] })}
          >
            {preset.label}
          </button>
        ))}
      </div>
    </Field>
  );
}

function ConditionsFields({
  schedule,
  value,
  onChange,
}: {
  schedule: BackupSchedule;
  value: ScheduleConditions;
  onChange: (next: ScheduleConditions) => void;
}) {
  if (schedule.kind === "off") return null;
  const fixedTime = schedule.kind === "daily" || schedule.kind === "weekly";

  return (
    <fieldset className="schedule-form__conditions">
      <legend>Conditions</legend>
      <label className="schedule-form__check">
        <Checkbox
          checked={value.skip_on_battery}
          onCheckedChange={(checked) => onChange({ ...value, skip_on_battery: checked === true })}
        />
        <span>
          <strong>Wait until the computer is plugged in</strong>
          <span>On battery, the backup waits for power. Run Backup always works.</span>
        </span>
      </label>
      {fixedTime ? (
        <label className="schedule-form__check">
          <Checkbox
            checked={value.catch_up}
            onCheckedChange={(checked) => onChange({ ...value, catch_up: checked === true })}
          />
          <span>
            <strong>Catch up after a missed time</strong>
            <span>
              If the computer was off or asleep at the set time, back up when it is on again.
            </span>
          </span>
        </label>
      ) : null}
    </fieldset>
  );
}

/** What the schedule does next, so a person can check the choice before saving. */
function Preview({
  schedule,
  lastAttempt,
}: {
  schedule: BackupSchedule;
  lastAttempt: string | null;
}) {
  const now = new Date();
  const runs = upcomingRuns(schedule, {
    now,
    lastAttempt: lastAttempt ? new Date(lastAttempt) : null,
  });

  if (schedule.kind === "off") {
    return (
      <div className="schedule-preview">
        <MousePointerClick size={16} aria-hidden="true" />
        <p>Nothing runs on its own. Back up with Run Backup.</p>
      </div>
    );
  }
  if (schedule.kind === "connect") {
    return (
      <div className="schedule-preview">
        <Plug size={16} aria-hidden="true" />
        <p>
          Starts after the backup drive connects, if the last backup is older than{" "}
          {formatHours(schedule.minGapHours)}.
        </p>
      </div>
    );
  }
  if (schedule.kind === "weekly" && schedule.days.length === 0) return null;

  return (
    <div className="schedule-preview">
      <CalendarClock size={16} aria-hidden="true" />
      <div>
        <p className="schedule-preview__title">
          {schedule.kind === "every" ? "Next backups, about" : "Next backups"}
        </p>
        <ol className="schedule-preview__runs">
          {runs.map((run) => (
            <li key={run.getTime()}>
              <time dateTime={run.toISOString()}>{runTimeText(run, now)}</time>
            </li>
          ))}
        </ol>
      </div>
    </div>
  );
}

type ScheduleDialogProps = {
  title: string;
  description: string;
  /** The saved choice and conditions the editor starts from. */
  initial: { choice: ScheduleChoice; conditions: ScheduleConditions };
  /** Set for a Flow: adds "Use the default" as the first choice. */
  inherited?: InheritedSchedule;
  lastAttemptAt?: string | null;
  isPending: boolean;
  error: string | null;
  onSave: (choice: ScheduleChoice, conditions: ScheduleConditions) => void;
  onCancel: () => void;
};

/**
 * The editor for a backup schedule, for one Flow or for the default in Settings.
 *
 * It reads as a sentence: when to back up, then only the fields that choice needs,
 * then the conditions, then the next times it runs. Nothing is stored until Save.
 */
export function ScheduleDialogContent({
  title,
  description,
  initial,
  inherited,
  lastAttemptAt = null,
  isPending,
  error,
  onSave,
  onCancel,
}: ScheduleDialogProps) {
  const kindId = useId();
  const descriptionId = useId();
  const [choice, setChoice] = useState<ScheduleChoice>(initial.choice);
  const [conditions, setConditions] = useState(initial.conditions);

  const kindOptions: SelectOption[] = [
    ...(inherited ? [{ value: INHERIT, label: "Use the default" }] : []),
    ...KINDS.map((kind) => ({ value: kind, label: KIND_LABELS[kind] })),
  ];
  const changed =
    choiceKey(choice) !== choiceKey(initial.choice) ||
    (choice.kind !== "inherit" && !sameConditions(conditions, initial.conditions));
  const noDays = choice.kind === "weekly" && choice.days.length === 0;
  const shown = choice.kind === "inherit" ? inherited?.schedule : choice;

  return (
    <DialogContent className="schedule-dialog" aria-describedby={descriptionId}>
      <DialogHeader>
        <DialogTitle>{title}</DialogTitle>
        <DialogDescription id={descriptionId}>{description}</DialogDescription>
      </DialogHeader>

      <form
        className="schedule-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (changed && !noDays) onSave(choice, conditions);
        }}
      >
        <Field label="Back up" htmlFor={kindId}>
          <Select
            id={kindId}
            className="schedule-form__kind"
            value={choice.kind}
            options={kindOptions}
            disabled={isPending}
            onValueChange={(next) =>
              setChoice(
                next === INHERIT
                  ? { kind: "inherit" }
                  : switchKind(choice, next as BackupScheduleKind),
              )
            }
          />
        </Field>

        {choice.kind === "inherit" && inherited ? (
          <div className="schedule-form__inherited">
            <p>
              <strong>{scheduleText(inherited.schedule)}</strong>
              <span> · from {inherited.source}</span>
            </p>
            {conditionsText(inherited.schedule, inherited.conditions).map((line) => (
              <p key={line}>{line}</p>
            ))}
          </div>
        ) : null}

        {choice.kind !== "inherit" ? (
          <>
            <KindFields value={choice} onChange={setChoice} />
            <ConditionsFields schedule={choice} value={conditions} onChange={setConditions} />
          </>
        ) : null}

        {shown ? <Preview schedule={shown} lastAttempt={lastAttemptAt} /> : null}

        {choice.kind !== "inherit" && choice.kind !== "off" ? (
          <p className="schedule-form__footnote">
            nodh checks at the start of every hour, also when this app is closed.
          </p>
        ) : null}

        {error ? (
          <p className="form-field__error" role="alert">
            {error}
          </p>
        ) : null}

        <div className="dialog__actions">
          <Button type="button" variant="ghost" onClick={onCancel} disabled={isPending}>
            Cancel
          </Button>
          <Button type="submit" disabled={!changed || noDays || isPending}>
            {isPending ? "Saving…" : "Save"}
          </Button>
        </div>
      </form>
    </DialogContent>
  );
}
