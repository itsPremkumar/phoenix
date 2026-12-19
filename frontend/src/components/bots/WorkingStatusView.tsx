"use client";

import {
  Activity,
  AlertTriangle,
  Circle,
  Moon,
  Pause,
  type LucideIcon,
} from "lucide-react";
import type { WorkingStatus, WorkingTone } from "@/lib/bot-working-status";
import type { ReactNode } from "react";

/**
 * The badge and the detail line that render a `WorkingStatus`.
 *
 * They exist as one pair rather than two inline JSX branches inside
 * `BotProfileCard` because this project's honesty rules make the *sentence* and
 * the *word* one claim: a card showing "Working" over "no heartbeat for over
 * five minutes" would be a badge arguing with its own tooltip. Everything about
 * the status — icon, colour, label, detail — comes from
 * `lib/bot-working-status.ts`, so there is exactly one place where "working"
 * gets its tone and text.
 */

const TONE: Record<WorkingTone, string> = {
  good: "bg-agent-status-online/10 text-agent-status-online",
  warn: "bg-agent-status-attention/10 text-agent-status-attention",
  bad: "bg-destructive/10 text-destructive",
  muted: "bg-muted text-muted-foreground",
};

const ICON: Record<string, LucideIcon> = {
  working: Activity,
  idle: Circle,
  sleeping: Moon,
  suspended: Circle,
  archived: Circle,
  stalled: AlertTriangle,
  dead: AlertTriangle,
  paused: Pause,
  unclassified: Circle,
  unknown: Circle,
};

function iconFor(status: WorkingStatus): LucideIcon {
  return ICON[status.key] ?? Circle;
}

/**
 * Renders the status icon. A plain function, not a component chosen during
 * render: the icon is a lookup result, and wrapping the element keeps its
 * identity stable for the compiler.
 */
function renderStatusIcon(status: WorkingStatus, className: string): ReactNode {
  const Icon = iconFor(status);
  return <Icon className={className} aria-hidden="true" />;
}

/**
 * The short badge. The full sentence is on `title`, so a truncated narrow card
 * still carries the evidence.
 */
export function WorkingStatusBadge({
  status,
}: {
  status: WorkingStatus | null | undefined;
}) {
  if (!status) return null;
  return (
    <span
      className={`inline-flex items-center gap-1 text-xs font-medium px-2 py-0.5 rounded-full ${TONE[status.tone]}`}
      title={status.detail}
      data-working-key={status.key}
    >
      {renderStatusIcon(status, "size-3")}
      {status.label}
    </span>
  );
}

/**
 * The detail line: what was measured, and the number behind it.
 *
 * Rendered rather than only tooltipped because the whole point of the liveness
 * engine is the detail — "working on task run_42 with a heartbeat 12s ago"
 * answers a question a green dot cannot.
 */
export function WorkingStatusDetail({
  status,
}: {
  status: WorkingStatus | null | undefined;
}) {
  if (!status) return null;
  return (
    <div
      className="flex items-start gap-1.5 text-xs text-muted-foreground min-w-0"
      title={status.detail}
    >
      {renderStatusIcon(status, "size-3 mt-0.5 shrink-0 opacity-60")}
      <span className="truncate" data-working-detail={status.key}>
        {status.detail}
      </span>
    </div>
  );
}
