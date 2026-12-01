import { type ThemePreference, useThemeStore } from "@/app/theme-store";
import { Select } from "@/components/ui/select";

const THEME_OPTIONS: Array<{ value: ThemePreference; label: string }> = [
  { value: "system", label: "Match system" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

function isThemePreference(value: string): value is ThemePreference {
  return THEME_OPTIONS.some((option) => option.value === value);
}

/** The theme preference dropdown. "Match system" is the default for a new install. */
export function ThemePicker({ id }: { id?: string }) {
  const preference = useThemeStore((state) => state.preference);
  const setPreference = useThemeStore((state) => state.setPreference);

  return (
    <Select
      id={id}
      aria-label="Theme"
      value={preference}
      options={THEME_OPTIONS}
      onValueChange={(next) => {
        if (isThemePreference(next)) setPreference(next);
      }}
    />
  );
}
