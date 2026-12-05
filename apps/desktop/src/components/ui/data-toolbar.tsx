import { Filter, Search } from "lucide-react";
import type { InputHTMLAttributes, ReactNode } from "react";

import { IconButton } from "@/components/ui/icon-button";

type DataToolbarProps = {
  label: string;
  /** The search field. `data-*` attributes pass through to the input. */
  search?: InputHTMLAttributes<HTMLInputElement> & {
    label: string;
    [data: `data-${string}`]: string | undefined;
  };
  filterCount?: number;
  onFilterClick?: () => void;
  filterMenu?: ReactNode;
  children?: ReactNode;
};

/** A compact toolbar slot for search, filters, sorting, and screen-specific actions. */
export function DataToolbar({
  label,
  search,
  filterCount = 0,
  onFilterClick,
  filterMenu,
  children,
}: DataToolbarProps) {
  const searchLabel = search?.label;
  const searchProps = search
    ? (({ label, ...inputProps }) => {
        void label;
        return inputProps;
      })(search)
    : undefined;

  return (
    <div className="data-toolbar" role="toolbar" aria-label={label}>
      {search ? (
        <label className="data-toolbar__search">
          <Search size={15} aria-hidden="true" />
          <span className="sr-only">{searchLabel}</span>
          <input
            {...searchProps}
            type="search"
            aria-label={searchLabel}
            placeholder={search?.placeholder ?? "Search"}
          />
        </label>
      ) : null}
      <div className="data-toolbar__actions">
        {filterMenu}
        {!filterMenu && onFilterClick ? (
          <IconButton
            label={filterCount > 0 ? `Filters, ${filterCount} active` : "Filters"}
            type="button"
            onClick={onFilterClick}
          >
            <Filter size={16} aria-hidden="true" />
            {filterCount > 0 ? <span className="data-toolbar__count">{filterCount}</span> : null}
          </IconButton>
        ) : null}
        {children}
      </div>
    </div>
  );
}
