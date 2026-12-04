import { useId, useState, type ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { Select, type SelectOption } from "@/components/ui/select";
import { getUserFacingMessage } from "@/lib/errors";

/**
 * Where a setting's value comes from, as the row shows it.
 *
 * Settings resolve Flow → Location → global → built-in. Each row edits one of those
 * scopes, so it must say whether the value is set at that scope or comes from a
 * wider one. Without that, Reset reads as "delete the value" instead of "fall back".
 */
export type SettingValue<T> = {
  /** The value stored at the scope this row edits, or null when it is not set here. */
  own: T | null;
  /** The value a run would use. Null when nothing is set at any scope. */
  effective: T | null;
  /** Where `effective` comes from when `own` is null, e.g. "the global default". */
  source?: string;
};

type SettingRowProps = {
  label: string;
  /** Shown in place of a value when nothing is set at any scope. */
  unsetText: string;
  value: SettingValue<string>;
  /** False when the control itself shows the value, as a dropdown does. */
  showValue?: boolean;
  /** Text under the value: what the setting does, or a status such as "Due now". */
  hint?: ReactNode;
  error?: string | null;
  /** The buttons or field on the right of the row. */
  control?: ReactNode;
};

/**
 * The shared layout for every setting row: the label, value and hint on the left, and
 * the control on the right. In a narrow column the control moves under the text.
 */
function SettingRow({
  label,
  unsetText,
  value,
  showValue = true,
  hint,
  error,
  control,
}: SettingRowProps) {
  const shown = value.own ?? value.effective;

  return (
    <div className="setting-row">
      <dt>{label}</dt>
      <dd className="setting-row__info">
        {showValue ? (
          <p className="setting-row__value">
            {shown === null ? (
              <span className="setting-row__unset">{unsetText}</span>
            ) : (
              <>
                <strong>{shown}</strong>
                {value.own !== null ? (
                  <span className="setting-row__tag">Set here</span>
                ) : value.source ? (
                  <span className="setting-row__source">from {value.source}</span>
                ) : null}
              </>
            )}
          </p>
        ) : null}
        {hint ? <div className="setting-row__hint">{hint}</div> : null}
        {error ? (
          <p className="setting-row__error" role="alert">
            {error}
          </p>
        ) : null}
      </dd>
      {control ? <dd className="setting-row__control">{control}</dd> : null}
    </div>
  );
}

/**
 * Runs a save or reset and turns a rejection into the row's error text.
 *
 * The rejection is already logged by the IPC wrapper, and the message is shown to the
 * user, so the error is handled here instead of escaping as an unhandled promise.
 */
function useSettingAction() {
  const [error, setError] = useState<string | null>(null);

  const run = async (action: () => Promise<unknown>): Promise<boolean> => {
    setError(null);
    try {
      await action();
      return true;
    } catch (caught) {
      setError(getUserFacingMessage(caught));
      return false;
    }
  };

  return { error, setError, run };
}

type NumberSettingProps = {
  label: string;
  /** The values as the row shows them, already formatted, e.g. "30 days" or "Off". */
  value: SettingValue<string>;
  /** The number the editor starts from. */
  initial: number | null;
  unsetText: string;
  min: number;
  max: number;
  /** The unit shown after the input while editing, e.g. "days". */
  unit: string;
  /** What Reset falls back to, e.g. "the global default". Shown as the button's title. */
  resetTo: string;
  isPending: boolean;
  onSave: (value: number) => Promise<unknown>;
  onReset: () => Promise<unknown>;
  /** An extra editor action that stores a non-number value, such as "Turn off". */
  offAction?: { label: string; onSelect: () => Promise<unknown> };
  hint?: ReactNode;
};

/** A whole-number setting with an inline editor. Enter saves and Escape cancels. */
export function NumberSetting({
  label,
  value,
  unsetText,
  initial,
  min,
  max,
  unit,
  resetTo,
  isPending,
  onSave,
  onReset,
  offAction,
  hint,
}: NumberSettingProps) {
  const inputId = useId();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const { error, setError, run } = useSettingAction();

  const parsed = Number(draft);
  const rangeError =
    draft.trim() === ""
      ? `Enter a whole number from ${min} to ${max}.`
      : !Number.isInteger(parsed) || parsed < min || parsed > max
        ? `Use a whole number from ${min} to ${max}.`
        : null;

  const startEdit = () => {
    setDraft(initial === null ? "" : String(initial));
    setError(null);
    setEditing(true);
  };

  const save = async () => {
    if (rangeError) return;
    if (await run(() => onSave(parsed))) setEditing(false);
  };

  if (editing) {
    return (
      <SettingRow
        label={label}
        unsetText={unsetText}
        value={value}
        hint={hint}
        error={error ?? (draft.trim() === "" ? null : rangeError)}
        control={
          <form
            className="setting-row__editor"
            onSubmit={(event) => {
              event.preventDefault();
              void save();
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.stopPropagation();
                setEditing(false);
              }
            }}
          >
            <label htmlFor={inputId} className="sr-only">
              {label}
            </label>
            <span className="setting-row__input">
              <input
                id={inputId}
                type="number"
                inputMode="numeric"
                min={min}
                max={max}
                value={draft}
                autoFocus
                aria-invalid={draft.trim() !== "" && !!rangeError}
                onChange={(event) => setDraft(event.target.value)}
              />
              <span aria-hidden="true">{unit}</span>
            </span>
            <Button
              type="submit"
              variant="primary"
              size="small"
              disabled={isPending || !!rangeError}
            >
              {isPending ? "Saving…" : "Save"}
            </Button>
            {offAction ? (
              <Button
                type="button"
                variant="secondary"
                size="small"
                disabled={isPending}
                onClick={() =>
                  void run(offAction.onSelect).then((ok) => {
                    if (ok) setEditing(false);
                  })
                }
              >
                {offAction.label}
              </Button>
            ) : null}
            <Button
              type="button"
              variant="ghost"
              size="small"
              disabled={isPending}
              onClick={() => setEditing(false)}
            >
              Cancel
            </Button>
          </form>
        }
      />
    );
  }

  return (
    <SettingRow
      label={label}
      unsetText={unsetText}
      value={value}
      hint={hint}
      error={error}
      control={
        <>
          <Button type="button" variant="secondary" size="small" onClick={startEdit}>
            {value.own === null ? "Set" : "Change"}
          </Button>
          {value.own !== null ? (
            <Button
              type="button"
              variant="ghost"
              size="small"
              title={`Remove this value and use ${resetTo}`}
              disabled={isPending}
              onClick={() => void run(onReset)}
            >
              Reset
            </Button>
          ) : null}
        </>
      }
    />
  );
}

