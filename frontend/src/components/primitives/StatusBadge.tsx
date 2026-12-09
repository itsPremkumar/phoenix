import { cn } from "@/lib/utils";
import { Badge, type BadgeTone } from "./Badge";
import type { StatusDotStatus } from "./StatusDot";

export interface StatusBadgeProps {
  /** Any server-reported status. Unknown values are disclosed, never guessed. */
  status: string | null;
  /** Overrides the human name for a known status. */
  label?: string;
  className?: string;
}

interface StatusMeta {
  label: string;
  tone: BadgeTone;
  dot: string;
}

const STATUS_META: Record<StatusDotStatus, StatusMeta> = {
  online: { label: "Online", tone: "success", dot: "bg-agent-status-online" },
  busy: { label: "Busy", tone: "info", dot: "bg-agent-status-busy" },
  attention: { label: "Needs attention", tone: "attention", dot: "bg-agent-status-attention" },
  error: { label: "Error", tone: "danger", dot: "bg-agent-status-error" },
  offline: { label: "Offline", tone: "neutral", dot: "bg-agent-status-offline" },
  paused: { label: "Paused", tone: "warn", dot: "bg-agent-status-paused" },
};

/**
 * Whether `status` is one this vocabulary actually knows.
 *
 * `Object.hasOwn` rather than `in`, because `"toString" in STATUS_META` is true
 * and would render a function where a status name belongs.
 */
function isKnownStatus(status: string | null): status is StatusDotStatus {
  return status !== null && Object.hasOwn(STATUS_META, status);
}

/**
 * A status chip with an honest third state: an unreported or unrecognised
 * status reads "not reported" in the neutral tone, never "offline" and never a
 * colour borrowed from a nearby state.
 */
export function StatusBadge({ status, label, className }: StatusBadgeProps) {
  if (!isKnownStatus(status)) {
    return (
      <span data-slot="status-badge" className={cn("inline-flex", className)}>
        <Badge tone="neutral" title="No status was reported.">
          not reported
        </Badge>
      </span>
    );
  }

  const meta = STATUS_META[status];
  const name = label ?? meta.label;
  return (
    <span data-slot="status-badge" data-status={status} className={cn("inline-flex", className)}>
      <Badge tone={meta.tone} title={name}>
        <span aria-hidden="true" className={cn("size-1.5 rounded-full", meta.dot)} />
        {name}
      </Badge>
    </span>
  );
}
