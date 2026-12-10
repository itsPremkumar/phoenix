// chat-modes.ts — the one declaration of every execution mode the composer
// offers.
//
// Before this catalog the modes lived in three places with three vocabularies:
// `delegation-mode-view.ts` built the subagent select's static rows,
// `swarm-preference.ts` declared the swarm topologies, and the composer kept
// the `off` default beside them. Nothing could enumerate the whole set, so
// "which modes exist" was only answerable by reading three files.
//
// This module is deliberately pure: no React, no storage, no server reads. The
// dynamic `type:*` worker rows stay in `delegation-mode-view.ts` because they
// come from the Gateway catalog; the two failure sentinels (`value=""`) stay
// there for the same reason. Everything static is here.
//
// `chat-modes.test.mjs` is the retention proof: it compares this catalog to the
// live output of the two legacy sources, so a mode, label or hint cannot be
// dropped, renamed or duplicated while the old code still ships.

/** The four kinds of execution mode, in the order a picker shows them. */
export const CHAT_MODE_GROUPS = ["answer", "delegate", "multi-agent", "swarm"] as const;

export type ChatModeGroup = (typeof CHAT_MODE_GROUPS)[number];

/** Every mode the catalog declares. Stable ids; the wire value is `ChatMode.value`. */
export type ChatModeId =
  | "answer"
  | "delegate:auto"
  | "delegate:quick"
  | "delegate:research"
  | "delegate:general"
  | "delegate:deep-research"
  | "multi-agent:arena"
  | "multi-agent:workflow"
  | "multi-agent:council"
  | "multi-agent:deliberation"
  | "multi-agent:orchestration"
  | "swarm:auto"
  | "swarm:parallel"
  | "swarm:map_reduce"
  | "swarm:scatter_gather"
  | "swarm:hierarchical"
  | "swarm:debate"
  | "swarm:ensemble"
  | "swarm:coding_worktree"
  | "swarm:read_fanout"
  | "swarm:critical_path_split";

/**
 * One execution mode.
 *
 * `value` is the mode's own wire value: a delegation value (`off`, `auto`,
 * `category:*`), an engine value (`engine:*`), or a swarm topology. The same
 * string can occur in two groups (`auto` is both a delegation mode and a swarm
 * topology), so the unique key is `id`, never `value`.
 */
export interface ChatMode {
  id: ChatModeId;
  group: ChatModeGroup;
  /** Short name shown in a picker row. */
  label: string;
  /** One-line explanation; never empty. */
  description: string;
  /** Secondary line the current subagent select renders; `""` when it renders none. */
  hint: string;
  /** This mode's value on its own wire contract. */
  value: string;
}

/** A titled run of modes, as the modes sheet renders one group. */
export interface ChatModeGroupSection {
  group: ChatModeGroup;
  label: string;
  modes: ChatMode[];
}

const GROUP_LABELS: Record<ChatModeGroup, string> = {
  answer: "Answer",
  delegate: "Delegate",
  "multi-agent": "Multi-agent run",
  swarm: "Swarm",
};

/**
 * The `swarm:` namespace for swarm topologies in the shared selector space.
 *
 * Not a wire value: `SwarmModeControl` sends the bare topology. It exists
 * because `auto` names both a delegation mode and a topology, and a unified
 * mode value must never be ambiguous. Same reason `engine:` is namespaced in
 * `delegation-mode-view.ts`.
 */
const SWARM_VALUE_PREFIX = "swarm:";

/**
 * The static execution modes.
 *
 * Order is the operator's order, not alphabetical: the delegation rows keep the
 * cost ordering the subagent select established (cheapest preset first), the
 * engines keep the order they are offered in, and the swarm topologies keep
 * `auto` first because it is the default.
 */
