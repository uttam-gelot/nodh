import type { StatusTone } from "@/components/ui/status-badge";
import { getFlowStatus } from "@/features/flows/flow-status";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import type { BackupProgress } from "@/schemas/backup-operation";
import type { BackupScheduleSettings } from "@/schemas/backup-schedule";
import type { CatalogStats } from "@/schemas/catalog-stats";
import type { FlowRunSummary } from "@/schemas/flow-runs";

/**
 * Where a card sits. The desk (top) holds what gets backed up; the shelf (bottom) holds
 * where the copies go. A Location used both ways gets one card in each place.
 */
export type CardRole = "source" | "destination";

/** One card on Home: a Location in one role. */
export type HomeCard = {
  /** Unique on the page: the same Location can show on the desk and on the shelf. */
  key: string;
  role: CardRole;
  location: LocationSummary;
  /** Flows that start (desk) or end (shelf) at this card. Empty for a new Location. */
  flows: FlowSummary[];
};

export type HomeMap = { desk: HomeCard[]; shelf: HomeCard[] };

/** How a line between two cards looks. Calm lines show only while a card is active. */
export type LineTone = "calm" | "running" | "warning" | "error";

/** The page-wide key of a Location's card in one role. */
export function cardKey(role: CardRole, locationId: number) {
  return `${role}:${locationId}`;
}

/**
 * Splits the saved Locations between the desk and the shelf by the role their Flows give
 * them. A Location in no Flow yet goes where it most likely belongs: a folder on the desk,
 * a drive or a bucket on the shelf.
 */
export function buildHomeMap(locations: LocationSummary[], flows: FlowSummary[]): HomeMap {
  const map: HomeMap = { desk: [], shelf: [] };
  for (const location of locations) {
    const from = flows.filter((flow) => flow.source.id === location.id);
    const to = flows.filter((flow) => flow.destination.id === location.id);
    const unused = from.length === 0 && to.length === 0;
    const onDesk = from.length > 0 || (unused && location.location_type === "folder");
    const onShelf = to.length > 0 || (unused && location.location_type !== "folder");
    if (onDesk) {
      map.desk.push({ key: cardKey("source", location.id), role: "source", location, flows: from });
    }
    if (onShelf) {
      map.shelf.push({
        key: cardKey("destination", location.id),
        role: "destination",
        location,
        flows: to,
      });
    }
  }
  return { desk: sortCards(map.desk), shelf: sortCards(map.shelf) };
}

/**
 * How a card's Location stands right now. Home shows it with the card's border:
 * `away` is a drive that is not plugged in, `problem` a place nodh cannot reach.
 */
export type PlaceState = "ready" | "away" | "problem";

export function placeState(location: LocationSummary): PlaceState {
  if (location.reachability === "reachable") return "ready";
  if (location.reachability === "missing_drive") return "away";
  return "problem";
}

/**
 * Where a card sorts in its row: what is copying now first, then what needs the user,
 * then what is fine, and drives that are away last. Lower comes first.
 */
export function cardRank(card: HomeCard, now = Date.now()): number {
  if (card.flows.some((flow) => flow.last_run_status === "running")) return 0;
  if (placeState(card.location) === "problem") return 1;
  const notes = card.flows.map((flow) => chipNote(flow, now));
  if (notes.some((note) => note?.tone === "failed")) return 1;
  // A folder in no Flow has no copy at all.
  if (card.role === "source" && card.flows.length === 0) return 2;
  if (notes.some((note) => note?.tone === "stale")) return 2;
  if (placeState(card.location) === "away") return 4;
  return 3;
}

/** Sorts a row by rank, then by name, so the order is the same on every visit. */
export function sortCards(cards: HomeCard[], now = Date.now()): HomeCard[] {
  return cards
    .map((card) => ({ card, rank: cardRank(card, now) }))
    .sort((a, b) => a.rank - b.rank || a.card.location.name.localeCompare(b.card.location.name))
    .map(({ card }) => card);
}

