import type { JSX, KeyboardEvent, ReactNode } from "react";
import { MoreHorizontal, Pin } from "lucide-react";
import { cn } from "@/lib/utils";
import { AgentAvatar } from "./AgentAvatar";
import { AttentionBadge } from "./AttentionBadge";
import { STATUS_LABELS, StatusDot } from "./StatusDot";
import type { AgentRosterItem } from "./types";

/**
 * A roster row for one agent.
 *
 * The row is a keyboard target with `role="button"`, `tabIndex={0}` and an
 * Enter/Space handler. It is deliberately not a native `<button>`: the row can
 * host its own menu button, and a button inside a button is invalid markup.
 * The Enter/Space handler ignores events that bubbled up from those nested
 * controls so activating the menu never also opens the agent.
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

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    if (event.key !== "Enter" && event.key !== " ") return;
    event.preventDefault();
    onOpen(agent);
  };

  return (
    <div
      role="button"
      tabIndex={0}
      aria-label={`Open ${agent.displayName}, ${statusLabel}`}
      aria-current={active ? "true" : undefined}
      data-agent-name={agent.name}
      data-status={agent.status}
      data-status-reported={agent.statusReported ? "true" : "false"}
      onClick={() => onOpen(agent)}
      onKeyDown={handleKeyDown}
      className={cn(
        "flex w-full cursor-pointer items-start gap-2 rounded-lg border px-3 py-2 text-left transition-colors",
        "border-agent-line-subtle bg-agent-surface-card text-agent-ink-primary hover:bg-agent-surface-raised",
        "focus-visible:border-agent-line-focus",
        active && "border-agent-line-strong bg-agent-surface-raised",
        agent.hidden && "opacity-60",
      )}
    >
      <AgentAvatar name={agent.displayName} size="md" />

      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <div className="flex items-center gap-1.5">
          <span className="truncate text-sm font-medium text-agent-ink-primary">{agent.displayName}</span>
          {agent.isDefault ? (
            <span className="rounded border border-agent-line-subtle px-1 text-[10px] text-agent-ink-tertiary">
              Default
            </span>
          ) : null}
          {agent.pinned ? (
            <Pin className="size-3 text-agent-ink-tertiary" aria-label="Pinned" role="img" />
          ) : null}
          <StatusDot status={agent.status} label={statusLabel} className="ml-auto" />
        </div>
        {agent.title ? (
          <span className="truncate text-xs text-agent-ink-secondary">{agent.title}</span>
        ) : null}
        {agent.description ? (
          <span className="line-clamp-2 text-xs text-agent-ink-tertiary">{agent.description}</span>
        ) : null}
        {agent.machine ? (
          <span className="truncate text-[10px] text-agent-ink-tertiary">{agent.machine}</span>
        ) : null}
        {children}
      </div>

      {agent.unreadCount !== null && agent.unreadCount > 0 ? (
        <AttentionBadge count={agent.unreadCount} kind={agent.attentionKind ?? "unread"} />
      ) : null}

      {onMenu ? (
        <button
          type="button"
          aria-label={`More actions for ${agent.displayName}`}
          onClick={(event) => {
            event.stopPropagation();
            onMenu(agent);
          }}
          className="rounded p-1 text-agent-ink-tertiary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
        >
          <MoreHorizontal className="size-4" aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}
