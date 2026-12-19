import type * as React from "react";
import { cn } from "@/lib/utils";

export type BadgeTone = "neutral" | "info" | "success" | "warn" | "danger" | "attention";

export interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement> {
  tone?: BadgeTone;
  /** Native tooltip. Carries the reason a chip is in that state. */
  title?: string;
}

// The tone lives on the border, never on the label. At 12px/500 the label is
// normal text, and in light mode the `paused` and `attention` status tones
// measure 4.11:1 on the raised surface - below the 4.5:1 AA floor. The words
// stay `ink-primary` (about 20:1 light, 17.5:1 dark); the border keeps the tone
// visible without making the text depend on it.
const TONE: Record<BadgeTone, string> = {
  neutral: "border-agent-line-subtle",
  info: "border-agent-status-busy",
  success: "border-agent-status-online",
  warn: "border-agent-status-paused",
  danger: "border-agent-status-error",
  attention: "border-agent-status-attention",
};

export function Badge({ tone = "neutral", title, className, children, ...rest }: BadgeProps) {
  return (
    <span
      data-slot="badge"
      data-tone={tone}
      title={title}
      className={cn(
        "inline-flex items-center gap-1 rounded-full border bg-agent-surface-raised px-2 py-0.5 text-xs font-medium text-agent-ink-primary",
        TONE[tone],
        className,
      )}
      {...rest}
    >
      {children}
    </span>
  );
}
