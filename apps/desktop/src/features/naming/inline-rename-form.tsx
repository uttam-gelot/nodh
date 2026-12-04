import { useId, useState } from "react";
import { Check, X } from "lucide-react";

import { IconButton } from "@/components/ui/icon-button";
import { useCheckedName } from "@/features/naming/use-checked-name";

type InlineRenameFormProps = {
  kind: "location" | "flow";
  id: number;
  currentName: string;
  /** Shown under the field while there is no error. */
  hint: string;
  isPending: boolean;
  /** Why the last save failed, if it did. */
  saveError?: string;
  /** Saves the new name. Call `onDone` when the save succeeds. */
  onSave: (name: string) => void;
  onDone: () => void;
  /**
   * For a narrow cell in a row of facts: a shorter field, and the hint only for screen
   * readers, so the field fits where the name was and nothing around it moves.
   */
  compact?: boolean;
};

/**
 * Renames a Location or Flow in place, where its name shows, so a one-field change
 * does not open a window. Enter or ✓ saves, Escape or ✕ cancels. The name is checked while
 * the user types, with the same rules the save uses.
 */
export function InlineRenameForm({
  kind,
  id,
  currentName,
  hint,
  isPending,
  saveError,
  onSave,
  onDone,
  compact = false,
}: InlineRenameFormProps) {
  const inputId = useId();
  const messageId = useId();
  const [name, setName] = useState(currentName);
  const checked = useCheckedName(kind, name, id);
  const trimmed = name.trim();
  const unchanged = trimmed === currentName;
  const emptyError = trimmed === "" ? "Enter a name." : undefined;
  const nameError = emptyError ?? (unchanged ? undefined : checked.error);
  const error = nameError ?? saveError;
  const saveDisabled = !!nameError || (!unchanged && checked.checking) || isPending;

  return (
    <form
      className={compact ? "inline-rename inline-rename--compact" : "inline-rename"}
      onSubmit={(event) => {
        event.preventDefault();
        if (unchanged) onDone();
        else onSave(trimmed);
      }}
      onKeyDown={(event) => {
        // Escape leaves the editor, not the window around it.
        if (event.key === "Escape") {
          event.stopPropagation();
          onDone();
        }
      }}
    >
      <div className="inline-rename__row">
        <label htmlFor={inputId} className="sr-only">
          Name
        </label>
        <input
          id={inputId}
          className="inline-rename__input"
          value={name}
          autoFocus
          aria-invalid={!!nameError}
          aria-describedby={messageId}
          onChange={(event) => setName(event.target.value)}
        />
        <IconButton
          label="Save"
          type="submit"
          className="inline-rename__save"
          disabled={saveDisabled}
        >
          <Check size={16} aria-hidden="true" />
        </IconButton>
        <IconButton label="Cancel" type="button" disabled={isPending} onClick={onDone}>
          <X size={16} aria-hidden="true" />
        </IconButton>
      </div>
      <p
        id={messageId}
        className={error ? "inline-rename__error" : compact ? "sr-only" : "inline-rename__hint"}
        role={error ? "alert" : undefined}
      >
        {error ?? hint}
      </p>
    </form>
  );
}
