import type * as React from "react";
import { cn } from "@/lib/utils";

export type StatusDotStatus = "online" | "busy" | "attention" | "error" | "offline" | "paused";

export interface StatusDotProps extends React.SVGProps<SVGSVGElement> {
  status: StatusDotStatus;
  /** Overrides the human name. Keep it a name, not a colour. */
  label?: string;
  /** Hover tooltip; defaults to the human name. */
  title?: string;
}

const STATUS_LABEL: Record<StatusDotStatus, string> = {
  online: "Online",
  busy: "Busy",
  attention: "Needs attention",
  error: "Error",
  offline: "Offline",
  paused: "Paused",
};

const STATUS_COLOR: Record<StatusDotStatus, string> = {
  online: "bg-agent-status-online",
  busy: "bg-agent-status-busy",
  attention: "bg-agent-status-attention",
  error: "bg-agent-status-error",
  offline: "bg-agent-status-offline",
  paused: "bg-agent-status-paused",
};

/**
 * A coloured dot is unreadable to a screen reader and to anyone who cannot
 * separate the hues, so it is exposed as an image with a text name rather than
 * as decoration.
 */
export function StatusDot({ status, label, title, className, ...rest }: StatusDotProps) {
  const name = label ?? STATUS_LABEL[status];
  return (
    <svg
      data-slot="status-dot"
      data-status={status}
      role="img"
      aria-label={name}
      className={cn("inline-block size-2 shrink-0 rounded-full", STATUS_COLOR[status], className)}
      {...rest}
    >
      <title>{title ?? name}</title>
    </svg>
  );
}
