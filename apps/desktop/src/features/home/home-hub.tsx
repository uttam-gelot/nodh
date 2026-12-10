import { forwardRef } from "react";
import { Link } from "react-router-dom";
import { ArrowRight } from "lucide-react";

import { useCatalogStats } from "@/app/queries";
import { HomeNow } from "@/features/home/home-activity";
import { homeTotals } from "@/features/home/home-map";
import { AutoBackupControl } from "@/features/operations/auto-backup-control";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/** The ring's drawing box and stroke. CSS sets its size on screen. */
const RING = 40;
const RING_STROKE = 6;

function percentText(value: number) {
  // 99.96% is not 100%: round down near the top so "100%" only shows when it is true.
  const rounded = value >= 99.95 && value < 100 ? 99.9 : Math.round(value * 10) / 10;
  return `${rounded.toLocaleString(undefined, { maximumFractionDigits: 1 })}%`;
}

/** A ring that fills with the share of files that have a copy. */
function CopyRing({ percent }: { percent: number }) {
  const radius = (RING - RING_STROKE) / 2;
  const length = 2 * Math.PI * radius;
  return (
    <svg className="home-hub__ring" viewBox={`0 0 ${RING} ${RING}`} aria-hidden="true">
      <circle className="home-hub__ring-track" cx={RING / 2} cy={RING / 2} r={radius} />
      <circle
        className="home-hub__ring-fill"
        cx={RING / 2}
        cy={RING / 2}
        r={radius}
        strokeDasharray={`${(percent / 100) * length} ${length}`}
        transform={`rotate(-90 ${RING / 2} ${RING / 2})`}
      />
    </svg>
  );
}

/**
 * The centre of Home, where every Flow's line passes through: how much has a copy, what is
 * copying now (or when the last copy finished), what needs the user and the one button
 * that backs up everything plugged in. Tall between the side panels; a wide strip when
 * Home is too short for them (see globals.css).
 */
export const HomeHub = forwardRef<
  HTMLElement,
  {
    flows: FlowSummary[];
    /** Things on the "Needs you" list. The panel can hide, so the hub keeps the count. */
    needs: number;
  }
>(function HomeHub({ flows, needs }, ref) {
  const stats = useCatalogStats();
  const totals = stats.data ? homeTotals(stats.data, flows) : null;

  return (
    <section ref={ref} className="home-hub" aria-label="Backup summary">
      {totals && totals.copiedPercent !== null ? (
        <div className="home-hub__summary">
          <CopyRing percent={totals.copiedPercent} />
          <div className="home-hub__totals">
            <strong>{percentText(totals.copiedPercent)} have a copy</strong>
            <small>
              {totals.copied.toLocaleString()} of {totals.known.toLocaleString()} files
              {totals.verifiedPercent !== null
                ? ` · ${percentText(totals.verifiedPercent)} read back and matched`
                : null}
            </small>
          </div>
        </div>
      ) : (
        <div className="home-hub__summary">
          <strong>Nothing copied yet</strong>
        </div>
      )}
      <HomeNow flows={flows} />
      {totals && totals.failed > 0 ? (
        <Link className="home-hub__alert" to="/overview">
          {totals.failed.toLocaleString()} {totals.failed === 1 ? "file needs" : "files need"} you
          <ArrowRight size={13} strokeWidth={2.4} aria-hidden="true" />
        </Link>
      ) : needs > 0 ? (
        <Link className="home-hub__alert" to="/overview">
          {needs} {needs === 1 ? "thing needs" : "things need"} you
          <ArrowRight size={13} strokeWidth={2.4} aria-hidden="true" />
        </Link>
      ) : null}
      <div className="home-hub__action">
        <AutoBackupControl variant="primary" />
      </div>
    </section>
  );
});
