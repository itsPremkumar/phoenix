import { ChevronDown, EyeOff, Inbox, Pin, Plus, RefreshCw, Search, Users } from "lucide-react";
import type { JSX, ReactNode } from "react";
import { useMemo, useState } from "react";
import { AgentCard, rosterReadState } from "@/components/agents/shared";
import type { AgentRosterSnapshot } from "@/lib/agent-roster";
import { cn } from "@/lib/utils";
import type { AgentRosterItem } from "@/types/agents";
import { type AgentRosterSort, AgentRosterTree } from "./AgentRosterTree";

const SORT_OPTIONS: ReadonlyArray<{ id: AgentRosterSort; label: string }> = [
  { id: "name", label: "Name" },
  { id: "status", label: "Status" },
  { id: "recent", label: "Recent" },
];

const SKELETON_ROWS = [0, 1, 2, 3, 4] as const;

export interface AgentRosterSidebarProps {
  /** The last successful roster read, or `null` before the first one. */
  snapshot: AgentRosterSnapshot | null;
  /**
   * Why the last read failed. When set the roster is *unknown*, and the
   * sidebar says so instead of rendering an empty list.
   */
  readError?: string | null;
  /** A read is in flight; a previously read snapshot stays visible meanwhile. */
  loading?: boolean;
  /** Name of the open agent, if any. */
  selected?: string | null;
  onSelect: (agent: AgentRosterItem) => void;
  onCreate: () => void;
  onRefresh: () => void;
}

function SummaryHeading(props: { icon: ReactNode; label: string; count: number }): JSX.Element {
  return (
    <h3 className="flex items-center gap-1.5 px-1 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
      {props.icon}
      {props.label}
      <span className="tabular-nums">{props.count}</span>
    </h3>
  );
}

function AgentSummarySection(props: {
  label: string;
  ariaLabel: string;
  icon: ReactNode;
  agents: readonly AgentRosterItem[];
  selected: string | null;
  onSelect: (agent: AgentRosterItem) => void;
}): JSX.Element | null {
  if (props.agents.length === 0) return null;
  return (
    <section aria-label={props.ariaLabel} className="flex flex-col gap-1">
      <SummaryHeading icon={props.icon} label={props.label} count={props.agents.length} />
      {props.agents.map((agent) => (
        <AgentCard
          key={agent.name}
          agent={agent}
          active={agent.name === props.selected}
          onOpen={props.onSelect}
        />
      ))}
    </section>
  );
}

/** A failed read is an error with its reason - never an empty roster. */
function ReadError(props: { reason: string; onRetry: () => void }): JSX.Element {
  return (
    <div
      role="alert"
      className="flex flex-col gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-card p-3"
    >
      <p className="text-sm text-agent-ink-primary">Could not read the roster: {props.reason}</p>
      <p className="text-xs text-agent-ink-tertiary">The roster is unknown, not empty.</p>
      <button
        type="button"
        onClick={props.onRetry}
        className="flex items-center gap-1.5 self-start rounded-md border border-agent-line-default px-2 py-1 text-xs font-medium text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
      >
        <RefreshCw aria-hidden="true" className="size-3.5" />
        Retry
      </button>
    </div>
  );
}

/**
 * A refresh failed over a roster we still hold.
 *
 * The last good snapshot stays on screen and the failure is named above it:
 * replacing the list with the error box would lose the roster because a
 * refresh blipped, and silently keeping the list would hide that it is stale.
 */
function StaleReadError(props: { reason: string; onRetry: () => void }): JSX.Element {
  return (
    <div
      role="alert"
      className="mb-2 flex items-start gap-2 rounded-lg border border-agent-status-attention/40 bg-agent-surface-card px-2 py-1.5 text-xs text-agent-ink-secondary"
    >
      <span className="min-w-0 flex-1">
        The roster could not be refreshed: {props.reason}. The list below is the last successful
        read.
      </span>
      <button
        type="button"
        onClick={props.onRetry}
        className="shrink-0 rounded border border-agent-line-default px-1.5 py-0.5 font-medium text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
      >
        Retry
      </button>
    </div>
  );
}

function RosterSkeleton(): JSX.Element {
  return (
    <output
      aria-label="Loading agent roster"
      aria-busy="true"
      className="flex animate-pulse flex-col gap-2"
    >
      {SKELETON_ROWS.map((row) => (
        <div
          key={row}
          className="flex items-center gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-3 py-2"
        >
          <span className="size-9 shrink-0 rounded-full bg-agent-surface-raised" />
          <span className="flex min-w-0 flex-1 flex-col gap-1.5">
            <span className="h-3 w-1/2 rounded bg-agent-surface-raised" />
            <span className="h-2 w-2/3 rounded bg-agent-surface-raised" />
          </span>
        </div>
      ))}
    </output>
  );
}

/**
 * The agent roster sidebar.
 *
 * Sections in order: search, sort, the attention inbox, pinned agents, the
 * machine/section tree, the hidden-agents drawer, and a footer that creates an
 * agent. The tree owns filtering; this component only decides what deserves a
 * summary above it and what the read state is.
 *
 * Read states are distinct: an error shows its reason with Retry, a pending
 * first read shows a skeleton, a successful empty read says "No agents yet".
 */