/**
 * The line tone for a Flow. A healthy Flow's line is faint; a run or a problem stands out.
 */
export function lineTone(flow: FlowSummary): LineTone {
  return toneOf(getFlowStatus(flow).tone);
}

function toneOf(tone: StatusTone): LineTone {
  if (tone === "running") return "running";
  if (tone === "failed") return "error";
  if (tone === "needs-backup" || tone === "missing") return "warning";
  return "calm";
}

/** Days after its last copy when a Flow's copy counts as old. */
export const STALE_DAYS = 7;
const DAY_MS = 24 * 60 * 60 * 1000;

/** What a folder's chip for one Flow says after the drive's name. */
export type ChipNote = { text: string; tone: "calm" | "stale" | "failed" };

/**
 * The short note on a folder's chip. A drive that is away is not a problem by itself:
 * the chip only speaks up when the copy failed, stopped, never ran, or grew old.
 */
export function chipNote(flow: FlowSummary, now = Date.now()): ChipNote | null {
  if (flow.last_run_status === "running") return { text: "copying", tone: "calm" };
  if (flow.source.reachability !== "reachable") return { text: "folder missing", tone: "failed" };
  if (flow.last_run_status === "failed") return { text: "failed", tone: "failed" };
  if (flow.last_run_status === "interrupted") return { text: "stopped", tone: "stale" };
  if (flow.last_run_status === null || flow.last_run_at === null) {
    return { text: "not copied yet", tone: "stale" };
  }
  const days = Math.floor((now - Date.parse(flow.last_run_at)) / DAY_MS);
  if (days >= STALE_DAYS) return { text: `${days} days old`, tone: "stale" };
  return null;
}

/**
 * The Flows into this place that a backup run would help now: the place is reachable,
 * the folder is there, and the copy is not current.
 */
export function flowsToBringUpToDate(card: HomeCard, now = Date.now()): FlowSummary[] {
  if (card.location.reachability !== "reachable") return [];
  return card.flows.filter((flow) => {
    const note = chipNote(flow, now);
    return note !== null && note.text !== "copying" && note.text !== "folder missing";
  });
}

/** The numbers in the strip under the desk. Null parts mean the catalog has none yet. */
export type HomeTotals = {
  /** Files with at least one copy, out of every file the Flows know about. */
  copied: number;
  known: number;
  /** Share of known files with a copy, 0–100, or null with no files. */
  copiedPercent: number | null;
  /** Share of copied files read back and checked, 0–100, or null with none copied. */
  verifiedPercent: number | null;
  /** Files whose last copy failed. */
  failed: number;
};

/** Totals over the given Flows only, so a forgotten Flow's rows do not count. */
export function homeTotals(stats: CatalogStats, flows: FlowSummary[]): HomeTotals {
  const ids = new Set(flows.map((flow) => flow.id));
  let verified = 0;
  let copied = 0;
  let pending = 0;
  let failed = 0;
  for (const row of stats.flows) {
    if (!ids.has(row.flow_id)) continue;
    verified += row.verified.files;
    copied += row.copied.files;
    pending += row.pending.files;
    failed += row.failed.files;
  }
  const withCopy = verified + copied;
  const known = withCopy + pending + failed;
  return {
    copied: withCopy,
    known,
    copiedPercent: known === 0 ? null : (withCopy / known) * 100,
    verifiedPercent: withCopy === 0 ? null : (verified / withCopy) * 100,
    failed,
  };
}

/**
 * The copies in progress, in a stable order (by Flow id), so the one Home names does not
 * jump between Flows as progress events arrive.
 */
export function liveCopies(
  activeByFlow: Record<number, BackupProgress | undefined>,
): BackupProgress[] {
  return Object.values(activeByFlow)
    .filter((progress): progress is BackupProgress => progress !== undefined)
    .sort((a, b) => a.flow_id - b.flow_id);
}

