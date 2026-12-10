import { lineTone, type LineTone } from "@/features/home/home-map";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/** What each line colour means, in the order a user should care about it. */
const KEYS: { tone: LineTone; label: string }[] = [
  { tone: "calm", label: "Copy is fine" },
  { tone: "running", label: "Copying now" },
  { tone: "warning", label: "Copy is old or a place is away" },
  { tone: "error", label: "Last copy failed" },
];

/**
 * A key for the lines between folders and drives. It lists only the colours on screen,
 * so it stays one short row; the calm line is always explained, as it is the most common.
 */
export function HomeLegend({ flows }: { flows: FlowSummary[] }) {
  if (flows.length === 0) return null;
  const shown = new Set<LineTone>(["calm", ...flows.map(lineTone)]);
  return (
    <ul className="home-legend" aria-label="What the lines mean">
      {KEYS.filter((key) => shown.has(key.tone)).map((key) => (
        <li key={key.tone} className={`home-legend__key home-legend__key--${key.tone}`}>
          <svg viewBox="0 0 24 8" aria-hidden="true">
            <line x1="2" y1="4" x2="22" y2="4" />
          </svg>
          {key.label}
        </li>
      ))}
    </ul>
  );
}
