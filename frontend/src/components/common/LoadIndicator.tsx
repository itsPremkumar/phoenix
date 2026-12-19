/**
 * The one load meter the vitals surfaces render.
 *
 * `bar` is the host screen's meter (RAM hero, per-metric rows); `dot` is the
 * header strip's compact density. Both draw the same reading and the same
 * tone, so the 70/90 thresholds and the "not reported" wording exist once in
 * `lib/vitals-format.ts` instead of per view.
 */
import { loadTone, loadToneClass } from "@/lib/vitals-format";

export function LoadIndicator({
  percent,
  label,
  variant = "bar",
  showValue = false,
  size = "md",
}: {
  percent: number | null;
  /** What is being measured, e.g. "RAM usage" or "Host RAM". */
  label: string;
  variant?: "bar" | "dot";
  /** Bar only: render the numeric percentage beside the meter. */
  showValue?: boolean;
  /** Bar only: the compact height used inside dense rows. */
  size?: "sm" | "md";
}) {
  const tone = loadTone(percent);
  const spoken =
    percent === null ? `${label}: not reported` : `${label}: ${percent.toFixed(1)}%`;

  if (variant === "dot") {
    return (
      <svg
        role="img"
        aria-label={spoken}
        className={`inline-block size-1.5 shrink-0 rounded-full ${loadToneClass(tone)}`}
      >
        <title>{spoken}</title>
      </svg>
    );
  }

  const height = size === "sm" ? "h-2" : "h-2.5";
  return (
    <div className="flex items-center gap-2">
      <div
        className={`${height} w-full rounded-full bg-muted overflow-hidden`}
        role="progressbar"
        aria-label={
          percent === null
            ? `${label}: not reported`
            : `${label} ${percent.toFixed(1)} percent`
        }
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent === null ? undefined : Math.round(percent)}
        aria-valuetext={spoken}
      >
        <div
          className={`h-full rounded-full transition-all ${loadToneClass(tone)}`}
          style={{
            width:
              percent === null
                ? "0%"
                : `${Math.min(100, Math.max(0, percent))}%`,
          }}
        />
      </div>
      {showValue && (
        <span className="w-14 shrink-0 text-right text-xs font-medium tabular-nums">
          {percent === null ? "not reported" : `${percent.toFixed(1)}%`}
        </span>
      )}
    </div>
  );
}
