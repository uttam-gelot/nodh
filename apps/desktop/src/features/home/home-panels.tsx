import type { CSSProperties } from "react";
import { Link } from "react-router-dom";

import { useBackupSchedules, useDriveSpace } from "@/app/queries";
import type { AttentionItem } from "@/features/dashboard/attention";
import { dueLabel, upcomingBackups, type HomeCard } from "@/features/home/home-map";
import { driveReading } from "@/features/locations/drive-space";
import { formatBytes } from "@/lib/format";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/** Rows each panel shows before it points to Overview for the rest. */
const NEEDS_ROWS = 3;
const DRIVE_ROWS = 3;
const UPCOMING_ROWS = 3;

/**
 * What the user should do, worst first: Overview's attention list, then folders that are
 * not copied anywhere yet. The count in the header is the attention list only, so it
 * matches Overview; the folders sit in their own group, as Overview does not list them.
 * A folder's row opens Create Flow with that folder chosen. Hidden when nothing needs the user.
 */
export function HomeNeeds({
  items,
  lonely,
  onPick,
}: {
  items: AttentionItem[];
  lonely: HomeCard[];
  onPick: (card: HomeCard) => void;
}) {
  if (items.length + lonely.length === 0) return null;
  const shownItems = items.slice(0, NEEDS_ROWS);
  const shownLonely = lonely.slice(0, NEEDS_ROWS - shownItems.length);
  // Hidden folders stay marked on the desk; only hidden problems point to Overview.
  const more = items.length - shownItems.length;

  return (
    <section className="home-panel home-needs" aria-labelledby="home-needs-heading">
      <header className="home-panel__head">
        <h2 id="home-needs-heading">Needs you</h2>
        {items.length > 0 ? <small>{items.length}</small> : null}
      </header>
      <ul className="home-panel__rows">
        {shownItems.map((item) => (
          <li key={item.id} className="home-needs__row">
            <span className={`home-needs__dot home-needs__dot--${item.tone}`} aria-hidden="true" />
            <span className="home-needs__text">
              <strong>{item.title}</strong>
              <small>
                {item.badge} · {item.reason}
              </small>
            </span>
            <Link
              className="home-panel__action"
              to={item.action.to}
              aria-label={`${item.action.label}: ${item.title}`}
            >
              {item.action.label}
            </Link>
          </li>
        ))}
        {shownLonely.length > 0 ? (
          <li className="home-needs__group">Not copied anywhere · {lonely.length}</li>
        ) : null}
        {shownLonely.map((card) => (
          <li key={card.key} className="home-needs__row">
            <span className="home-needs__dot home-needs__dot--lonely" aria-hidden="true" />
            <span className="home-needs__text">
              <strong>{card.location.name}</strong>
              <small>Folder in no Flow</small>
            </span>
            <button
              type="button"
              className="home-panel__action"
              onClick={() => onPick(card)}
              aria-label={`Pick a drive for ${card.location.name}`}
            >
              Pick a drive
            </button>
          </li>
        ))}
      </ul>
      {more > 0 ? (
        <Link className="home-panel__more" to="/overview">
          {more} more on Overview
        </Link>
      ) : null}
    </section>
  );
}

/**
 * Space on each external drive: how full it is and what is free. An unplugged drive shows
 * its last reading and says it is away. Hidden when there is no drive to measure.
 */
export function HomeDrives() {
  const drives = useDriveSpace();
  const rows = (drives.data ?? []).flatMap((drive) => {
    const reading = driveReading(drive);
    return reading ? [{ drive, reading }] : [];
  });
  if (rows.length === 0) return null;

  return (
    <section className="home-panel home-drives" aria-labelledby="home-drives-heading">
      <header className="home-panel__head">
        <h2 id="home-drives-heading">Space on backup drives</h2>
      </header>
      <ul className="home-panel__rows">
        {rows.slice(0, DRIVE_ROWS).map(({ drive, reading }) => {
          const used = reading.total > 0 ? (reading.total - reading.free) / reading.total : 0;
          return (
            <li key={drive.key} className="home-drives__row">
              <span className="home-drives__line">
                <strong>{drive.name}</strong>
                <small>
                  {formatBytes(reading.free)} free of {formatBytes(reading.total)}
                  {reading.live ? "" : " · when last plugged in"}
                </small>
              </span>
              <span
                className={
                  reading.almostFull
                    ? "home-drives__bar home-drives__bar--full"
                    : "home-drives__bar"
                }
                role="meter"
                aria-label={`${drive.name}: ${Math.round(used * 100)}% used`}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(used * 100)}
              >
                <span style={{ "--used": used } as CSSProperties} />
              </span>
            </li>
          );
        })}
      </ul>
      {rows.length > DRIVE_ROWS ? (
        <Link className="home-panel__more" to="/overview">
          {rows.length - DRIVE_ROWS} more on Overview
        </Link>
      ) : null}
    </section>
  );
}

/**
 * The next scheduled backups, soonest first. A backup to a drive that is not plugged in
 * says so, because it will wait for the drive. Hidden when nothing is scheduled.
 */
export function HomeComingUp({ flows }: { flows: FlowSummary[] }) {
  const schedules = useBackupSchedules(flows);
  const now = new Date();
  const upcoming = upcomingBackups(flows, schedules, now, UPCOMING_ROWS);
  if (upcoming.length === 0) return null;

  return (
    <section className="home-panel home-coming" aria-labelledby="home-coming-heading">
      <header className="home-panel__head">
        <h2 id="home-coming-heading">Coming up</h2>
      </header>
      <ul className="home-panel__rows">
        {upcoming.map(({ flow, at }) => {
          const waits =
            flow.destination.location_type === "external_drive" &&
            flow.destination.reachability !== "reachable";
          return (
            <li key={flow.id}>
              <Link className="home-coming__row" to={`/flows/${flow.id}`}>
                <time dateTime={at.toISOString()}>{dueLabel(at, now)}</time>
                <span className="home-coming__text">
                  <strong>{flow.name}</strong>
                  <small>
                    {waits ? "Needs its drive plugged in" : `Copies to ${flow.destination.name}`}
                  </small>
                </span>
              </Link>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
