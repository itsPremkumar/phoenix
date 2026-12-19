import type { JSX } from "react";
import { cn } from "@/lib/utils";
import {
  STATUS_LABELS,
  isKnownStatus,
  readAgentStatus,
  type KnownStatus,
} from "@/lib/status-vocabulary";

/** Human wording for every status, shared by the dot and its consumers. */
export { STATUS_LABELS };

/**
 * Fill classes for the dot.
 *
 * Written out in full because Tailwind only emits classes it can see as
 * literal strings - `bg-agent-status-${status}` would generate nothing.
 */
const STATUS_DOT_CLASSES: Record<KnownStatus, string> = {
  online: "bg-agent-status-online",
  busy: "bg-agent-status-busy",
  attention: "bg-agent-status-attention",
  error: "bg-agent-status-error",
  offline: "bg-agent-status-offline",
  paused: "bg-agent-status-paused",
};

/** A status this build cannot colour still gets a visible, neutral dot. */
const UNKNOWN_DOT = "bg-agent-ink-tertiary";

/**
 * A status dot that never relies on colour alone: the `aria-label` (and the
 * hover title) name the state, and `data-status` keeps it machine-readable.
 *
 * `status` is a plain string, not the six-member union: a newer Gateway can
 * report a state this build does not know, and that value is rendered verbatim
 * with a neutral fill rather than crashing the class lookup. `label` overrides
 * the default wording, which is how a caller says "Status not reported" when
 * the roster's status is stale rather than live.
 */
export function StatusDot(props: {
  status: string;
  label?: string;
  className?: string;
}): JSX.Element {
  const reading = readAgentStatus(props.status);
  const label = props.label ?? reading.label;
  const dot =
    reading.reported !== null && isKnownStatus(reading.reported)
      ? STATUS_DOT_CLASSES[reading.reported]
      : UNKNOWN_DOT;
  return (
    <svg
      role="img"
      aria-label={label}
      data-status={reading.reported ?? "not reported"}
      className={cn("inline-block size-2 shrink-0 rounded-full", dot, props.className)}
    >
      <title>{label}</title>
    </svg>
  );
}
