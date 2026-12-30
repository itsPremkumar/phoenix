import { MoreHorizontal, Pin } from "lucide-react";
import type { JSX, ReactNode } from "react";
import { cn } from "@/lib/utils";
import type { AgentRosterItem } from "@/types/agents";
import { AgentAvatar } from "./AgentAvatar";
import { ATTENTION_KIND_LABELS, AttentionBadge, formatAttentionCount } from "./AttentionBadge";
import { STATUS_LABELS, StatusDot } from "./StatusDot";

/**
 * A roster row for one agent.
 *
 * The row is a wrapper, not one big button: the card body is a native
 * `<button>`, while the unread badge and the menu button are siblings. ARIA
 * treats descendants of a button as presentational, so nesting them would hide
 * the menu action and the badge from assistive technology.
 *
 * `children` renders inside the button body, so it must stay
 * non-interactive; actions belong in `onMenu`.
 */
export function AgentCard(props: {
  agent: AgentRosterItem;
  active?: boolean;
  onOpen: (agent: AgentRosterItem) => void;
  onMenu?: (agent: AgentRosterItem) => void;
  children?: ReactNode;
}): JSX.Element {
  const { agent, active = false, onOpen, onMenu, children } = props;
  const statusLabel = agent.statusReported ? STATUS_LABELS[agent.status] : "Status not reported";
  const unread = agent.unreadCount !== null && agent.unreadCount > 0 ? agent.unreadCount : null;
  const attentionKind = agent.attentionKind ?? "unread";
  // The visible badge is outside the button-role body, so its meaning is folded
  // into the accessible name to keep the two from disagreeing.
  const unreadLabel =
    unread === null
      ? ""
      : `, ${formatAttentionCount(unread)} ${ATTENTION_KIND_LABELS[attentionKind]}`;
  const pinnedLabel = agent.pinned ? ", pinned" : "";
  const accessibleName = `Open ${agent.displayName}, ${statusLabel}${unreadLabel}${pinnedLabel}`;

  return (
    <div
      className={cn(
        "flex w-full items-start gap-2 rounded-lg border px-3 py-2 transition-colors",
        "border-agent-line-subtle bg-agent-surface-card hover:bg-agent-surface-raised",
        active && "border-agent-line-strong bg-agent-surface-raised",
        agent.hidden && "opacity-60",
      )}
    >
      <button
        type="button"
        aria-label={accessibleName}
        aria-current={active ? "true" : undefined}
        data-agent-name={agent.name}
        data-status={agent.status}
        data-status-reported={agent.statusReported ? "true" : "false"}
        onClick={() => onOpen(agent)}
        className={cn(
          "flex min-w-0 flex-1 cursor-pointer items-start gap-2 rounded-md border border-transparent text-left",
          "focus-visible:border-agent-line-focus",
        )}
      >
        <AgentAvatar name={agent.displayName} size="md" />

        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <div className="flex items-center gap-1.5">
            <span className="truncate text-sm font-medium text-agent-ink-primary">
              {agent.displayName}
            </span>
            {agent.isDefault ? (
              <span className="rounded border border-agent-line-subtle px-1 text-xs text-agent-ink-tertiary">
                Default
              </span>
            ) : null}
            {agent.pinned ? (
              <Pin className="size-3 text-agent-ink-tertiary" aria-hidden="true" />
            ) : null}
            <StatusDot status={agent.status} label={statusLabel} className="ml-auto" />
          </div>
          {agent.title ? (
            <span className="truncate text-xs text-agent-ink-secondary">{agent.title}</span>
          ) : null}
          {agent.description ? (
            <span className="line-clamp-2 text-xs text-agent-ink-tertiary">
              {agent.description}
            </span>
          ) : null}
          {agent.machine ? (
            <span className="truncate text-xs text-agent-ink-tertiary">{agent.machine}</span>
          ) : null}
          {children}
        </div>
      </button>

      {unread !== null ? <AttentionBadge count={unread} kind={attentionKind} /> : null}

      {onMenu ? (
        <button
          type="button"
          aria-label={`More actions for ${agent.displayName}`}
          onClick={() => onMenu(agent)}
          className="rounded p-1 text-agent-ink-tertiary hover:bg-agent-surface-raised hover:text-agent-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
        >
          <MoreHorizontal className="size-4" aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}
