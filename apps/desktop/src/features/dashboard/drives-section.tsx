import { useDriveSpace } from "@/app/queries";
import { Skeleton } from "@/components/ui/skeleton";
import { DriveSpaceRow } from "@/features/locations/drive-space-row";
import { getUserFacingMessage } from "@/lib/errors";
import type { FlowSummary } from "@/schemas/app-bootstrap";

/**
 * Space on each external drive. Hidden when there is none: S3 has no fixed size, and a
 * folder on this computer's disk is the computer's disk, which the OS already reports.
 */
export function DrivesSection({ flows }: { flows: FlowSummary[] }) {
  const drives = useDriveSpace();
  if (drives.isSuccess && drives.data.length === 0) return null;
  const flowName = (flowId: number) =>
    flows.find((flow) => flow.id === flowId)?.name ?? `Flow ${flowId}`;

  return (
    <section className="dashboard-section" aria-labelledby="dashboard-drives-heading">
      <div className="dashboard-section__header">
        <h2 id="dashboard-drives-heading">Drives</h2>
        <p>Measured when connected. Unplugged drives show the last reading.</p>
      </div>
      {drives.isPending ? (
        <div className="dashboard-panel" aria-busy="true">
          <Skeleton className="catalog-charts__skeleton" />
        </div>
      ) : drives.isError ? (
        <p className="dashboard-activity__error" role="alert">
          {getUserFacingMessage(drives.error)}
        </p>
      ) : (
        <div className="dashboard-panel drive-space-list">
          {drives.data.map((drive) => (
            <DriveSpaceRow key={drive.location_id} drive={drive} flowName={flowName} />
          ))}
        </div>
      )}
    </section>
  );
}
