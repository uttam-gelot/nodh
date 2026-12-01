import { useVirtualizer } from "@tanstack/react-virtual";
import { useMemo, useRef, type ReactNode } from "react";

import { useListSelection } from "@/components/ui/list-selection";

type VirtualizedListProps<TItem> = {
  items: TItem[];
  getKey: (item: TItem, index: number) => string;
  renderItem: (item: TItem, index: number, selected: boolean) => ReactNode;
  ariaLabel: string;
  className?: string;
  selectedKey?: string;
  onSelectedKeyChange?: (key: string) => void;
  estimateSize?: number;
  height?: number | string;
};

/** Keeps large file-like lists fast while leaving row layout and content to the caller. */
export function VirtualizedList<TItem>({
  items,
  getKey,
  renderItem,
  ariaLabel,
  className,
  selectedKey,
  onSelectedKeyChange,
  estimateSize = 44,
  height = 420,
}: VirtualizedListProps<TItem>) {
  const parentRef = useRef<HTMLDivElement>(null);
  const keys = useMemo(() => items.map(getKey), [getKey, items]);
  const selection = useListSelection({ keys, selectedKey, onSelectedKeyChange });
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => estimateSize,
    getItemKey: (index) => keys[index] ?? index,
    initialRect: { height: typeof height === "number" ? height : 600, width: 0 },
    overscan: 6,
  });
  const virtualItems = virtualizer.getVirtualItems();
  const rows =
    virtualItems.length > 0
      ? virtualItems.map((virtualItem) => ({
          index: virtualItem.index,
          key: String(virtualItem.key),
          size: virtualItem.size,
          start: virtualItem.start,
        }))
      : items.slice(0, 40).map((_, index) => ({
          index,
          key: keys[index] ?? String(index),
          size: estimateSize,
          start: index * estimateSize,
        }));

  return (
    <div
      ref={parentRef}
      className={["virtualized-list", className].filter(Boolean).join(" ")}
      style={{ height }}
      role="listbox"
      aria-label={ariaLabel}
      aria-activedescendant={selectedKey ? `virtual-row-${selectedKey}` : undefined}
      tabIndex={0}
      onKeyDown={selection.onKeyDown}
    >
      <div className="virtualized-list__content" style={{ height: virtualizer.getTotalSize() }}>
        {rows.map((row) => {
          const item = items[row.index];
          if (item === undefined) return null;

          const key = keys[row.index] ?? row.key;
          const selected = key === selectedKey;

          return (
            <div
              key={key}
              id={`virtual-row-${key}`}
              className="virtualized-list__row"
              role="option"
              aria-selected={selected}
              style={{
                height: row.size,
                transform: `translateY(${row.start}px)`,
              }}
              onClick={() => onSelectedKeyChange?.(key)}
            >
              {renderItem(item, row.index, selected)}
            </div>
          );
        })}
      </div>
    </div>
  );
}
