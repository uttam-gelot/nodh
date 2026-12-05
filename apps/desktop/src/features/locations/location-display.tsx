import {
  Cloud,
  CloudOff,
  CircleCheck,
  Folder,
  FolderX,
  HardDrive,
  HardDriveDownload,
  KeyRound,
  LockKeyhole,
} from "lucide-react";

import type { LocationSummary } from "@/schemas/app-bootstrap";

/** The reachability of a Location, as an icon and a word. */
export function Reachability({
  value,
  type,
}: {
  value: LocationSummary["reachability"];
  type: LocationSummary["location_type"];
}) {
  const state =
    value === "reachable"
      ? { label: "Reachable", icon: CircleCheck, className: "location-status--safe" }
      : value === "missing_folder"
        ? { label: "Folder not found", icon: FolderX, className: "location-status--danger" }
        : value === "missing_drive"
          ? {
              label: "Drive not connected",
              icon: HardDriveDownload,
              className: "location-status--danger",
            }
          : value === "needs_access"
            ? { label: "Needs access", icon: LockKeyhole, className: "location-status--warning" }
            : {
                label: "Not reachable",
                icon: type === "s3" ? CloudOff : KeyRound,
                className: "location-status--warning",
              };
  const Icon = state.icon;

  return (
    <span className={`location-status ${state.className}`}>
      <Icon size={14} strokeWidth={2} aria-hidden="true" />
      <span>{state.label}</span>
    </span>
  );
}

export function locationTypeLabel(type: LocationSummary["location_type"]) {
  return type === "external_drive" ? "External drive" : type === "s3" ? "S3" : "Folder";
}

export function LocationIcon({
  type,
  size = 17,
}: {
  type: LocationSummary["location_type"];
  size?: number;
}) {
  const Icon = type === "external_drive" ? HardDrive : type === "s3" ? Cloud : Folder;
  return <Icon size={size} />;
}
