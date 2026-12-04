import type { CSSProperties } from "react";
import { HardDrive, TriangleAlert } from "lucide-react";

import { SegmentBar } from "@/components/ui/segment-bar";
import {
  driveReading,
  driveSegments,
  freeText,
  type DriveReading,
} from "@/features/locations/drive-space";
import { RelativeTime } from "@/features/flows/relative-time";
import type { DriveSpace } from "@/schemas/drive-space";

/** Where the free-space number comes from: now, or the last time the drive was seen. */
function ReadingText({ reading }: { reading: DriveReading }) {
  if (reading.live) return <>{freeText(reading)}</>;
  return (
    <>
      {freeText(reading)} when last connected, <RelativeTime value={reading.measuredAt} />
    </>
  );
}

/**
 * C2: one external drive, split into each Flow's copies, other files and free space.
 * An unplugged drive shows its last saved reading, dimmed, and says how old it is.
 */
export function DriveSpaceRow({
  drive,
  flowName,
}: {
  drive: DriveSpace;
  flowName: (flowId: number) => string;
}) {
  const reading = driveReading(drive);
  const state = reading === null ? "never" : reading.live ? "live" : "saved";

  return (
    <article
      className="drive-space"
      data-state={state}
      data-almost-full={reading?.almostFull ? "" : undefined}
      aria-label={drive.name}
    >
      <div className="drive-space__header">
        <span className="drive-space__name">
          <HardDrive size={15} aria-hidden="true" />
          <strong>{drive.name}</strong>
          {drive.connected ? null : <span className="drive-space__badge">Not connected</span>}
        </span>
        <span className="drive-space__reading">
          {reading?.almostFull ? (
            <span className="drive-space__warning">
              <TriangleAlert size={13} aria-hidden="true" /> Almost full ·{" "}
            </span>
          ) : null}
          {reading ? <ReadingText reading={reading} /> : "Not connected yet"}
        </span>
      </div>
      {reading ? (
        <SegmentBar
          label={`Space on ${drive.name}`}
          segments={driveSegments(drive, reading, flowName)}
        />
      ) : (
        <p className="drive-space__never">Space shows here after the drive is connected once.</p>
      )}
    </article>
  );
}

/**
 * The short form for a Location card: a thin bar of used space and one line of text.
 * No legend and no links, because the card itself is a button.
 */
export function DriveSpaceMeter({ drive }: { drive: DriveSpace }) {
  const reading = driveReading(drive);
  if (!reading) return <span className="drive-meter__text">Space not measured yet</span>;
  const used = reading.total > 0 ? ((reading.total - reading.free) / reading.total) * 100 : 0;

  return (
    <span
      className="drive-meter"
      data-state={reading.live ? "live" : "saved"}
      data-almost-full={reading.almostFull ? "" : undefined}
    >
      <span className="drive-meter__track" aria-hidden="true">
        <span className="drive-meter__fill" style={{ "--used": `${used}%` } as CSSProperties} />
      </span>
      <span className="drive-meter__text">
        {reading.almostFull ? "Almost full · " : null}
        <ReadingText reading={reading} />
      </span>
    </span>
  );
}
