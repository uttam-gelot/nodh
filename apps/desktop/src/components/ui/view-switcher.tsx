import type { LucideIcon } from "lucide-react";

export type ViewOption<T extends string> = { value: T; label: string; icon: LucideIcon };

type ViewSwitcherProps<T extends string> = {
  /** Names the group for screen readers, e.g. "File view mode". */
  label: string;
  value: T;
  options: ViewOption<T>[];
  onChange: (view: T) => void;
};

/**
 * Icon-and-label buttons that switch how a page lays out the same items. In a narrow
 * window the stylesheet hides the labels, so each button keeps its name in
 * `aria-label` and a `title` tooltip.
 */
export function ViewSwitcher<T extends string>({
  label,
  value,
  options,
  onChange,
}: ViewSwitcherProps<T>) {
  return (
    <div className="view-switcher" aria-label={label} role="group">
      {options.map((option) => {
        const Icon = option.icon;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={value === option.value}
            aria-label={option.label}
            title={option.label}
            onClick={() => onChange(option.value)}
          >
            <Icon size={15} aria-hidden="true" />
            <span className="view-switcher__label">{option.label}</span>
          </button>
        );
      })}
    </div>
  );
}
