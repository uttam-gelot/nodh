import { PathText } from "@/components/ui/path-text";
import type { ReactNode } from "react";
import {
  Box,
  Braces,
  ChevronRight,
  File,
  FileArchive,
  FileAudio,
  FileImage,
  FileText,
  FileVideo,
  Folder,
  HardDrive,
  SplitSquareVertical,
} from "lucide-react";

export type EntryKind = "file" | "folder" | "symlink" | "fifo" | "socket" | "device";

export const entryKindLabels: Record<EntryKind, string> = {
  file: "File",
  folder: "Folder",
  symlink: "Symlink",
  fifo: "Pipe",
  socket: "Socket",
  device: "Device",
};

const extensionIcons: [string[], typeof File][] = [
  [["jpg", "jpeg", "png", "gif", "webp", "heic", "svg"], FileImage],
  [["mp4", "mov", "mkv", "avi", "webm"], FileVideo],
  [["mp3", "wav", "aiff", "flac", "m4a"], FileAudio],
  [["zip", "tar", "gz", "rar", "7z"], FileArchive],
  [["rs", "ts", "tsx", "js", "jsx", "json", "html", "css"], Braces],
  [["pdf", "txt", "md", "doc", "docx", "rtf", "srt"], FileText],
];

/** The icon for an entry: by kind, and for a file by its extension. */
export function EntryIcon({ kind, name }: { kind: EntryKind | null; name: string }) {
  let Icon = File;
  if (kind === "folder") Icon = Folder;
  else if (kind === "device") Icon = HardDrive;
  else if (kind === "symlink") Icon = SplitSquareVertical;
  else if (kind && kind !== "file") Icon = Box;
  else {
    const extension = name.split(".").pop()?.toLowerCase() ?? "";
    Icon = extensionIcons.find(([extensions]) => extensions.includes(extension))?.[1] ?? File;
  }
  return <Icon size={17} aria-hidden="true" />;
}

type EntryRowProps = {
  kind: EntryKind | null;
  name: string;
  path: string;
  /** Kind, Flow, and other small facts, shown between the name and the size. */
  meta?: ReactNode;
  size: string;
  badge: ReactNode;
  selected: boolean;
  depth?: number;
  /** Set for a folder row in a tree. Leave out for a flat list. */
  expanded?: boolean;
  onToggle?: () => void;
  onSelect: () => void;
  /** Opens a folder row. Double-click or Enter calls it; a single click only selects. */
  onOpen?: () => void;
};

/**
 * One row of a file-like list. Browse and the Changes tab both draw rows with it, so
 * the two lists look and behave the same.
 */
export function EntryRow({
  kind,
  name,
  path,
  meta,
  size,
  badge,
  selected,
  depth = 0,
  expanded,
  onToggle,
  onSelect,
  onOpen,
}: EntryRowProps) {
  const safeDepth = Math.min(Math.max(depth, 0), 5);
  const label = name || path;
  return (
    <div
      className={`file-row file-row--depth-${safeDepth}${selected ? " file-row--selected" : ""}`}
    >
      {onToggle ? (
        <button
          type="button"
          className="file-row__disclosure"
          aria-label={`${expanded ? "Collapse" : "Expand"} ${label}`}
          aria-expanded={expanded}
          onClick={(event) => {
            event.stopPropagation();
            onToggle();
          }}
        >
          <ChevronRight
            size={14}
            aria-hidden="true"
            className={expanded ? "file-row__disclosure-icon--open" : undefined}
          />
        </button>
      ) : (
        <span className="file-row__disclosure file-row__disclosure--empty" aria-hidden="true" />
      )}
      <button
        type="button"
        className="file-row__select"
        aria-pressed={selected}
        onClick={(event) => {
          event.stopPropagation();
          onSelect();
        }}
        onDoubleClick={onOpen}
        onKeyDown={
          onOpen
            ? (event) => {
                if (event.key !== "Enter") return;
                event.preventDefault();
                onOpen();
              }
            : undefined
        }
      >
        <span className="file-row__main">
          <span className="file-row__icon">
            <EntryIcon kind={kind} name={name} />
          </span>
          <span>
            <strong>{label}</strong>
            <small>
              <PathText path={path} />
            </small>
          </span>
        </span>
        <span className="file-row__meta">{meta}</span>
        <span className="file-row__size">{size}</span>
        {badge}
      </button>
    </div>
  );
}