export const CHAT_MODES: readonly ChatMode[] = Object.freeze([
  {
    id: "answer",
    group: "answer",
    label: "Off",
    description: "answer without delegating",
    hint: "answer without delegating",
    value: "off",
  },
  {
    id: "delegate:auto",
    group: "delegate",
    label: "Auto",
    description: "Phoenix decides whether to delegate",
    hint: "Phoenix decides whether to delegate",
    value: "auto",
  },
  {
    id: "delegate:quick",
    group: "delegate",
    label: "Quick",
    description: "low-latency, bounded · 15 turns · 2 min cap · ceiling applies per delegated task",
    hint: "low-latency, bounded · 15 turns · 2 min cap",
    value: "category:quick",
  },
  {
    id: "delegate:research",
    group: "delegate",
    label: "Research",
    description: "multi-source, verified claims · 100 turns",
    hint: "multi-source, verified claims · 100 turns",
    value: "category:research",
  },
  {
    id: "delegate:general",
    group: "delegate",
    label: "General",
    description: "standard bounded helper",
    hint: "standard bounded helper",
    value: "category:general",
  },
  {
    id: "delegate:deep-research",
    group: "delegate",
    label: "Deep research",
    description: "five-pass evidence workflow",
    hint: "five-pass evidence workflow",
    value: "category:deep-research",
  },
  {
    id: "multi-agent:arena",
    group: "multi-agent",
    label: "Arena",
    description: "competitive sub-agents, judged — starts its own run",
    hint: "competitive sub-agents, judged — starts its own run",
    value: "engine:arena",
  },
  {
    id: "multi-agent:workflow",
    group: "multi-agent",
    label: "Dynamic workflow",
    description: "the engine picks the tier per prompt — auto-routed",
    hint: "the engine picks the tier per prompt — auto-routed",
    value: "engine:workflow",
  },
  {
    id: "multi-agent:council",
    group: "multi-agent",
    label: "Council",
    description: "several models settle one disagreement — starts its own run",
    hint: "several models settle one disagreement — starts its own run",
    value: "engine:council",
  },
  {
    id: "multi-agent:deliberation",
    group: "multi-agent",
    label: "Staged deliberation",
    description: "ordered stages with quorum and recorded dissent",
    hint: "ordered stages with quorum and recorded dissent",
    value: "engine:deliberation",
  },
  {
    id: "multi-agent:orchestration",
    group: "multi-agent",
    label: "Orchestration mode",
    description: "per project: parallel, moderated, quorum, round_robin",
    hint: "per project: parallel, moderated, quorum, round_robin",
    value: "engine:orchestration",
  },
  {
    id: "swarm:auto",
    group: "swarm",
    label: "Auto",
    description: "route from the goal and measured task graph",
    hint: "",
    value: "auto",
  },
  {
    id: "swarm:parallel",
    group: "swarm",
    label: "Parallel",
    description: "independent tasks run together",
    hint: "",
    value: "parallel",
  },
  {
    id: "swarm:map_reduce",
    group: "swarm",
    label: "Map→Reduce",
    description: "split inputs, then combine results",
    hint: "",
    value: "map_reduce",
  },
  {
    id: "swarm:scatter_gather",
    group: "swarm",
    label: "Scatter→Gather",
    description: "broad exploration with a collection phase",
    hint: "",
    value: "scatter_gather",
  },
  {
    id: "swarm:hierarchical",
    group: "swarm",
    label: "Hierarchical",
    description: "delegate planning through task levels",
    hint: "",
    value: "hierarchical",
  },
  {
    id: "swarm:debate",
    group: "swarm",
    label: "Debate",
    description: "independent positions challenge one another",
    hint: "",
    value: "debate",
  },
  {
    id: "swarm:ensemble",
    group: "swarm",
    label: "Ensemble",
    description: "independent solutions feed a synthesis",
    hint: "",
    value: "ensemble",
  },
  {
    id: "swarm:coding_worktree",
    group: "swarm",
    // Kept verbatim: the current selector splits only on " — ", so a tuple
    // written with a plain hyphen renders in full. Shortening it here would be
    // a visual change smuggled in by a refactor.
    label: "Coding Worktree - isolate coding workers in worktrees",
    description: "isolate coding workers in worktrees",
    hint: "",
    value: "coding_worktree",
  },
  {
    id: "swarm:read_fanout",
    group: "swarm",
    label: "Read Fanout - N read-only workers, safe to scale wide",
    description: "N read-only workers, safe to scale wide",
    hint: "",
    value: "read_fanout",
  },
  {
    id: "swarm:critical_path_split",
    group: "swarm",
    label: "Critical Path Split - balance the longest branch",
    description: "balance the longest branch",
    hint: "",
    value: "critical_path_split",
  },
]);

/** The catalog mode with this id, or `null` when nothing declares it. */
export function chatModeById(id: ChatModeId): ChatMode | null {
  return CHAT_MODES.find((mode) => mode.id === id) ?? null;
}

/**
 * Modes in one group, or every group as ordered sections.
 *
 * The no-argument form is what a modes sheet renders; the group form is what a
 * single control (the swarm selector) needs.
 */
export function chatModesByGroup(): ChatModeGroupSection[];
export function chatModesByGroup(group: ChatModeGroup): ChatMode[];
export function chatModesByGroup(group?: ChatModeGroup): ChatModeGroupSection[] | ChatMode[] {
  if (group) return CHAT_MODES.filter((mode) => mode.group === group);
  return CHAT_MODE_GROUPS.map((candidate) => ({
    group: candidate,
    label: GROUP_LABELS[candidate],
    modes: CHAT_MODES.filter((mode) => mode.group === candidate),
  }));
}

/**
 * The value this mode has in the shared selector space.
 *
 * Delegation and engine modes keep their wire value. Swarm topologies are
 * namespaced (`swarm:<topology>`) so they can share one selector with the
 * delegation modes without `auto` becoming ambiguous.
 */
export function subagentModeValue(id: ChatModeId): string | null {
  const mode = chatModeById(id);
  if (!mode) return null;
  return mode.group === "swarm" ? `${SWARM_VALUE_PREFIX}${mode.value}` : mode.value;
}

/**
 * The mode a shared selector value names, or `null` for a value this build does
 * not declare (a persisted mode from a newer Gateway, for example).
 */
export function chatModeFromSubagentValue(value: string): ChatModeId | null {
  if (value.startsWith(SWARM_VALUE_PREFIX)) {
    const topology = value.slice(SWARM_VALUE_PREFIX.length);
    return CHAT_MODES.find((mode) => mode.group === "swarm" && mode.value === topology)?.id ?? null;
  }
  return CHAT_MODES.find((mode) => mode.group !== "swarm" && mode.value === value)?.id ?? null;
}
