import { LoaderCircle, RefreshCw, TriangleAlert } from "lucide-react";

import { Button } from "@/components/ui/button";
import { SetupGuide } from "@/features/dashboard/setup-guide";
import { getUserFacingMessage } from "@/lib/errors";
import type { CatalogState } from "@/schemas/app-bootstrap";

type DashboardEmptyStateProps = {
  catalog?: CatalogState;
  isLoading: boolean;
  error?: Error | null;
  initialize: () => void;
  isInitializing: boolean;
  initializationError?: unknown;
};

export function DashboardEmptyState({
  catalog,
  isLoading,
  error,
  initialize,
  isInitializing,
  initializationError,
}: DashboardEmptyStateProps) {
  if (isLoading) {
    return (
      <section className="catalog-state catalog-state--loading" aria-live="polite">
        <LoaderCircle className="catalog-state__spinner" size={20} aria-hidden="true" />
        <div>
          <h2>Checking your backup catalog</h2>
          <p>nodh is checking whether your local backup index is ready.</p>
        </div>
      </section>
    );
  }

  if (error) {
    return (
      <section className="catalog-state catalog-state--error" role="alert">
        <TriangleAlert size={21} aria-hidden="true" />
        <div>
          <h2>Catalog status is unavailable</h2>
          <p>{getUserFacingMessage(error)}</p>
          <Button type="button" variant="secondary" onClick={initialize} disabled={isInitializing}>
            <RefreshCw size={15} aria-hidden="true" />
            Try again
          </Button>
        </div>
      </section>
    );
  }

  return (
    <SetupGuide
      catalog={catalog}
      flows={[]}
      initialize={initialize}
      isInitializing={isInitializing}
      initializationError={initializationError}
    />
  );
}
