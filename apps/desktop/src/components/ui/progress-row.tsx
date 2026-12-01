import * as ProgressPrimitive from "@radix-ui/react-progress";
import { cn } from "@/lib/utils";

type ProgressRowProps = {
  label: string;
  /** Counts shown beside the label, e.g. "120 of 400 entries". */
  detail?: string;
  /** Percent done. Leave it out while the total is unknown: the bar then loops. */
  value?: number;
  /** One line under the bar, cut with an ellipsis, e.g. the file in flight. */
  note?: string;
};

export function ProgressRow({ label, detail, value, note }: ProgressRowProps) {
  const boundedValue = value === undefined ? undefined : Math.min(100, Math.max(0, value));

  return (
    <div className="progress-row">
      <div className="progress-row__header">
        <strong>{label}</strong>
        {detail ? <span>{detail}</span> : null}
      </div>
      <ProgressPrimitive.Root
        className={cn("progress", boundedValue === undefined && "progress--indeterminate")}
        value={boundedValue}
        aria-label={label}
      >
        <ProgressPrimitive.Indicator
          className="progress__indicator"
          style={
            boundedValue === undefined
              ? undefined
              : { transform: `translateX(-${100 - boundedValue}%)` }
          }
        />
      </ProgressPrimitive.Root>
      {note ? (
        <p className="progress-row__note" title={note}>
          {note}
        </p>
      ) : null}
    </div>
  );
}