/** The newest finished backup that copied without failing, or null when there is none. */
export function latestBackup(runs: FlowRunSummary[]): FlowRunSummary | null {
  const endOf = (run: FlowRunSummary) => Date.parse(run.finished_at ?? run.started_at);
  let latest: FlowRunSummary | null = null;
  for (const run of runs) {
    if (run.kind !== "backup" || run.status !== "complete") continue;
    if (!latest || endOf(run) > endOf(latest)) latest = run;
  }
  return latest;
}

/** One local calendar day of runs: those that went well, and those that failed or stopped. */
export type RunDay = { date: Date; ok: number; trouble: number };

/**
 * The runs of the last `days` local days, oldest day first and today last. A day with no
 * run is kept at zero, so a gap in the rhythm shows as a gap.
 */
export function dailyRuns(runs: FlowRunSummary[], days: number, now: Date): RunDay[] {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const result: RunDay[] = Array.from({ length: days }, (_, index) => ({
    date: new Date(today.getFullYear(), today.getMonth(), today.getDate() - (days - 1 - index)),
    ok: 0,
    trouble: 0,
  }));
  const byDay = new Map(result.map((day) => [day.date.toDateString(), day]));
  for (const run of runs) {
    const day = byDay.get(new Date(run.started_at).toDateString());
    if (!day) continue;
    if (run.status === "failed" || run.status === "interrupted") day.trouble += 1;
    else day.ok += 1;
  }
  return result;
}

/**
 * Where each line crosses the hub, in the order of `sourceXs`. Lanes are spread evenly
 * across the hub and given out from left to right in the order of the lines' folders, so
 * the lines above the hub never cross each other.
 */
export function hubLanes(sourceXs: number[], left: number, right: number, inset: number): number[] {
  const start = left + inset;
  const span = Math.max(right - inset - start, 0);
  const order = sourceXs
    .map((x, index) => ({ x, index }))
    .sort((a, b) => a.x - b.x || a.index - b.index);
  const lanes = new Array<number>(sourceXs.length);
  order.forEach(({ index }, rank) => {
    lanes[index] = Math.round(start + (span * (rank + 0.5)) / sourceXs.length);
  });
  return lanes;
}

/** A scheduled backup still to come. */
export type Upcoming = { flow: FlowSummary; at: Date };

/**
 * The next scheduled backup of each Flow that has one, soonest first, at most `limit`.
 * A time already past is left out: an overdue backup is listed under "Needs you" instead.
 * `schedules` is in the order of `flows`, as `useBackupSchedules` returns it.
 */
export function upcomingBackups(
  flows: FlowSummary[],
  schedules: (BackupScheduleSettings | undefined)[],
  now: Date,
  limit: number,
): Upcoming[] {
  return flows
    .flatMap((flow, index): Upcoming[] => {
      const due = schedules[index]?.next_due_at;
      const time = due ? Date.parse(due) : NaN;
      return Number.isNaN(time) || time <= now.getTime() ? [] : [{ flow, at: new Date(time) }];
    })
    .sort((a, b) => a.at.getTime() - b.at.getTime())
    .slice(0, limit);
}

/** "Today 21:00", "Tomorrow 09:00", "Fri 09:00", or "18 Dec 09:00" a week or more ahead. */
export function dueLabel(at: Date, now: Date): string {
  const time = at.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const dayOf = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
  const days = Math.round((dayOf(at).getTime() - dayOf(now).getTime()) / 86_400_000);
  if (days === 0) return `Today ${time}`;
  if (days === 1) return `Tomorrow ${time}`;
  if (days > 1 && days < 7) {
    return `${at.toLocaleDateString(undefined, { weekday: "short" })} ${time}`;
  }
  return `${at.toLocaleDateString(undefined, { day: "numeric", month: "short" })} ${time}`;
}
