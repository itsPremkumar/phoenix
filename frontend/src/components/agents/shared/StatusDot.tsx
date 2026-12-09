import type { JSX } from "react";
import { cn } from "@/lib/utils";
import type { AgentStatus } from "./types";

/** Human wording for every status, shared by the dot and its consumers. */
export const STATUS_LABELS: Record<AgentStatus, string> = {
  online: "Online",
  busy: "Busy",
  attention: "Needs attention",
  error: "Error",
  offline: "Offline",
  paused: "Paused",
};

/**
 * Fill classes for the dot.
 *
 * Written out in full because Tailwind only emits classes it can see as
 * literal strings - `bg-agent-status-${status}` would generate nothing.
 */
const STATUS_DOT_CLASSES: Record<AgentStatus, string> = {
  online: "bg-agent-status-online",
  busy: "bg-agent-status-busy",
  attention: "bg-agent-status-attention",
  error: "bg-agent-status-error",
  offline: "bg-agent-status-offline",
  paused: "bg-agent-status-paused",
};

/**
 * A status dot that never relies on colour alone: the `aria-label` (and the
 * hover title) name the state, and `data-status` keeps it machine-readable.
 *
 * `label` overrides the default wording, which is how a caller says
 * "Status not reported" when the roster's status is stale rather than live.
 */
export function StatusDot(props: {
  status: AgentStatus;
  label?: string;
  className?: string;
}): JSX.Element {
  const label = props.label ?? STATUS_LABELS[props.status];
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      data-status={props.status}
      className={cn(
        "inline-block size-2 shrink-0 rounded-full",
        STATUS_DOT_CLASSES[props.status],
        props.className,
      )}
    />
  );
}
