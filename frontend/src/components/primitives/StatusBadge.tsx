import { cn } from "@/lib/utils";
import { isKnownStatus, readAgentStatus } from "@/lib/status-vocabulary";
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
 * A status chip with an honest third state.
 *
 * Nothing reported reads "not reported" in the neutral tone. A value this
 * build does not recognise is rendered verbatim in the neutral tone instead -
 * the server did answer, and borrowing a nearby state's colour or saying
 * "not reported" would both be false. The vocabulary itself lives in
 * `lib/status-vocabulary`, shared with the agent dot and the bot detail badge.
 */
export function StatusBadge({ status, label, className }: StatusBadgeProps) {
  const reading = readAgentStatus(status);

  if (reading.reported === null) {
    return (
      <span data-slot="status-badge" className={cn("inline-flex", className)}>
        <Badge tone="neutral" title="No status was reported.">
          {reading.label}
        </Badge>
      </span>
    );
  }

  if (!isKnownStatus(reading.reported)) {
    return (
      <span data-slot="status-badge" className={cn("inline-flex", className)}>
        <Badge
          tone="neutral"
          title="This build does not recognise this status; the server's word is shown unchanged."
        >
          {reading.label}
        </Badge>
      </span>
    );
  }

  const meta = STATUS_META[reading.reported];
  const name = label ?? meta.label;
  return (
    <span
      data-slot="status-badge"
      data-status={reading.reported}
      className={cn("inline-flex", className)}
    >
      <Badge tone={meta.tone} title={name}>
        <span aria-hidden="true" className={cn("size-1.5 rounded-full", meta.dot)} />
        {name}
      </Badge>
    </span>
  );
}
