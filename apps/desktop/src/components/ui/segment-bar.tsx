import type { CSSProperties, ReactNode } from "react";
import { Link } from "react-router-dom";

import { Tooltip } from "@/components/ui/tooltip";

/** One part of a {@link SegmentBar}. */
export type Segment = {
  key: string;
  label: string;
  value: number;
  /** A CSS color, normally a token: `var(--success)`. */
  color: string;
  /** Text after the label in the legend and tooltip: "1,204 files · 3.1 GB". */
  detail: string;
  /** Where a click on the segment or its legend entry goes. */
  to?: string;
};

/** Segments thinner than this still show, so a small non-zero part is never hidden. */
const MIN_SEGMENT_PERCENT = 0.6;

function LegendLabel({ segment }: { segment: Segment }) {
  return (
    <>
      <span className="segment-bar__swatch" style={{ background: segment.color }} />
      <span className="segment-bar__name">{segment.label}</span>
      <span className="segment-bar__detail">{segment.detail}</span>
    </>
  );
}

/**
 * One horizontal bar split into parts, with a legend that names every part and its
 * value. A bar instead of a pie: it reads better and fits the page width.
 *
 * Identity is never color alone: the legend is always visible, and the bar itself is
 * hidden from screen readers, which read the legend list instead.
 */
export function SegmentBar({
  segments,
  label,
  footer,
}: {
  segments: Segment[];
  /** Names the bar for screen readers: "Backup health". */
  label: string;
  footer?: ReactNode;
}) {
  const visible = segments.filter((segment) => segment.value > 0);
  const total = visible.reduce((sum, segment) => sum + segment.value, 0);

  return (
    <div className="segment-bar">
      <div className="segment-bar__track" aria-hidden="true">
        {visible.map((segment, index) => (
          <Tooltip
            key={segment.key}
            content={
              <>
                <strong>{segment.label}</strong>
                <br />
                {segment.detail}
              </>
            }
          >
            <span
              className="segment-bar__part"
              style={
                {
                  "--part": `${Math.max((segment.value / total) * 100, MIN_SEGMENT_PERCENT)}`,
                  "--i": index,
                  background: segment.color,
                } as CSSProperties
              }
            />
          </Tooltip>
        ))}
      </div>
      <ul className="segment-bar__legend" aria-label={label}>
        {visible.map((segment) => (
          <li key={segment.key}>
            {segment.to ? (
              <Link className="segment-bar__entry segment-bar__entry--link" to={segment.to}>
                <LegendLabel segment={segment} />
              </Link>
            ) : (
              <span className="segment-bar__entry">
                <LegendLabel segment={segment} />
              </span>
            )}
          </li>
        ))}
      </ul>
      {footer}
    </div>
  );
}
