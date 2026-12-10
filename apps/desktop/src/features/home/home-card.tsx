import type { PointerEvent as ReactPointerEvent, ReactNode } from "react";
import { ArrowDown, Plus } from "lucide-react";

import { useRunBackup } from "@/app/queries";
import { Tooltip } from "@/components/ui/tooltip";
import type { LocationNumbers } from "@/features/flows/flow-stats";
import {
  chipNote,
  flowsToBringUpToDate,
  placeState,
  type HomeCard,
} from "@/features/home/home-map";
import { driveReading } from "@/features/locations/drive-space";
import { formatBytes, formatRelativeTime } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { LocationSummary } from "@/schemas/app-bootstrap";
import type { DriveSpace } from "@/schemas/drive-space";

function plural(count: number, singular: string) {
  return `${count.toLocaleString()} ${count === 1 ? singular : `${singular}s`}`;
}

/** What every card on Home shares: its place on the board and the handle. */
export type CardFrameProps = {
  card: HomeCard;
  active: boolean;
  dropTarget: boolean;
  cardRef: (element: HTMLElement | null) => void;
  onActiveChange: (active: boolean) => void;
  onOpen: () => void;
  onHandlePointerDown: (event: ReactPointerEvent<HTMLButtonElement>) => void;
  /** Keyboard press on the handle. A pointer click goes through onHandlePointerDown. */
  onHandleKey: () => void;
};

/**
 * The wrapper for one card. The card body opens the Location's details. The round handle
 * starts a new Flow from here: drag it onto another card, or click it to fill in the rest.
 */
function CardFrame({
  card,
  active,
  dropTarget,
  cardRef,
  onActiveChange,
  onOpen,
  onHandlePointerDown,
  onHandleKey,
  className,
  bodyClassName,
  children,
  extra,
}: CardFrameProps & {
  className: string;
  bodyClassName: string;
  children: ReactNode;
  /** Controls that sit on the card but outside its body button. */
  extra?: ReactNode;
}) {
  const { location } = card;
  const help =
    card.role === "source"
      ? `Drag onto a drive to back up ${location.name}, or click to choose one`
      : `Drag onto a folder to back it up here, or click to choose one`;
  return (
    <div
      ref={cardRef}
      className={cn(className, active && "is-active", dropTarget && "is-drop")}
      data-home-card={card.key}
      data-location-id={location.id}
      onPointerEnter={() => onActiveChange(true)}
      onPointerLeave={() => onActiveChange(false)}
      onFocus={() => onActiveChange(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) onActiveChange(false);
      }}
    >
      <button type="button" className={bodyClassName} onClick={onOpen}>
        {children}
      </button>
      {extra}
      <Tooltip content={help}>
        <button
          type="button"
          className="home-handle"
          aria-label={help}
          onPointerDown={onHandlePointerDown}
          onClick={(event) => {
            // detail 0 is Enter or Space; a pointer click is handled on release.
            if (event.detail === 0) onHandleKey();
          }}
        >
          <Plus size={14} strokeWidth={2.6} aria-hidden="true" />
        </button>
      </Tooltip>
    </div>
  );
}

/**
 * A folder on the desk: its name, what nodh has copied of it, and a chip for each place
 * that keeps a copy. A copy that is old or failed gets a dashed chip.
 */
export function DeskCard({
  numbers,
  ...frame
}: CardFrameProps & { numbers: LocationNumbers | null }) {
  const { card } = frame;
  const protectedFiles = numbers?.source.protected;
  const meta =
    protectedFiles && protectedFiles.files > 0
      ? `${formatBytes(protectedFiles.bytes)} · ${plural(protectedFiles.files, "file")}`
      : card.flows.length > 0
        ? "Not copied yet"
        : card.location.target;
  const lonely = card.flows.length === 0;

  return (
    <CardFrame
      {...frame}
      className={cn(
        "desk-card",
        lonely && "desk-card--lonely",
        card.flows.some((flow) => flow.last_run_status === "running") && "home-card--running",
      )}
      bodyClassName="desk-card__body"
    >
      <strong className="desk-card__name" title={card.location.name}>
        {card.location.name}
      </strong>
      <span className="desk-card__meta">{meta}</span>
      <span className="desk-card__chips">
        {lonely ? (
          <span className="desk-card__cta">
            Drag me onto a drive <ArrowDown size={13} strokeWidth={2.4} aria-hidden="true" />
          </span>
        ) : (
          card.flows.map((flow) => {
            const note = chipNote(flow);
            return (
              <span
                key={flow.id}
                className={cn(
                  "shelf-chip",
                  placeState(flow.destination) === "away" && "shelf-chip--away",
                  note && note.tone !== "calm" && `shelf-chip--${note.tone}`,
                )}
                title={flow.name}
              >
                {flow.destination.name}
                {note ? ` · ${note.text}` : null}
              </span>
            );
          })
        )}
      </span>
    </CardFrame>
  );
}

