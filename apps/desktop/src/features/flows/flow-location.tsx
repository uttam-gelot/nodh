import { Cloud, Folder, HardDrive } from "lucide-react";

import type { LocationSummary } from "@/schemas/app-bootstrap";

export function locationTypeLabel(location: LocationSummary) {
  return location.location_type === "external_drive"
    ? "External drive"
    : location.location_type === "s3"
      ? "S3 bucket"
      : "Folder";
}

export function LocationIcon({ location }: { location: LocationSummary }) {
  const Icon =
    location.location_type === "external_drive"
      ? HardDrive
      : location.location_type === "s3"
        ? Cloud
        : Folder;
  return <Icon size={16} aria-hidden="true" />;
}

export function reachabilityCopy(location: LocationSummary) {
  if (location.reachability === "reachable") return "Reachable";
  if (location.reachability === "missing_drive") return "Drive not connected";
  if (location.reachability === "missing_folder") return "Folder not found";
  if (location.reachability === "needs_access") return "Needs access";
  return "Not reachable";
}
