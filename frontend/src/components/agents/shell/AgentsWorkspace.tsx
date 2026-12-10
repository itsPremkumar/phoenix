import { useState } from "react";
import type { JSX } from "react";
import { Plus, RotateCcw } from "lucide-react";
import { AgentRosterSidebar } from "@/components/agents/roster/AgentRosterSidebar";
import { AgentAvatar, StatusDot } from "@/components/agents/shared";
import { STATUS_LABELS } from "@/components/agents/shared/StatusDot";
import type { AgentRosterItem } from "@/components/agents/shared";
import { BotCreateDialog } from "@/components/bots/BotCreateDialog";
import { fetchAgentRoster, type AgentRosterSnapshot } from "@/lib/agent-roster";
import { useAsyncRead, type AsyncRead } from "@/lib/use-async-read";
import {
  AGENTS_DESTINATION_LABELS,
  AgentsWorkspaceRail,
  type AgentsWorkspaceDestination,
} from "./AgentsWorkspaceRail";

export interface AgentsWorkspaceProps {
  /**
   * The operator picked an agent in the roster. The parent decides what that
   * opens; this shell also stages the agent's details.
   */
  onSelectAgent: (agent: AgentRosterItem) => void;
  /** Open the full agent hub for this agent (`/bots/:name`). */
  onOpenAgentPage: (agent: AgentRosterItem) => void;
  /**
   * Swap back to the classic `BotGallery`. The parent owns the
   * `agents.workspace_v2` preference, so it stays the one source of truth for
   * which mode renders and can persist the choice across reloads.
   */
  onUseClassic: () => void;
}

/** The roster read as the sidebar's three distinct states, never collapsed. */
function rosterReadState(read: AsyncRead<AgentRosterSnapshot>): {
  snapshot: AgentRosterSnapshot | null;
  readError: string | null;
  loading: boolean;
} {
  if (read.state === "ok") {
    return { snapshot: read.value, readError: null, loading: read.stale === true };
  }
  if (read.state === "error") {
    return { snapshot: read.previous ?? null, readError: read.reason, loading: false };
  }
  return { snapshot: null, readError: null, loading: true };
}

function lastActiveLabel(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString();
}

function StageFact(props: { label: string; value: string }): JSX.Element {
  return (
    <div className="flex flex-col gap-0.5">
      <dt className="text-xs uppercase tracking-wide text-agent-ink-tertiary">{props.label}</dt>
      <dd className="text-sm text-agent-ink-primary">{props.value}</dd>
    </div>
  );
}

/**
 * The selected agent's staged details.
 *
 * It renders only what the roster actually reported: an unreported status is
 * labelled "Status not reported" rather than shown as a live offline dot, and
 * an unreported unread count renders nothing instead of `0`.
 */
function AgentStage(props: {
  agent: AgentRosterItem;
  onOpenAgentPage: (agent: AgentRosterItem) => void;
}): JSX.Element {
  const { agent } = props;
  const statusLabel = agent.statusReported ? STATUS_LABELS[agent.status] : "Status not reported";
  const facts: Array<{ label: string; value: string }> = [];
  if (agent.title) facts.push({ label: "Title", value: agent.title });
  if (agent.machine) facts.push({ label: "Machine", value: agent.machine });
  if (agent.unreadCount !== null) facts.push({ label: "Unread", value: String(agent.unreadCount) });
  if (agent.lastActive) facts.push({ label: "Last active", value: lastActiveLabel(agent.lastActive) });
  return (
    <article aria-label={`${agent.displayName} details`} className="flex max-w-2xl flex-col gap-4">
      <header className="flex flex-wrap items-start gap-3">
        <AgentAvatar name={agent.displayName} label={agent.displayName} size="lg" />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex items-center gap-2">
            <h2 className="truncate text-base font-semibold text-agent-ink-primary">
              {agent.displayName}
            </h2>
            {agent.isDefault ? (
              <span className="rounded border border-agent-line-subtle px-1 text-xs text-agent-ink-tertiary">
                Default
              </span>
            ) : null}
          </div>
          <p className="text-xs text-agent-ink-tertiary">
            @{agent.name}
            {agent.title ? ` · ${agent.title}` : ""}
          </p>
          <span className="inline-flex items-center gap-1.5 text-xs text-agent-ink-secondary">
            <StatusDot status={agent.status} label={statusLabel} />
            {statusLabel}
            {agent.machine ? (
              <span className="text-agent-ink-tertiary">· {agent.machine}</span>
            ) : null}
          </span>
        </div>
        <button
          type="button"
          onClick={() => props.onOpenAgentPage(agent)}
          className="rounded-md border border-agent-line-default bg-agent-surface-raised px-2.5 py-1.5 text-xs font-medium text-agent-ink-primary hover:bg-agent-surface-card focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
        >
          Open agent page
        </button>
      </header>

      {agent.description ? (
        <p className="max-w-prose text-sm text-agent-ink-secondary">{agent.description}</p>
      ) : null}

      {facts.length > 0 ? (
        <dl className="grid grid-cols-2 gap-3 rounded-lg border border-agent-line-subtle bg-agent-surface-card p-3">
          {facts.map((fact) => (
            <StageFact key={fact.label} label={fact.label} value={fact.value} />
          ))}
        </dl>
      ) : null}
    </article>
  );
}

