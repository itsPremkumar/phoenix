import type { JSX, ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { cn } from "@/lib/utils";
import { StatusDot } from "./StatusDot";
import type { AgentStatus } from "@/types/agents";

/**
 * A collapsible group of agents that share one machine.
 *
 * The header is only a disclosure when `onToggle` is supplied: rendering
 * `aria-expanded` on a control that cannot toggle would promise an
 * interaction that does not exist. When the group is collapsed the children
 * are not rendered at all, so they also leave the tab order.
 */
export function MachineGroup(props: {
  name: string;
  status?: AgentStatus;
  count: number;
  collapsed?: boolean;
  onToggle?: () => void;
  children: ReactNode;
}): JSX.Element {
  const isCollapsed = props.collapsed ?? false;
  const heading = (
    <>
      {props.status ? <StatusDot status={props.status} /> : null}
      <span className="truncate text-sm font-medium text-agent-ink-primary">{props.name}</span>
      <span className="text-xs tabular-nums text-agent-ink-tertiary">{props.count}</span>
    </>
  );

  return (
    <section className="rounded-lg border border-agent-line-subtle bg-agent-surface-panel">
      {props.onToggle ? (
        <button
          type="button"
          aria-expanded={!isCollapsed}
          onClick={props.onToggle}
          className="flex w-full items-center gap-2 rounded-t-lg px-3 py-2 text-left hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
        >
          <ChevronRight
            aria-hidden="true"
            className={cn(
              "size-4 shrink-0 text-agent-ink-tertiary transition-transform",
              !isCollapsed && "rotate-90",
            )}
          />
          {heading}
        </button>
      ) : (
        <div className="flex items-center gap-2 px-3 py-2">{heading}</div>
      )}
      {!isCollapsed ? <div className="flex flex-col gap-1 px-2 pb-2">{props.children}</div> : null}
    </section>
  );
}
