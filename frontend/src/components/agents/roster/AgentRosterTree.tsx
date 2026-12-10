import { useMemo, useState } from "react";
import type { JSX } from "react";
import { AgentCard, MachineGroup } from "@/components/agents/shared";
import type { AgentRosterItem, AgentStatus } from "@/components/agents/shared";
import type { AgentSection } from "@/lib/agent-roster";

/** How the roster is ordered inside each group. */
export type AgentRosterSort = "name" | "status" | "recent";

/** The label machine-less agents are grouped under. */
const NO_MACHINE = "Unassigned machine";

/**
 * Status order for the "status" sort: agents that need a person come first,
 * quiet ones last. The order is a product decision, not the lifecycle order.
 */
const STATUS_SORT_RANK: Record<AgentStatus, number> = {
  attention: 0,
  error: 1,
  busy: 2,
  online: 3,
  paused: 4,
  offline: 5,
};

/** Case-insensitive match over every field a person might search by. */
export function matchesAgentQuery(agent: AgentRosterItem, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  const fields = [
    agent.displayName,
    agent.name,
    agent.title,
    agent.description,
    agent.machine,
    agent.sectionId,
    agent.attentionKind,
  ];
  return fields.some(
    (field) => typeof field === "string" && field.toLowerCase().includes(needle),
  );
}

/**
 * Apply the search filter.
 *
 * Hidden agents live in the sidebar's hidden drawer, so the empty query leaves
 * them out of the tree - but a non-empty query searches them too. Hiding is a
 * presentation choice, never a reason for a search to miss an agent.
 */
export function filterRosterAgents(agents: AgentRosterItem[], query: string): AgentRosterItem[] {
  const searching = query.trim().length > 0;
  return agents.filter((agent) => (searching || !agent.hidden) && matchesAgentQuery(agent, query));
}

function lastActiveMs(agent: AgentRosterItem): number {
  if (!agent.lastActive) return Number.NEGATIVE_INFINITY;
  const ms = Date.parse(agent.lastActive);
  return Number.isFinite(ms) ? ms : Number.NEGATIVE_INFINITY;
}

/** Order one group; ties fall back to the display name so the order is stable. */
export function sortRosterAgents(agents: AgentRosterItem[], sort: AgentRosterSort): AgentRosterItem[] {
  const ordered = [...agents];
  if (sort === "status") {
    ordered.sort(
      (left, right) =>
        STATUS_SORT_RANK[left.status] - STATUS_SORT_RANK[right.status] ||
        left.displayName.localeCompare(right.displayName),
    );
  } else if (sort === "recent") {
    ordered.sort((left, right) => {
      const delta = lastActiveMs(right) - lastActiveMs(left);
      if (Number.isFinite(delta) && delta !== 0) return delta;
      return left.displayName.localeCompare(right.displayName);
    });
  } else {
    ordered.sort((left, right) => left.displayName.localeCompare(right.displayName));
  }
  return ordered;
}

interface AgentBucket {
  key: string;
  name: string;
  agents: AgentRosterItem[];
}

/**
 * Split one machine's agents by section.
 *
 * Known sections come first in their configured order, then Unassigned, then
 * any section id the read did not list - shown by its id, never renamed to
 * "Unassigned", which would claim the agent has no section.
 */
function sectionBuckets(agents: AgentRosterItem[], sections: AgentSection[]): AgentBucket[] {
  const grouped = new Map<string | null, AgentRosterItem[]>();
  for (const agent of agents) {
    const list = grouped.get(agent.sectionId);
    if (list) list.push(agent);
    else grouped.set(agent.sectionId, [agent]);
  }

  const buckets: AgentBucket[] = [];
  const ordered = [...sections].sort(
    (left, right) => left.sortOrder - right.sortOrder || left.name.localeCompare(right.name),
  );
  for (const section of ordered) {
    const list = grouped.get(section.id);
    if (!list || list.length === 0) continue;
    buckets.push({ key: `section:${section.id}`, name: section.name, agents: list });
    grouped.delete(section.id);
  }

  const unassigned = grouped.get(null);
  if (unassigned && unassigned.length > 0) {
    buckets.push({ key: "section:unassigned", name: "Unassigned", agents: unassigned });
    grouped.delete(null);
  }

  for (const [id, list] of [...grouped.entries()].sort(([left], [right]) =>
    String(left).localeCompare(String(right)),
  )) {
    if (id === null || list.length === 0) continue;
    buckets.push({ key: `section:${id}`, name: id, agents: list });
  }
  return buckets;
}

/** Group agents by the machine that runs them; machine-less agents go last. */
function machineBuckets(agents: AgentRosterItem[]): AgentBucket[] {
  const grouped = new Map<string, AgentRosterItem[]>();
  for (const agent of agents) {
    const key = agent.machine ?? NO_MACHINE;
    const list = grouped.get(key);
    if (list) list.push(agent);
    else grouped.set(key, [agent]);
  }
  const rank = (name: string) => (name === NO_MACHINE ? 1 : 0);
  return [...grouped.entries()]
    .sort(([left], [right]) => rank(left) - rank(right) || left.localeCompare(right))
    .map(([name, list]) => ({ key: `machine:${name}`, name, agents: list }));
}

export interface AgentRosterTreeProps {
  /** Every agent, hidden ones included; the tree decides what the query shows. */
  agents: AgentRosterItem[];
  sections: AgentSection[];
  query: string;
  sort?: AgentRosterSort;
  /** Name of the open agent, if any. */
  selected?: string | null;
  onSelect: (agent: AgentRosterItem) => void;
}

/**
 * The roster body: machines, then sections (plus Unassigned), then agent cards.
 *
 * This component owns the filtering so every caller - the sidebar today, any
 * other surface later - gets the same answer to "does a hidden agent match?".
 */
export function AgentRosterTree(props: AgentRosterTreeProps): JSX.Element {
  const { agents, sections, query, sort = "name", selected = null, onSelect } = props;
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const searching = query.trim().length > 0;

  const visible = useMemo(
    () => sortRosterAgents(filterRosterAgents(agents, query), sort),
    [agents, query, sort],
  );
  const machines = useMemo(() => machineBuckets(visible), [visible]);

  if (visible.length === 0) {
    return (
      <p className="px-3 py-2 text-sm text-agent-ink-tertiary">
        {searching ? "No agents match your search." : "No visible agents."}
      </p>
    );
  }

  return (
    <div className="flex flex-col gap-2">
      {machines.map((machine) => {
        const isCollapsed = collapsed[machine.key] ?? false;
        return (
          <MachineGroup
            key={machine.key}
            name={machine.name}
            count={machine.agents.length}
            collapsed={isCollapsed}
            onToggle={() =>
              setCollapsed((current) => ({ ...current, [machine.key]: !isCollapsed }))
            }
          >
            {sectionBuckets(machine.agents, sections).map((bucket) => (
              <div key={bucket.key} className="flex flex-col gap-1">
                <p className="px-2 pt-1 text-xs font-medium uppercase tracking-wide text-agent-ink-tertiary">
                  {bucket.name}
                </p>
                {bucket.agents.map((agent) => (
                  <AgentCard
                    key={agent.name}
                    agent={agent}
                    active={agent.name === selected}
                    onOpen={onSelect}
                  />
                ))}
              </div>
            ))}
          </MachineGroup>
        );
      })}
    </div>
  );
}