/** Each kind of place gets its own shape: a drive has a foot with a light, a folder a tab. */
const SHELF_SHAPE: Record<LocationSummary["location_type"], string> = {
  external_drive: "shelf-card--drive",
  folder: "shelf-card--folder",
  s3: "shelf-card--cloud",
};

/** The line at the top of a shelf card: plugged in, away, or what kind of place it is. */
function shelfStatus(location: LocationSummary, drive: DriveSpace | undefined) {
  if (location.reachability === "missing_drive") {
    const seen = drive?.measured_at ? formatRelativeTime(drive.measured_at) : null;
    return { live: false, text: seen ? `Away · last here ${seen}` : "Away" };
  }
  if (location.reachability === "missing_folder") return { live: false, text: "Folder not found" };
  if (location.reachability === "needs_access") return { live: false, text: "Needs access" };
  if (location.reachability === "not_reachable") return { live: false, text: "Not reachable" };
  if (location.location_type === "external_drive") return { live: true, text: "Plugged in" };
  if (location.location_type === "s3") return { live: true, text: "Online · S3" };
  return { live: true, text: "Folder" };
}

/**
 * A place that keeps copies, standing on the shelf. Its border tells its state: brand for
 * plugged in, dashed grey for away, red for a problem, moving while a copy runs.
 */
export function ShelfCard({
  numbers,
  drive,
  ...frame
}: CardFrameProps & { numbers: LocationNumbers | null; drive: DriveSpace | undefined }) {
  const { card } = frame;
  const { location } = card;
  const reading = drive ? driveReading(drive) : null;
  const status = shelfStatus(location, drive);
  const pluggedIn = location.location_type === "external_drive" && status.live;
  const problem =
    (!status.live && location.reachability !== "missing_drive") || Boolean(reading?.almostFull);
  const size = reading
    ? `${formatBytes(reading.total)} · ${formatBytes(reading.free)} free`
    : numbers && numbers.destination.storedBytes > 0
      ? `${formatBytes(numbers.destination.storedBytes)} stored`
      : "Nothing stored yet";
  const holds = [...new Set(card.flows.map((flow) => flow.source.name))];
  const runBackup = useRunBackup();
  const behind = flowsToBringUpToDate(card);
  const behindNames = [...new Set(behind.map((flow) => flow.source.name))];

  return (
    <CardFrame
      {...frame}
      className={cn(
        "shelf-card",
        `shelf-card--${placeState(location)}`,
        SHELF_SHAPE[location.location_type],
        pluggedIn && "shelf-card--live",
        card.flows.some((flow) => flow.last_run_status === "running") && "home-card--running",
        problem && "shelf-card--problem",
      )}
      bodyClassName="shelf-card__body"
      extra={
        behind.length > 0 ? (
          <button
            type="button"
            className="shelf-card__action"
            disabled={runBackup.isPending}
            onClick={() => {
              // One at a time: two copies onto the same drive would fight for it. A failed run
              // reports through the operation store (useRunBackup's onError); go on to the next.
              void (async () => {
                for (const flow of behind) await runBackup.mutateAsync(flow.id).catch(() => null);
              })();
            }}
          >
            Bring {behindNames.length === 1 ? behindNames[0] : `${behindNames.length} folders`} up
            to date
          </button>
        ) : null
      }
    >
      <span className="shelf-card__status">
        {status.live && location.location_type !== "external_drive" ? (
          <span className="shelf-card__dot" aria-hidden="true" />
        ) : null}
        {reading?.almostFull ? "Almost full" : status.text}
      </span>
      <strong className="shelf-card__name" title={location.name}>
        {location.name}
      </strong>
      <span className="shelf-card__meta">{size}</span>
      <span className="shelf-card__holds">
        {holds.length > 0 ? `Holds ${holds.join(", ")}` : "Drag a folder here"}
      </span>
    </CardFrame>
  );
}
