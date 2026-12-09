import * as React from "react";
import { cn } from "@/lib/utils";

export type BadgeTone = "neutral" | "info" | "success" | "warn" | "danger" | "attention";

export interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement> {
  tone?: BadgeTone;
  /** Native tooltip. Carries the reason a chip is in that state. */
  title?: string;
}

// A shared raised surface with the tone in the text and border. The tone is
// never the only signal: a badge always carries words.
const TONE: Record<BadgeTone, string> = {
  neutral: "border-agent-line-subtle text-agent-ink-secondary",
  info: "border-agent-status-busy text-agent-status-busy",
  success: "border-agent-status-online text-agent-status-online",
  warn: "border-agent-status-paused text-agent-status-paused",
  danger: "border-agent-status-error text-agent-status-error",
  attention: "border-agent-status-attention text-agent-status-attention",
};

export function Badge({ tone = "neutral", title, className, children, ...rest }: BadgeProps) {
  return (
    <span
      data-slot="badge"
      data-tone={tone}
      title={title}
      className={cn(
        "inline-flex items-center gap-1 rounded-full border bg-agent-surface-raised px-2 py-0.5 text-xs font-medium",
        TONE[tone],
        className,
      )}
      {...rest}
    >
      {children}
    </span>
  );
}