/**
 * The Agents workspace shell: a local rail, the agent roster sidebar and a
 * stage, inside the Bots destination.
 *
 * The roster is read through the same tri-state client the sidebar consumes:
 * a failed read keeps the last snapshot visible but is named as an error, and
 * a pending first read is a skeleton - neither is rendered as an empty roster.
 *
 * "Classic Bot Mode" asks the parent to swap this shell for the existing
 * `BotGallery`; the parent owns the reversible `agents.workspace_v2`
 * preference so the classic gallery stays one click away during rollout.
 */
export function AgentsWorkspace(props: AgentsWorkspaceProps): JSX.Element {
  const { read, reload } = useAsyncRead<AgentRosterSnapshot>({
    load: fetchAgentRoster,
    keepPrevious: true,
  });
  const { snapshot, readError, loading } = rosterReadState(read);
  const [destination, setDestination] = useState<AgentsWorkspaceDestination>("agents");
  const [selectedName, setSelectedName] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);

  const selected =
    selectedName === null
      ? null
      : (snapshot?.agents.find((agent) => agent.name === selectedName) ?? null);

  const handleSelect = (agent: AgentRosterItem) => {
    setSelectedName(agent.name);
    props.onSelectAgent(agent);
  };

  let stage: JSX.Element;
  if (destination !== "agents") {
    stage = (
      <div className="flex max-w-md flex-col items-start gap-2">
        <h2 className="text-base font-semibold text-agent-ink-primary">
          {AGENTS_DESTINATION_LABELS[destination]}
        </h2>
        <p className="text-sm text-agent-ink-secondary">
          This part of the Agents workspace arrives in a later wave. The roster and the
          agent details are available under Agents.
        </p>
        <button
          type="button"
          onClick={() => setDestination("agents")}
          className="rounded-md border border-agent-line-default px-2.5 py-1.5 text-xs font-medium text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
        >
          Back to agents
        </button>
      </div>
    );
  } else if (selected) {
    stage = <AgentStage agent={selected} onOpenAgentPage={props.onOpenAgentPage} />;
  } else if (readError && !snapshot) {
    stage = (
      <div className="flex max-w-md flex-col items-start gap-2">
        <h2 className="text-base font-semibold text-agent-ink-primary">
          The roster could not be read
        </h2>
        <p className="text-sm text-agent-ink-secondary">{readError}</p>
        <p className="text-xs text-agent-ink-tertiary">The roster is unknown, not empty.</p>
        <button
          type="button"
          onClick={reload}
          className="rounded-md border border-agent-line-default px-2.5 py-1.5 text-xs font-medium text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
        >
          Retry
        </button>
      </div>
    );
  } else {
    stage = (
      <div className="flex max-w-md flex-col items-start gap-2">
        <h2 className="text-base font-semibold text-agent-ink-primary">Pick an agent</h2>
        <p className="text-sm text-agent-ink-secondary">
          Select an agent from the roster to see its details here, or create a new one.
        </p>
        <button
          type="button"
          onClick={() => setCreateOpen(true)}
          className="inline-flex items-center gap-1.5 rounded-md border border-agent-line-default bg-agent-surface-raised px-2.5 py-1.5 text-xs font-medium text-agent-ink-primary hover:bg-agent-surface-card focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
        >
          <Plus aria-hidden="true" className="size-3.5" />
          New agent
        </button>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 w-full flex-1 flex-col">
      <div className="grid min-h-0 flex-1 grid-cols-[4rem_18rem_minmax(0,1fr)]">
        <AgentsWorkspaceRail
          active={destination}
          onNavigate={setDestination}
          onCreateAgent={() => setCreateOpen(true)}
        />
        <AgentRosterSidebar
          snapshot={snapshot}
          readError={readError}
          loading={loading}
          selected={selectedName}
          onSelect={handleSelect}
          onCreate={() => setCreateOpen(true)}
          onRefresh={reload}
        />
        <section
          aria-label="Agent stage"
          className="flex min-h-0 flex-col bg-agent-surface-canvas"
        >
          <header className="flex items-center justify-between gap-2 border-b border-agent-line-subtle px-4 py-2">
            <h1 className="text-sm font-semibold text-agent-ink-primary">
              {AGENTS_DESTINATION_LABELS[destination]}
            </h1>
            <button
              type="button"
              onClick={props.onUseClassic}
              className="inline-flex items-center gap-1.5 rounded-md border border-agent-line-default px-2 py-1 text-xs font-medium text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
            >
              <RotateCcw aria-hidden="true" className="size-3.5" />
              Classic Bot Mode
            </button>
          </header>
          <div className="min-h-0 flex-1 overflow-y-auto p-6">{stage}</div>
        </section>
      </div>
      {createOpen ? (
        <BotCreateDialog onClose={() => setCreateOpen(false)} onCreated={reload} />
      ) : null}
    </div>
  );
}
