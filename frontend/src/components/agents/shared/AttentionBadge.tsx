import type { JSX } from "react";
import { cn } from "@/lib/utils";
import type { AttentionKind } from "@/types/agents";

/** Wording used in the accessible name, one per attention kind. */
export const ATTENTION_KIND_LABELS: Record<AttentionKind, string> = {
  approval: "approval needed",
  input: "input needed",
  failure: "failure",
  running: "running",
  unread: "unread",
};

/** The single place that decides how a count is abbreviated. */
export function formatAttentionCount(count: number): string {
  return count > 99 ? "99+" : String(count);
}

/**
 * Text colour per kind.
 *
 * These are `agent-status-*` tokens, which are the measured status-text
 * colours; accent tokens are decoration only and never used as small text.
 * The badge sits on a neutral raised surface rather than a tinted fill so the
 * contrast does not depend on an unmeasured colour pairing.
 */
const KIND_TEXT_CLASSES: Record<AttentionKind, string> = {
  approval: "text-agent-status-attention",
  input: "text-agent-status-busy",
  failure: "text-agent-status-error",
  running: "text-agent-status-busy",
  unread: "text-agent-status-attention",
};

/**
 * A small count badge for pending attention.
 *
 * Counts above 99 render as `99+` so the badge never outgrows its slot, and
 * the accessible name always says what the number refers to. A count of zero
 * renders nothing at all - absence is the honest representation of "nothing
 * waiting", not a "0" chip.
 */
export function AttentionBadge(props: {
  count: number;
  kind?: AttentionKind;
  className?: string;
}): JSX.Element | null {
  if (!Number.isFinite(props.count) || props.count <= 0) return null;
  const kind = props.kind ?? "unread";
  const shown = formatAttentionCount(props.count);
  const kindLabel = ATTENTION_KIND_LABELS[kind];
  return (
    <span
      title={`${shown} ${kindLabel}`}
      data-kind={kind}
      className={cn(
        "inline-flex min-w-5 items-center justify-center rounded-full border px-1.5 py-0.5",
        "border-agent-line-subtle bg-agent-surface-raised text-xs font-semibold tabular-nums",
        KIND_TEXT_CLASSES[kind],
        props.className,
      )}
    >
      {shown}
      <span className="sr-only"> {kindLabel}</span>
    </span>
  );
}
