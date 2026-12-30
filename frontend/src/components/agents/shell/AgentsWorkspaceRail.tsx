import {
  Activity,
  CalendarClock,
  Inbox,
  type LucideIcon,
  MessagesSquare,
  Play,
  Plus,
  Settings,
  Users,
} from "lucide-react";
import type { JSX } from "react";
import { cn } from "@/lib/utils";

/** The destinations the local rail offers. */
export type AgentsWorkspaceDestination =
  "inbox" | "agents" | "group-chats" | "routines" | "runs" | "fleet" | "settings";

/**
 * Visible names, owned here so the rail and the stage that names the active
 * destination cannot drift apart.
 */
export const AGENTS_DESTINATION_LABELS: Record<AgentsWorkspaceDestination, string> = {
  inbox: "Inbox",
  agents: "Agents",
  "group-chats": "Group chats",
  routines: "Routines",
  runs: "Runs",
  fleet: "Fleet",
  settings: "Settings",
};

const DESTINATION_ICONS: Record<AgentsWorkspaceDestination, LucideIcon> = {
  inbox: Inbox,
  agents: Users,
  "group-chats": MessagesSquare,
  routines: CalendarClock,
  runs: Play,
  fleet: Activity,
  settings: Settings,
};

const DESTINATION_ORDER: ReadonlyArray<AgentsWorkspaceDestination> = [
  "inbox",
  "agents",
  "group-chats",
  "routines",
  "runs",
  "fleet",
  "settings",
];

export interface AgentsWorkspaceRailProps {
  /** The destination the stage is showing. */
  active: AgentsWorkspaceDestination;
  onNavigate: (destination: AgentsWorkspaceDestination) => void;
  /** Opens the create-agent flow, the rail's one write action. */
  onCreateAgent: () => void;
}

/**
 * The Agents workspace's local icon rail.
 *
 * Every destination is a native button with a visible label, so the rail is
 * keyboard reachable and each stop is announced by name. The active one
 * carries `aria-current="page"` instead of relying on colour alone, and focus
 * is drawn with the shared focus line token.
 */
export function AgentsWorkspaceRail(props: AgentsWorkspaceRailProps): JSX.Element {
  return (
    <nav
      aria-label="Agent workspace"
      className="flex h-full min-h-0 w-16 shrink-0 flex-col gap-1 overflow-y-auto border-r border-agent-line-subtle bg-agent-surface-panel p-2"
    >
      {DESTINATION_ORDER.map((destination) => {
        const Icon = DESTINATION_ICONS[destination];
        const active = props.active === destination;
        return (
          <button
            key={destination}
            type="button"
            aria-current={active ? "page" : undefined}
            onClick={() => props.onNavigate(destination)}
            className={cn(
              "flex flex-col items-center gap-1 rounded-lg px-1 py-2 text-xs font-medium",
              "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus",
              active
                ? "bg-agent-surface-raised text-agent-ink-primary"
                : "text-agent-ink-secondary hover:bg-agent-surface-card hover:text-agent-ink-primary",
            )}
          >
            <Icon aria-hidden="true" className="size-4" />
            <span className="text-center leading-tight">
              {AGENTS_DESTINATION_LABELS[destination]}
            </span>
          </button>
        );
      })}
      <button
        type="button"
        onClick={props.onCreateAgent}
        className="mt-auto flex flex-col items-center gap-1 rounded-lg border border-agent-line-default px-1 py-2 text-xs font-medium text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
      >
        <Plus aria-hidden="true" className="size-4" />
        <span className="text-center leading-tight">New agent</span>
      </button>
    </nav>
  );
}
