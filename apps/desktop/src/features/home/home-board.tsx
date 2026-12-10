import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Link, useNavigate } from "react-router-dom";
import { Plus, TriangleAlert } from "lucide-react";

import { useCatalogStats, useDriveSpace } from "@/app/queries";
import { useAttentionItems } from "@/features/dashboard/attention-list";
import { CreateFlowDialog, type CreateFlowPrefill } from "@/features/flows/create-flow-dialog";
import { locationNumbers } from "@/features/flows/flow-stats";
import { getFlowStatus } from "@/features/flows/flow-status";
import { HomeRhythm } from "@/features/home/home-activity";
import { DeskCard, ShelfCard, type CardFrameProps } from "@/features/home/home-card";
import { HomeHub } from "@/features/home/home-hub";
import { HomeLegend } from "@/features/home/home-legend";
import {
  buildHomeMap,
  cardKey,
  hubLanes,
  lineTone,
  type CardRole,
  type HomeCard,
  type LineTone,
} from "@/features/home/home-map";
import { HomeComingUp, HomeDrives, HomeNeeds } from "@/features/home/home-panels";
import { useCardAnchors, type CardAnchor } from "@/features/home/use-card-anchors";
import { LocationDetailsDialog } from "@/features/locations/location-details-dialog";
import { currentPlatform } from "@/lib/platform";
import { cn } from "@/lib/utils";
import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";

/** Pointer travel, in px, that turns a press on the handle into a drag instead of a click. */
const DRAG_THRESHOLD = 4;

/** Where the Add Location window opens from Home, and comes back to after saving. */
const ADD_LOCATION = "/locations?add=1&returnTo=dashboard";

type Point = { x: number; y: number };

/** A press on a card's handle. It becomes a drag once the pointer moves far enough. */
type Press = {
  card: HomeCard;
  /** Where the press began, in window pixels (for the threshold) and board pixels (for the line). */
  start: Point;
  origin: Point;
  dragging: boolean;
  /** Pointer position in board pixels, for the line that follows it. */
  pointer: Point;
  /** The card under the pointer, if dropping there would make a Flow. */
  drop: { key: string; role: CardRole; locationId: number } | null;
};

/** The control points of a soft S-curve between two points, vertical at both ends. */
function controls(from: Point, to: Point): [Point, Point] {
  const bend = Math.max(Math.abs(to.y - from.y) / 2, 24);
  return [
    { x: from.x, y: from.y + bend },
    { x: to.x, y: to.y - bend },
  ];
}

/** The curve's segment without its start, to join onto a path that already ends at `from`. */
function bend(from: Point, to: Point) {
  const [a, b] = controls(from, to);
  return `C ${a.x} ${a.y}, ${b.x} ${b.y}, ${to.x} ${to.y}`;
}

function curve(from: Point, to: Point) {
  return `M ${from.x} ${from.y} ${bend(from, to)}`;
}

/** A line that bends into the hub at `lane`, runs straight through it, and bends out. */
function throughHub(from: Point, lane: number, hub: CardAnchor, to: Point) {
  return `M ${from.x} ${from.y} ${bend(from, { x: lane, y: hub.top })} L ${lane} ${hub.bottom} ${bend({ x: lane, y: hub.bottom }, to)}`;
}

/** The point at `t` (0 to 1) along the curve from `from` to `to`. */
function pointOn(from: Point, to: Point, t: number): Point {
  const [a, b] = controls(from, to);
  const u = 1 - t;
  const mix = (p0: number, p1: number, p2: number, p3: number) =>
    u * u * u * p0 + 3 * u * u * t * p1 + 3 * u * t * t * p2 + t * t * t * p3;
  return { x: mix(from.x, a.x, b.x, to.x), y: mix(from.y, a.y, b.y, to.y) };
}

/** Where a line's flag sits: low on the line, in the open space above the shelf. */
const FLAG_AT = 0.82;
/** Where a line's flag sits on the part from the hub down to the shelf. */
const FLAG_BELOW_HUB_AT = 0.5;

/** The hub's key among the measured cards. Every line passes through it. */
const HUB_KEY = "hub";
/** Space, in px, between the hub's side and its outermost lane. */
const HUB_INSET = 28;

/** The desk's heading names this computer the way its OS does. */
function deskLabel() {
  const platform = currentPlatform();
  if (platform === "macos") return "On this Mac";
  if (platform === "windows") return "On this PC";
  return "On this computer";
}

/**
 * The Flow a press would create. A press on a folder makes it the source; a press on a
 * drive makes it the destination, whichever way the user drags.
 */
function prefillFor(card: HomeCard, other?: { locationId: number }): CreateFlowPrefill {
  if (card.role === "source") {
    return { sourceId: card.location.id, destinationId: other?.locationId };
  }
  return { sourceId: other?.locationId, destinationId: card.location.id };
}

type Line = { flow: FlowSummary; tone: LineTone; d: string; mid: Point };

/** The first card in a row, for adding one more Location to it. */
function AddCard({ label, className }: { label: string; className: string }) {
  return (
    <Link className={cn("home-add", className)} to={ADD_LOCATION}>
      <Plus size={16} strokeWidth={2.4} aria-hidden="true" />
      <span>{label}</span>
    </Link>
  );
}

