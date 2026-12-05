import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/** One number on a card: "Backed up" and "1,204 files · 3.1 GB". */
export type CardStat = { label: string; value: ReactNode };

/**
 * A row of small numbers on a Flow or Location card. Labels above values, split by
 * thin dividers, so three numbers read as one strip and not as three badges.
 *
 * Spans, not a `dl`: the cards are buttons and links, which take phrasing content only.
 */
export function CardStats({ stats, className }: { stats: CardStat[]; className?: string }) {
  if (stats.length === 0) return null;
  return (
    <span className={cn("card-stats", className)}>
      {stats.map((stat) => (
        <span key={stat.label} className="card-stats__item">
          <span className="card-stats__label">{stat.label} </span>
          <span className="card-stats__value">{stat.value}</span>
        </span>
      ))}
    </span>
  );
}
