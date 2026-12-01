import { useState, type ReactNode } from "react";
import { Plus, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { FormField } from "@/components/ui/form-field";
import { IconButton } from "@/components/ui/icon-button";

type PatternListEditorProps = {
  /** Prefix for the field ids, unique on the page. */
  id: string;
  title: string;
  description: ReactNode;
  patterns: string[];
  /** Shown in place of the list when it is empty. */
  emptyText: string;
  /**
   * Adds one pattern. Return false (or a promise of false) to keep the typed text, for
   * example when a save fails.
   */
  onAdd: (pattern: string) => boolean | Promise<boolean>;
  onRemove: (pattern: string) => void;
  disabled?: boolean;
};

/**
 * The one editor for a list of exclude patterns: each pattern on its own row with a
 * remove button, and a field with an Add button under the list. The Edit Flow dialog and
 * the global list in Settings both use it, so the two look and behave the same.
 */
export function PatternListEditor({
  id,
  title,
  description,
  patterns,
  emptyText,
  onAdd,
  onRemove,
  disabled = false,
}: PatternListEditorProps) {
  const [draft, setDraft] = useState("");
  const pattern = draft.trim();
  const duplicate = pattern !== "" && patterns.includes(pattern);

  const add = async () => {
    if (!pattern || duplicate || disabled) return;
    if (await onAdd(pattern)) setDraft("");
  };

  return (
    <fieldset className="pattern-list" disabled={disabled}>
      <legend>{title}</legend>
      <p className="pattern-list__note">{description}</p>
      {patterns.length ? (
        <ul aria-label={title}>
          {patterns.map((item) => (
            <li key={item}>
              <code>{item}</code>
              <IconButton
                label={`Remove ${item}`}
                type="button"
                className="icon-button--small"
                onClick={() => onRemove(item)}
              >
                <X size={14} aria-hidden="true" />
              </IconButton>
            </li>
          ))}
        </ul>
      ) : (
        <p className="pattern-list__note">{emptyText}</p>
      )}
      <div className="pattern-list__add">
        <FormField
          id={`${id}-new`}
          label="Add a pattern"
          value={draft}
          placeholder="*.tmp"
          spellCheck={false}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              void add();
            }
          }}
          error={duplicate ? `"${pattern}" is already in the list.` : undefined}
        />
        <Button
          type="button"
          disabled={!pattern || duplicate || disabled}
          onClick={() => void add()}
        >
          <Plus size={15} aria-hidden="true" /> Add
        </Button>
      </div>
    </fieldset>
  );
}
