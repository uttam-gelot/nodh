import type { ReactNode } from "react";
import { Check, Filter } from "lucide-react";

import {
  Menu,
  MenuCheckboxItem,
  MenuContent,
  MenuItemIndicator,
  MenuTrigger,
} from "@/components/ui/menu";

/** One group of checkboxes, such as Kind or State. */
export type FilterSection = {
  title: string;
  /** Lays the options out in two columns, for groups of short labels. */
  columns?: 2;
  options: { value: string; label: string }[];
  selected: string[];
  onToggle: (value: string) => void;
};

type FilterMenuProps = {
  /** Accessible name of the trigger, for example "File filters". */
  label: string;
  sections: FilterSection[];
  /** Active filters set by `children` fields, added to the count on the trigger. */
  extraActive?: number;
  onClear: () => void;
  /** Extra fields below the checkboxes, such as a size range. */
  children?: ReactNode;
};

/**
 * The Filters menu for every list in the app. Options in one section widen the
 * result (File or Folder). Sections narrow it (Folder and Failed). People expect
 * this from Finder and mail filters, and a flat list cannot express it.
 */
export function FilterMenu({
  label,
  sections,
  extraActive = 0,
  onClear,
  children,
}: FilterMenuProps) {
  const activeCount =
    sections.reduce((sum, section) => sum + section.selected.length, 0) + extraActive;

  return (
    <Menu>
      <MenuTrigger asChild>
        <button
          type="button"
          className="file-filter-trigger"
          aria-label={activeCount > 0 ? `${label}, ${activeCount} active` : label}
        >
          <Filter size={16} aria-hidden="true" />
          <span>Filters</span>
          {activeCount > 0 ? <strong>{activeCount}</strong> : null}
        </button>
      </MenuTrigger>
      <MenuContent className="file-filter-menu" align="end" sideOffset={6} aria-label={label}>
        <div className="file-filter-menu__header">
          <strong>Filters</strong>
          <button type="button" onClick={onClear} disabled={activeCount === 0}>
            Clear
          </button>
        </div>
        {sections
          .filter((section) => section.options.length > 0)
          .map((section) => (
            <div
              key={section.title}
              className={`file-filter-menu__section${section.columns === 2 ? " file-filter-menu__section--grid" : ""}`}
              role="group"
              aria-label={section.title}
            >
              <span className="file-filter-menu__title">{section.title}</span>
              {section.options.map((option) => (
                <MenuCheckboxItem
                  key={option.value}
                  className="file-filter-menu__item"
                  checked={section.selected.includes(option.value)}
                  onCheckedChange={() => section.onToggle(option.value)}
                  onSelect={(event) => event.preventDefault()}
                >
                  <span className="file-filter-menu__box">
                    <MenuItemIndicator>
                      <Check size={13} aria-hidden="true" />
                    </MenuItemIndicator>
                  </span>
                  <span>{option.label}</span>
                </MenuCheckboxItem>
              ))}
            </div>
          ))}
        {children}
      </MenuContent>
    </Menu>
  );
}

/** Adds the value when absent, removes it when present. */
export function toggleValue<T>(list: T[], value: T): T[] {
  return list.includes(value) ? list.filter((item) => item !== value) : [...list, value];
}

/** True when nothing in the section is selected, or the value is one of the selected. */
export function matchesAny<T>(selected: T[], value: T | null): boolean {
  return selected.length === 0 || (value !== null && selected.includes(value));
}