/** The dropdown value that means "not set at this scope". */
const INHERIT = "__inherit";

type ChoiceSettingProps = {
  label: string;
  value: SettingValue<string>;
  options: SelectOption[];
  unsetText: string;
  /** The first choice's label. It clears the value at this scope, e.g. "Inherit". */
  inheritLabel: string;
  isPending: boolean;
  onSelect: (value: string) => Promise<unknown>;
  onReset: () => Promise<unknown>;
  hint?: ReactNode;
};

/**
 * A setting with a few named values, picked from a dropdown. The first choice clears
 * this scope's value, so "use the wider default" is one of the choices instead of a
 * separate Reset button.
 */
export function ChoiceSetting({
  label,
  value,
  options,
  unsetText,
  inheritLabel,
  isPending,
  onSelect,
  onReset,
  hint,
}: ChoiceSettingProps) {
  const { error, run } = useSettingAction();
  const labelOf = (raw: string | null) =>
    raw === null ? null : (options.find((option) => option.value === raw)?.label ?? raw);
  const inherited = labelOf(value.own === null ? value.effective : null);
  const change = (next: string) => run(() => (next === INHERIT ? onReset() : onSelect(next)));
  // A value stored by the CLI or an older version may not be in the list. Show it as
  // its own choice so the dropdown never looks empty.
  const own = value.own;
  const known = own === null || options.some((option) => option.value === own);
  const choices = [
    { value: INHERIT, label: inheritLabel },
    ...options,
    ...(own !== null && !known ? [{ value: own, label: own }] : []),
  ];

  return (
    <SettingRow
      label={label}
      unsetText={unsetText}
      value={value}
      showValue={false}
      hint={
        <>
          {value.own === null && inherited === null ? <span>{unsetText}</span> : null}
          {value.own === null && inherited !== null ? (
            <span>
              {value.source
                ? `Inherits “${inherited}” from ${value.source}.`
                : `Uses “${inherited}”.`}
            </span>
          ) : null}
          {hint}
        </>
      }
      error={error}
      control={
        <Select
          aria-label={label}
          className="setting-row__select"
          value={value.own ?? INHERIT}
          disabled={isPending}
          onValueChange={(next) => void change(next)}
          options={choices}
        />
      }
    />
  );
}

/** "1 day" / "30 days". */
export function formatDays(days: number) {
  return days === 1 ? "1 day" : `${days} days`;
}

/** "1 hour" / "6 hours", or whole days as {@link formatDays} writes them: "1 day". */
export function formatHours(hours: number) {
  if (hours % 24 === 0) return formatDays(hours / 24);
  return hours === 1 ? "1 hour" : `${hours} hours`;
}