export function AgentRosterSidebar(props: AgentRosterSidebarProps): JSX.Element {
  const {
    snapshot,
    readError = null,
    loading = false,
    selected = null,
    onSelect,
    onCreate,
    onRefresh,
  } = props;
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<AgentRosterSort>("name");
  const [hiddenOpen, setHiddenOpen] = useState(false);

  const agents = useMemo(() => snapshot?.agents ?? [], [snapshot]);
  const hidden = useMemo(() => agents.filter((agent) => agent.hidden), [agents]);
  const pinned = useMemo(() => agents.filter((agent) => agent.pinned && !agent.hidden), [agents]);
  const attention = useMemo(
    () =>
      agents.filter(
        (agent) => !agent.hidden && (agent.attentionKind !== null || (agent.unreadCount ?? 0) > 0),
      ),
    [agents],
  );
  const searching = query.trim().length > 0;
  const visibleCount = agents.filter((agent) => !agent.hidden).length;

  // A failed refresh over a held snapshot keeps the roster AND names the
  // failure; only a failed first read is an unknown roster.
  const readState = rosterReadState(snapshot, (held) => held.agents.length, readError);
  const staleError = readState.kind === "ready" ? readState.staleError : null;

  let body: JSX.Element;
  if (readState.kind === "unknown") {
    body =
      readState.reason !== null ? (
        <ReadError reason={readState.reason} onRetry={onRefresh} />
      ) : (
        <RosterSkeleton />
      );
  } else if (readState.agentCount === 0) {
    body = <p className="px-2 py-3 text-sm text-agent-ink-tertiary">No agents yet</p>;
  } else {
    body = (
      <div className="flex flex-col gap-3">
        {!searching ? (
          <AgentSummarySection
            label="Attention"
            ariaLabel="Agents needing attention"
            icon={<Inbox aria-hidden="true" className="size-3.5" />}
            agents={attention}
            selected={selected}
            onSelect={onSelect}
          />
        ) : null}

        {!searching ? (
          <AgentSummarySection
            label="Pinned"
            ariaLabel="Pinned agents"
            icon={<Pin aria-hidden="true" className="size-3.5" />}
            agents={pinned}
            selected={selected}
            onSelect={onSelect}
          />
        ) : null}

        <section aria-label="All agents" className="flex flex-col gap-2">
          <SummaryHeading
            icon={<Users aria-hidden="true" className="size-3.5" />}
            label="Agents"
            count={visibleCount}
          />
          <AgentRosterTree
            agents={agents}
            sections={readState.snapshot.sections}
            query={query}
            sort={sort}
            selected={selected}
            onSelect={onSelect}
          />
        </section>

        {hidden.length > 0 || readState.snapshot.hiddenCount > 0 ? (
          <section aria-label="Hidden agents" className="flex flex-col gap-1">
            <button
              type="button"
              aria-expanded={hiddenOpen}
              aria-controls="agent-roster-hidden"
              onClick={() => setHiddenOpen((open) => !open)}
              className="flex w-full items-center gap-1.5 rounded px-1 py-1 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary hover:text-agent-ink-secondary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
            >
              <EyeOff aria-hidden="true" className="size-3.5" />
              Hidden agents
              <span className="tabular-nums">{readState.snapshot.hiddenCount}</span>
              <ChevronDown
                aria-hidden="true"
                className={cn("ml-auto size-3.5 transition-transform", hiddenOpen && "rotate-180")}
              />
            </button>
            {hiddenOpen ? (
              <div id="agent-roster-hidden" className="flex flex-col gap-1 pt-1">
                {hidden.map((agent) => (
                  <AgentCard
                    key={agent.name}
                    agent={agent}
                    active={agent.name === selected}
                    onOpen={onSelect}
                  />
                ))}
              </div>
            ) : null}
          </section>
        ) : null}
      </div>
    );
  }

  return (
    <aside
      aria-label="Agent roster"
      aria-busy={loading}
      className="flex h-full min-h-0 w-full flex-col border-r border-agent-line-subtle bg-agent-surface-panel"
    >
      <div className="flex flex-col gap-2 border-b border-agent-line-subtle p-3">
        <label className="relative block">
          <span className="sr-only">Search agents</span>
          <Search
            aria-hidden="true"
            className="pointer-events-none absolute left-2 top-1/2 size-4 -translate-y-1/2 text-agent-ink-tertiary"
          />
          <input
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search agents"
            className="w-full rounded-md border border-agent-line-default bg-agent-surface-card py-1.5 pl-8 pr-2 text-sm text-agent-ink-primary placeholder:text-agent-ink-tertiary focus-visible:border-agent-line-focus focus-visible:outline-none"
          />
        </label>

        <fieldset
          className="m-0 min-w-0 border-0 p-0 flex items-center gap-1"
          aria-label="Sort agents"
        >
          {SORT_OPTIONS.map((option) => (
            <button
              key={option.id}
              type="button"
              aria-pressed={sort === option.id}
              onClick={() => setSort(option.id)}
              className={cn(
                "rounded px-2 py-1 text-xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus",
                sort === option.id
                  ? "bg-agent-surface-raised font-medium text-agent-ink-primary"
                  : "text-agent-ink-tertiary hover:text-agent-ink-secondary",
              )}
            >
              {option.label}
            </button>
          ))}
          {loading && snapshot ? (
            <>
              <RefreshCw
                aria-hidden="true"
                className="ml-auto size-3.5 animate-spin text-agent-ink-tertiary"
              />
              <span className="sr-only">Refreshing roster</span>
            </>
          ) : null}
        </fieldset>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-2">
        {staleError !== null ? <StaleReadError reason={staleError} onRetry={onRefresh} /> : null}
        {body}
      </div>

      <footer className="border-t border-agent-line-subtle p-2">
        <button
          type="button"
          onClick={onCreate}
          className="flex w-full items-center justify-center gap-1.5 rounded-md border border-agent-line-default bg-agent-surface-raised px-3 py-1.5 text-sm font-medium text-agent-ink-primary hover:bg-agent-surface-card focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
        >
          <Plus aria-hidden="true" className="size-4" />
          New agent
        </button>
      </footer>
    </aside>
  );
}
