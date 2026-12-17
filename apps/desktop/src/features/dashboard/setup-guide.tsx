import type { ReactNode } from "react";
import { ArrowRight, Check, LoaderCircle, ShieldCheck } from "lucide-react";
import { Link } from "react-router-dom";

import { useLocations } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { getUserFacingMessage } from "@/lib/errors";
import type { CatalogState, FlowSummary } from "@/schemas/app-bootstrap";

type StepState = "done" | "current" | "upcoming";

type SetupStep = {
  id: string;
  title: string;
  description: string;
  /** Replaces the description once the step is done, so progress reads as fact. */
  doneDescription?: string;
  action?: ReactNode;
};

type SetupGuideProps = {
  catalog?: CatalogState;
  flows: FlowSummary[];
  initialize: () => void;
  isInitializing: boolean;
  initializationError?: unknown;
};

/** A Flow that has finished at least one run, whatever the result. */
function hasFinishedRun(flow: FlowSummary) {
  return flow.last_run_at !== null && flow.last_run_status !== "running";
}

/**
 * Whether the first-run guide still has work to show. Once any Flow has finished a run,
 * the Dashboard's own panels (attention, running, cleanup) take over.
 */
export function isSetupComplete(catalog: CatalogState | undefined, flows: FlowSummary[]) {
  return catalog?.status === "ready" && flows.some(hasFinishedRun);
}

/**
 * The first-run checklist. Every step reads live state (catalog, saved Locations,
 * Flows, and runs), so it always shows the one next thing to do, and the deep links
 * bring the user back here after each step.
 */
export function SetupGuide({
  catalog,
  flows,
  initialize,
  isInitializing,
  initializationError,
}: SetupGuideProps) {
  const catalogReady = catalog?.status === "ready";
  const locations = useLocations();
  const locationCount = catalogReady ? (locations.data?.length ?? 0) : 0;
  const hasFlow = flows.length > 0;
  const firstFlow = flows[0];
  const running = flows.some((flow) => flow.last_run_status === "running");
  const backedUp = flows.some(hasFinishedRun);

  const addLocationLink = (label: string) => (
    <Button asChild>
      <Link to="/locations?add=1&returnTo=dashboard">
        {label}
        <ArrowRight size={15} aria-hidden="true" />
      </Link>
    </Button>
  );

  const initializationMessage = initializationError
    ? getUserFacingMessage(initializationError)
    : undefined;

  const steps: Array<SetupStep & { done: boolean }> = [
    {
      id: "catalog",
      title: "Create the backup catalog",
      description:
        catalog?.message ?? "A small local index that tracks what was copied and verified.",
      doneDescription: "The local index is ready.",
      done: catalogReady,
      action: (
        <Button type="button" onClick={initialize} disabled={isInitializing}>
          {isInitializing ? (
            <LoaderCircle className="catalog-state__spinner" size={15} aria-hidden="true" />
          ) : (
            <ShieldCheck size={15} aria-hidden="true" />
          )}
          {isInitializing ? "Creating…" : "Create catalog"}
        </Button>
      ),
    },
    {
      id: "source",
      title: "Add the folder you want to protect",
      description: "Any folder on this Mac. A backup only reads it, never changes it.",
      doneDescription: "Source saved.",
      done: hasFlow || locationCount >= 1,
      action: addLocationLink("Add folder"),
    },
    {
      id: "destination",
      title: "Add where the backup goes",
      description:
        "An external drive, another folder, or a bucket at Amazon S3, Cloudflare R2, Backblaze B2 and others.",
      doneDescription: "Destination saved.",
      done: hasFlow || locationCount >= 2,
      action: addLocationLink("Add destination"),
    },
    {
      id: "flow",
      title: "Connect them with a Flow",
      description: "A Flow copies one Location to another, and remembers what it copied.",
      doneDescription: firstFlow ? `${firstFlow.name} is ready.` : undefined,
      done: hasFlow,
      action: (
        <Button asChild>
          <Link to="/flows?create=1&returnTo=dashboard">
            Create Flow
            <ArrowRight size={15} aria-hidden="true" />
          </Link>
        </Button>
      ),
    },
    {
      id: "backup",
      title: "Run your first backup",
      description: running
        ? "Your first backup is running. You can keep using your Mac."
        : "nodh copies every file, then checks each copy against the original.",
      done: backedUp,
      action:
        firstFlow && !running ? (
          <Button asChild>
            <Link to={`/flows/${firstFlow.id}`}>
              Open {firstFlow.name}
              <ArrowRight size={15} aria-hidden="true" />
            </Link>
          </Button>
        ) : null,
    },
  ];

  const currentIndex = steps.findIndex((step) => !step.done);
  const doneCount = steps.filter((step) => step.done).length;
  const stateOf = (index: number): StepState =>
    index < currentIndex || steps[index]?.done
      ? "done"
      : index === currentIndex
        ? "current"
        : "upcoming";

  return (
    <section className="setup-guide" aria-labelledby="setup-guide-title">
      <div className="setup-guide__intro">
        <div className="setup-guide__icon" aria-hidden="true">
          <ShieldCheck size={22} />
        </div>
        <div>
          <h2 id="setup-guide-title">Set up your first backup</h2>
          <p>Five short steps. Each one opens the screen you need, then brings you back here.</p>
          <div className="setup-guide__progress">
            <span>
              {doneCount} of {steps.length} done
            </span>
            <progress value={doneCount} max={steps.length} aria-label="Setup progress" />
          </div>
        </div>
      </div>
      <ol className="setup-guide__steps">
        {steps.map((step, index) => {
          const state = stateOf(index);
          return (
            <li
              key={step.id}
              className={`setup-guide__step setup-guide__step--${state}`}
              aria-current={state === "current" ? "step" : undefined}
            >
              <span className="setup-guide__marker" aria-hidden="true">
                {state === "done" ? <Check size={13} strokeWidth={3} /> : index + 1}
              </span>
              <div className="setup-guide__body">
                <strong>
                  {step.title}
                  {state === "done" ? <span className="sr-only"> (done)</span> : null}
                </strong>
                {state !== "upcoming" ? (
                  <small>
                    {state === "done"
                      ? (step.doneDescription ?? step.description)
                      : step.description}
                  </small>
                ) : null}
                {state === "current" && step.id === "catalog" && initializationMessage ? (
                  <div className="catalog-inline-error" role="alert">
                    <p>{initializationMessage}</p>
                  </div>
                ) : null}
              </div>
              {state === "current" && step.action ? (
                <div className="setup-guide__action">{step.action}</div>
              ) : null}
            </li>
          );
        })}
      </ol>
    </section>
  );
}