/**
 * Home's main area: folders on the desk at the top, the places that keep copies on the
 * shelf at the bottom, and a line for each Flow between them. Every line gathers through
 * the hub in the middle, with "Needs you" and the last two weeks on its left and drive
 * space and the next backups on its right. Hover a line to see its Flow's name; a line
 * with a problem carries a flag.
 */
export function HomeBoard({
  locations,
  flows,
}: {
  locations: LocationSummary[];
  flows: FlowSummary[];
}) {
  const navigate = useNavigate();
  const boardRef = useRef<HTMLDivElement>(null);
  const map = useMemo(() => buildHomeMap(locations, flows), [locations, flows]);
  const version = [map.desk, map.shelf]
    .map((row) => row.map((card) => card.key).join(","))
    .join("|");
  const { anchors, register } = useCardAnchors(boardRef, version);
  const attention = useAttentionItems(flows);
  const lonely = useMemo(() => map.desk.filter((card) => card.flows.length === 0), [map.desk]);

  const catalogStats = useCatalogStats();
  const driveSpace = useDriveSpace();
  const driveByLocation = useMemo(
    () =>
      new Map(
        (driveSpace.data ?? []).flatMap((drive) => drive.location_ids.map((id) => [id, drive])),
      ),
    [driveSpace.data],
  );

  const [activeKey, setActiveKey] = useState<string | null>(null);
  /** The line under the pointer, and the pointer in board pixels, for the name tag. */
  const [hover, setHover] = useState<{ flowId: number; at: Point } | null>(null);
  const hoveredFlow = hover?.flowId ?? null;
  const [press, setPress] = useState<Press | null>(null);
  const [prefill, setPrefill] = useState<CreateFlowPrefill | null>(null);
  const [detailsId, setDetailsId] = useState<number | null>(null);
  const details = locations.find((location) => location.id === detailsId);

  // The press lives in a ref for the window listeners and in state for drawing.
  const pressRef = useRef<Press | null>(null);
  const pressing = press !== null;

  // Window listeners for a press, so a drag keeps going when the pointer leaves the card.
  useEffect(() => {
    if (!pressing) return;
    const move = (event: PointerEvent) => {
      const current = pressRef.current;
      if (!current) return;
      const box = boardRef.current?.getBoundingClientRect();
      const dragging =
        current.dragging ||
        Math.hypot(event.clientX - current.start.x, event.clientY - current.start.y) >
          DRAG_THRESHOLD;
      const target = document
        .elementFromPoint(event.clientX, event.clientY)
        ?.closest<HTMLElement>("[data-home-card]");
      const key = target?.dataset.homeCard;
      const locationId = target ? Number(target.dataset.locationId) : NaN;
      const role: CardRole = key?.startsWith("source") ? "source" : "destination";
      const drop =
        key && Number.isFinite(locationId) && locationId !== current.card.location.id
          ? {
              key,
              role,
              locationId,
            }
          : null;
      pressRef.current = {
        ...current,
        dragging,
        pointer: { x: event.clientX - (box?.left ?? 0), y: event.clientY - (box?.top ?? 0) },
        drop,
      };
      setPress(pressRef.current);
    };
    const up = () => {
      const current = pressRef.current;
      if (current?.dragging && current.drop) {
        setPrefill(prefillFor(current.card, current.drop));
      } else if (current && !current.dragging) {
        setPrefill(prefillFor(current.card));
      }
      pressRef.current = null;
      setPress(null);
    };
    const cancel = () => {
      pressRef.current = null;
      setPress(null);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") cancel();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", escape);
    };
  }, [pressing]);

  const startPress = (card: HomeCard, event: ReactPointerEvent<HTMLButtonElement>) => {
    if (event.button !== 0) return;
    // No text selection or focus jump while the press may turn into a drag.
    event.preventDefault();
    const box = boardRef.current?.getBoundingClientRect();
    const here = { x: event.clientX - (box?.left ?? 0), y: event.clientY - (box?.top ?? 0) };
    pressRef.current = {
      card,
      start: { x: event.clientX, y: event.clientY },
      origin: here,
      dragging: false,
      pointer: here,
      drop: null,
    };
    setPress(pressRef.current);
  };

  const ends = flows.flatMap((flow) => {
    const from = anchors.get(cardKey("source", flow.source.id));
    const to = anchors.get(cardKey("destination", flow.destination.id));
    return from && to ? [{ flow, from, to }] : [];
  });
  const hub = anchors.get(HUB_KEY);
  const lanes = hub
    ? hubLanes(
        ends.map(({ from }) => from.x),
        hub.left,
        hub.right,
        HUB_INSET,
      )
    : [];
  const lines = ends.map(({ flow, from, to }, index): Line => {
    const start = { x: from.x, y: from.bottom };
    const end = { x: to.x, y: to.top };
    const lane = lanes[index];
    if (hub && lane !== undefined && hub.bottom > hub.top) {
      return {
        flow,
        tone: lineTone(flow),
        d: throughHub(start, lane, hub, end),
        mid: pointOn({ x: lane, y: hub.bottom }, end, FLAG_BELOW_HUB_AT),
      };
    }
    return { flow, tone: lineTone(flow), d: curve(start, end), mid: pointOn(start, end, FLAG_AT) };
  });
  const lit = (line: Line) =>
    hoveredFlow === line.flow.id ||
    activeKey === cardKey("source", line.flow.source.id) ||
    activeKey === cardKey("destination", line.flow.destination.id);
  const flagged = (line: Line) =>
    line.tone === "error" || line.flow.last_run_status === "interrupted";
  const hovered = lines.find((line) => line.flow.id === hoveredFlow);

  const frame = (card: HomeCard): CardFrameProps & { key: string } => ({
    key: card.key,
    card,
    active: activeKey === card.key,
    dropTarget: press?.drop?.key === card.key,
    cardRef: register(card.key),
    onActiveChange: (active) =>
      setActiveKey((current) => (active ? card.key : current === card.key ? null : current)),
    onOpen: () => setDetailsId(card.location.id),
    onHandlePointerDown: (event) => startPress(card, event),
    onHandleKey: () => setPrefill(prefillFor(card)),
  });
  const numbersFor = (card: HomeCard) =>
    catalogStats.data ? locationNumbers(catalogStats.data, flows, card.location.id) : null;

  return (
    <div ref={boardRef} className={cn("home-board", press?.dragging && "home-board--dragging")}>
      <svg className="home-board__lines" aria-hidden="true">
        {lines.map((line) => {
          const { flow, tone, d } = line;
          return (
            <g
              key={flow.id}
              className={cn("home-line", `home-line--${tone}`, lit(line) && "home-line--lit")}
            >
              <path className="home-line__stroke" d={d} />
              <path
                className="home-line__hit"
                d={d}
                onPointerMove={(event) => {
                  const box = boardRef.current?.getBoundingClientRect();
                  setHover({
                    flowId: flow.id,
                    at: { x: event.clientX - (box?.left ?? 0), y: event.clientY - (box?.top ?? 0) },
                  });
                }}
                onPointerLeave={() =>
                  setHover((current) => (current?.flowId === flow.id ? null : current))
                }
                onClick={() => navigate(`/flows/${flow.id}`)}
              />
            </g>
          );
        })}
        {press?.dragging ? (
          <path className="home-line home-line--draft" d={curve(press.origin, press.pointer)} />
        ) : null}
      </svg>
      {/* A flag for a problem of the Flow itself. A missing Location shows on its card. */}
      {lines.filter(flagged).map(({ flow, tone, mid }) => {
        const status = getFlowStatus(flow);
        return (
          <button
            key={flow.id}
            type="button"
            className={`home-line__flag home-line__flag--${tone}`}
            style={{ left: mid.x, top: mid.y }}
            onClick={() => navigate(`/flows/${flow.id}`)}
            aria-label={`${flow.name}: ${status.label}. Open Flow`}
          >
            <TriangleAlert size={12} aria-hidden="true" />
            <span>{status.label}</span>
          </button>
        );
      })}
      {hovered && hover ? (
        <span
          className="home-line__name"
          style={{ left: hover.at.x, top: hover.at.y }}
          aria-hidden="true"
        >
          {hovered.flow.name}
        </span>
      ) : null}

      <section className="home-desk" aria-label={deskLabel()}>
        <h2 className="home-heading">{deskLabel()}</h2>
        <div className="home-desk__row">
          <AddCard label="Add a folder" className="home-add--desk" />
          {map.desk.map((card) => {
            const { key, ...props } = frame(card);
            return <DeskCard key={key} {...props} numbers={numbersFor(card)} />;
          })}
        </div>
      </section>

      <div className="home-middle">
        <div className="home-middle__grid">
          <div className="home-rail home-rail--left">
            <HomeNeeds
              items={attention}
              lonely={lonely}
              onPick={(card) => setPrefill(prefillFor(card))}
            />
            <HomeRhythm />
          </div>
          <HomeHub ref={register(HUB_KEY)} flows={flows} needs={attention.length} />
          <div className="home-rail home-rail--right">
            <HomeDrives />
            <HomeComingUp flows={flows} />
          </div>
        </div>
      </div>

      <section className="home-shelf" aria-label="Where copies go">
        <div className="home-shelf__head">
          <h2 className="home-heading">Where copies go</h2>
          <HomeLegend flows={flows} />
        </div>
        <div className="home-shelf__tray">
          <div className="home-shelf__row">
            <AddCard label="Add a drive" className="home-add--shelf" />
            {map.shelf.map((card) => {
              const { key, ...props } = frame(card);
              return (
                <ShelfCard
                  key={key}
                  {...props}
                  numbers={numbersFor(card)}
                  drive={driveByLocation.get(card.location.id)}
                />
              );
            })}
          </div>
        </div>
      </section>

      <CreateFlowDialog
        open={prefill !== null}
        prefill={prefill ?? undefined}
        onClose={() => setPrefill(null)}
      />
      {details ? (
        <LocationDetailsDialog location={details} onClose={() => setDetailsId(null)} />
      ) : null}
    </div>
  );
}
