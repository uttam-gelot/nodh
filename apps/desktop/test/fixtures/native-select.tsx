import type { SelectOption } from "@/components/ui/select";

/**
 * A native stand-in for the app's Radix Select. A Radix Select opened inside a Radix
 * Dialog loops focus forever under jsdom, so dialog tests swap in this element.
 */
export function NativeSelect(props: {
  value: string;
  options: SelectOption[];
  onValueChange: (value: string) => void;
  id?: string;
  "aria-label"?: string;
  disabled?: boolean;
}) {
  return (
    <select
      id={props.id}
      aria-label={props["aria-label"]}
      disabled={props.disabled}
      value={props.value}
      onChange={(event) => props.onValueChange(event.target.value)}
    >
      {props.options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </select>
  );
}
