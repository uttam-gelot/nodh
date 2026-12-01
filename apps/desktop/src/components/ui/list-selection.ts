import { useCallback, type KeyboardEvent } from "react";

type ListSelectionOptions = {
  keys: string[];
  selectedKey?: string;
  onSelectedKeyChange?: (key: string) => void;
};

/** Provides predictable keyboard movement for file-like lists and virtualized rows. */
export function useListSelection({ keys, selectedKey, onSelectedKeyChange }: ListSelectionOptions) {
  const selectAt = useCallback(
    (index: number) => {
      const key = keys[Math.max(0, Math.min(index, keys.length - 1))];
      if (key !== undefined) onSelectedKeyChange?.(key);
    },
    [keys, onSelectedKeyChange],
  );

  const selectRelative = useCallback(
    (offset: number) => {
      if (keys.length === 0) return;
      const currentIndex = selectedKey ? keys.indexOf(selectedKey) : 0;
      selectAt((currentIndex < 0 ? 0 : currentIndex) + offset);
    },
    [keys, selectAt, selectedKey],
  );

  const onKeyDown = useCallback(
    (event: KeyboardEvent) => {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        selectRelative(1);
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        selectRelative(-1);
      } else if (event.key === "Home") {
        event.preventDefault();
        selectAt(0);
      } else if (event.key === "End") {
        event.preventDefault();
        selectAt(keys.length - 1);
      }
    },
    [keys.length, selectAt, selectRelative],
  );

  return { onKeyDown };
}
