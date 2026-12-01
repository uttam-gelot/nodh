import {
  ArrowDownAZ,
  ArrowDownWideNarrow,
  ArrowUpAZ,
  ArrowUpNarrowWide,
  Check,
  ChevronDown,
} from "lucide-react";

import { Menu, MenuContent, MenuItem, MenuTrigger } from "@/components/ui/menu";

export type SortDirection = "asc" | "desc";

type SortMenuProps<TKey extends string> = {
  /** Accessible name for the trigger, for example "Sort backed-up files". */
  label: string;
  /** Every sort field and its visible name, in menu order. */
  fields: Record<TKey, string>;
  sortKey: TKey;
  sortDirection: SortDirection;
  onSortKey: (key: TKey) => void;
  onSortDirection: (direction: SortDirection) => void;
};

/** One sort control for every file-like list, so Browse and Changes sort the same way. */
export function SortMenu<TKey extends string>({
  label,
  fields,
  sortKey,
  sortDirection,
  onSortKey,
  onSortDirection,
}: SortMenuProps<TKey>) {
  const DirectionIcon = sortDirection === "asc" ? ArrowUpAZ : ArrowDownAZ;

  return (
    <Menu>
      <MenuTrigger asChild>
        <button type="button" className="file-sort-trigger" aria-label={label}>
          <DirectionIcon size={16} aria-hidden="true" />
          <span>{fields[sortKey]}</span>
          <ChevronDown size={15} aria-hidden="true" />
        </button>
      </MenuTrigger>
      <MenuContent className="file-sort-menu" align="end" sideOffset={6}>
        <div className="file-sort-menu__section" aria-label="Sort field">
          {(Object.keys(fields) as TKey[]).map((key) => (
            <MenuItem key={key} className="file-sort-menu__item" onSelect={() => onSortKey(key)}>
              <span className="file-sort-menu__check">
                {sortKey === key ? <Check size={13} aria-hidden="true" /> : null}
              </span>
              <span>{fields[key]}</span>
            </MenuItem>
          ))}
        </div>
        <div className="file-sort-menu__section" aria-label="Sort direction">
          <MenuItem className="file-sort-menu__item" onSelect={() => onSortDirection("asc")}>
            <span className="file-sort-menu__check">
              {sortDirection === "asc" ? <Check size={13} aria-hidden="true" /> : null}
            </span>
            <ArrowUpNarrowWide size={15} aria-hidden="true" />
            <span>Ascending</span>
          </MenuItem>
          <MenuItem className="file-sort-menu__item" onSelect={() => onSortDirection("desc")}>
            <span className="file-sort-menu__check">
              {sortDirection === "desc" ? <Check size={13} aria-hidden="true" /> : null}
            </span>
            <ArrowDownWideNarrow size={15} aria-hidden="true" />
            <span>Descending</span>
          </MenuItem>
        </div>
      </MenuContent>
    </Menu>
  );
}
