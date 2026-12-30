import {
  AlertTriangle,
  Bell,
  Loader2,
  type LucideIcon,
  MessageSquare,
  ShieldCheck,
} from "lucide-react";
import type * as React from "react";
import { cn } from "@/lib/utils";

export interface AttentionItem {
  id: string;
  kind: "approval" | "input" | "failure" | "running" | "unread";
  title: string;
  detail?: string;
  at?: string | null;
  href?: string;
}

export interface AttentionListProps {
  items: AttentionItem[];
  onOpen?: (item: AttentionItem) => void;
  empty?: string;
}

// Highest priority first. A work queue that buries an approval under unread
// chatter is a queue nobody trusts, so the order is declared once here and the
// sort reads it.
const ATTENTION_PRIORITY: Array<AttentionItem["kind"]> = [
  "approval",
  "input",
  "failure",
  "running",
  "unread",
];

interface KindMeta {
  label: string;
  icon: LucideIcon;
  tone: string;
}

const KIND_META: Record<AttentionItem["kind"], KindMeta> = {
  approval: { label: "Approval", icon: ShieldCheck, tone: "text-agent-status-attention" },
  input: { label: "Input", icon: MessageSquare, tone: "text-agent-status-busy" },
  failure: { label: "Failure", icon: AlertTriangle, tone: "text-agent-status-error" },
  running: { label: "Running", icon: Loader2, tone: "text-agent-status-busy" },
  unread: { label: "Unread", icon: Bell, tone: "text-agent-ink-secondary" },
};

const FOCUS =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas";

function priorityOf(kind: AttentionItem["kind"]): number {
  return ATTENTION_PRIORITY.indexOf(kind);
}

/** Milliseconds for a timestamp, or null when `at` is absent or unparseable. */
function timeOf(at: string | null | undefined): number | null {
  if (at === null || at === undefined || at === "") return null;
  const parsed = Date.parse(at);
  return Number.isNaN(parsed) ? null : parsed;
}

function orderAttention(items: AttentionItem[]): AttentionItem[] {
  return [...items].sort((a, b) => {
    const byKind = priorityOf(a.kind) - priorityOf(b.kind);
    if (byKind !== 0) return byKind;
    const aTime = timeOf(a.at);
    const bTime = timeOf(b.at);
    // "Newest first when a time exists": a missing time is not older, it is
    // unknown, so it neither jumps the queue nor is pushed to the bottom.
    if (aTime === null || bTime === null) return 0;
    return bTime - aTime;
  });
}

/**
 * The things that need a human, in the order they deserve attention.
 *
 * The list never invents a count: it shows exactly the items it was given, and
 * an empty queue shows the caller's `empty` text rather than a fabricated
 * "all clear". Rows are real links when `href` exists and real buttons when
 * `onOpen` exists; with neither they are plain content, because a button that
 * does nothing is worse than no button.
 */
export function AttentionList({ items, onOpen, empty }: AttentionListProps): React.ReactElement {
  const ordered = orderAttention(items);

  return (
    <div data-slot="attention-list" className="flex flex-col gap-1">
      {ordered.length === 0 ? (
        empty ? (
          <p
            data-slot="attention-list-empty"
            className="px-3 py-4 text-sm text-agent-ink-secondary"
          >
            {empty}
          </p>
        ) : null
      ) : (
        <ul className="flex flex-col gap-1">
          {ordered.map((item) => {
            const meta = KIND_META[item.kind];
            const Icon = meta.icon;
            const body = (
              <>
                <Icon aria-hidden="true" className={cn("mt-0.5 size-4 shrink-0", meta.tone)} />
                <span className="min-w-0 flex-1">
                  <span className="flex flex-wrap items-center gap-2">
                    <span className="truncate text-sm font-medium text-agent-ink-primary">
                      {item.title}
                    </span>
                    <span className="text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
                      {meta.label}
                    </span>
                  </span>
                  {item.detail ? (
                    <span className="mt-0.5 block text-xs text-agent-ink-secondary">
                      {item.detail}
                    </span>
                  ) : null}
                </span>
                {item.at ? (
                  <time dateTime={item.at} className="shrink-0 text-xs text-agent-ink-tertiary">
                    {item.at}
                  </time>
                ) : null}
              </>
            );
            const rowClass = cn(
              "flex w-full items-start gap-3 rounded-xl px-3 py-2 text-left transition-colors dur-fast hover:bg-agent-surface-raised",
              FOCUS,
            );

            return (
              <li key={item.id}>
                {item.href ? (
                  <a
                    href={item.href}
                    onClick={onOpen ? () => onOpen(item) : undefined}
                    className={rowClass}
                  >
                    {body}
                  </a>
                ) : onOpen ? (
                  <button type="button" onClick={() => onOpen(item)} className={rowClass}>
                    {body}
                  </button>
                ) : (
                  <div className={rowClass}>{body}</div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
