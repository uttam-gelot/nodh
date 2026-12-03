import { formatRelativeTime } from "@/lib/format";

/**
 * A timestamp shown as "3 hours ago", with the full date and time on hover. Falls back to
 * the raw value when it does not parse, so a bad timestamp is visible rather than hidden.
 */
export function RelativeTime({ value }: { value: string }) {
  const date = new Date(value);
  const relative = formatRelativeTime(value);
  if (relative === null) return <>{value}</>;
  return (
    <time dateTime={value} title={date.toLocaleString()}>
      {relative}
    </time>
  );
}
