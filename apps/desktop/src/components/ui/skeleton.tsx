import type { CSSProperties } from "react";

import { cn } from "@/lib/utils";

/** One placeholder bar. Hidden from screen readers. The parent announces the loading state. */
export function Skeleton({ className, style }: { className?: string; style?: CSSProperties }) {
  return <span className={cn("skeleton", className)} style={style} aria-hidden="true" />;
}

type SkeletonListProps = {
  /** Read by screen readers in place of the placeholder shapes, for example "Loading Flows". */
  label: string;
  /** "row" draws file-row lines. "card" draws grid cards like the Flow and Location grids. */
  variant?: "row" | "card";
  count?: number;
  className?: string;
};

// Fixed widths per row, so the placeholders look like real names and not a table of equal bars.
const nameWidths = ["46%", "32%", "58%", "38%", "51%", "27%", "44%", "35%"];

/**
 * A placeholder that has the shape of the content it replaces. The page does not jump
 * when the data arrives, and the user sees what kind of content is on the way.
 */
export function SkeletonList({ label, variant = "row", count = 6, className }: SkeletonListProps) {
  return (
    <div
      className={cn("skeleton-list", `skeleton-list--${variant}`, className)}
      role="status"
      aria-live="polite"
    >
      <span className="sr-only">{label}</span>
      {Array.from({ length: count }, (_, index) => {
        const width = nameWidths[index % nameWidths.length];
        return variant === "card" ? (
          <div key={index} className="skeleton-card" aria-hidden="true">
            <div className="skeleton-card__head">
              <Skeleton className="skeleton--icon" />
              <Skeleton className="skeleton--badge" />
            </div>
            <Skeleton className="skeleton--title" style={{ width }} />
            <Skeleton className="skeleton--text" style={{ width: "82%" }} />
            <Skeleton className="skeleton--text" style={{ width: "64%" }} />
          </div>
        ) : (
          <div key={index} className="skeleton-row" aria-hidden="true">
            <Skeleton className="skeleton--icon" />
            <span className="skeleton-row__text">
              <Skeleton className="skeleton--title" style={{ width }} />
              <Skeleton className="skeleton--text" style={{ width: `calc(${width} + 14%)` }} />
            </span>
            <Skeleton className="skeleton--size" />
            <Skeleton className="skeleton--badge" />
          </div>
        );
      })}
    </div>
  );
}
