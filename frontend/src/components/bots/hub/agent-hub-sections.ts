/**
 * Information architecture for the Agent Hub (`/bots/:name`).
 *
 * The flat survey was one long column of every read the Gateway answers about
 * a bot. Nothing was wrong with the reads; the page had no hierarchy, so an
 * operator could not tell a status from an audit log. This module is the one
 * place that decides *where* each section lives:
 *
 *   - `HUB_TABS` is the tab order, and the only list the tab strip renders.
 *   - `SECTION_TITLES` names every section exactly once, so a title cannot
 *     drift between the tab that renders it and the retention test that pins
 *     it. `SECTION_TABS` maps each title to its tab.
 *   - `buildAgentSummary` turns already-read values into the summary strip.
 *     It never invents one: an unreported value is the string "not reported",
 *     never `0`, and a timestamp keeps its raw ISO string as the tooltip.
 *
 * Pure data and pure functions only - no JSX - so the mapping stays readable
 * as a table and testable without mounting React.
 */

export type HubTabId =
  | "overview"
  | "chats"
  | "work"
  | "organization"
  | "access"
  | "memory"
  | "skills"
  | "learning"
  | "settings";

export interface HubTab {
  id: HubTabId;
  label: string;
}

/** The nine tabs, in the order they render (plan 4.1). */
export const HUB_TABS: readonly HubTab[] = [
  { id: "overview", label: "Overview" },
  { id: "chats", label: "Chats" },
  { id: "work", label: "Work" },
  { id: "organization", label: "Organization" },
  { id: "access", label: "Access" },
  { id: "memory", label: "Memory" },
  { id: "skills", label: "Skills" },
  { id: "learning", label: "Learning" },
  { id: "settings", label: "Settings" },
];

/**
 * Every section title on the page, exactly once.
 *
 * These strings are the retention contract: the redesign may move a section
 * between tabs, but the section itself must still exist under this name.
 */
export const SECTION_TITLES = {
  // Overview
  workingNow: "Working now",
  liveness: "Liveness",
  performance: "Performance",
  identity: "Identity",
  soul: "Soul",
  ownership: "Ownership",
  modelConfigSummary: "Model config summary",
  screenSummary: "Screen summary",
  evolutionSummary: "Evolution summary",
  // Chats
  chatHistory: "Chat history",
  // Work
  routines: "Routines",
  directMessages: "Direct messages",
  boardTasks: "Board tasks",
  // Organization
  organizationPosition: "Organization position",
  companyEmployment: "Company employment",
  projects: "Projects",
  groupsSubgroups: "Groups & subgroups",
  fleetContext: "Fleet context",
  organizationEvents: "Organization events",
  swarms: "Swarms",
  // Access
  capabilities: "Capabilities",
  mcpGrants: "MCP grants",
  providerKey: "Provider key",
  sandboxPolicy: "Sandbox policy",
  channels: "Channels",
  // Memory
  memoryScope: "Memory scope",
  memoryFacts: "Latest facts",
  memoryItems: "Memory items",
  memoryRecall: "Recall search",
  memoryClear: "Clear memory",
  // Skills
  skillsToolsets: "Skills & toolsets",
  skillCatalog: "Selected skills",
  authoredSkills: "Authored skills",
  skillPending: "Pending skill proposals",
  // Learning
  evolution: "Evolution",
  learningLedger: "Learning ledger",
  learningProposals: "Learning proposals",
  learningRevisions: "Learning revisions",
  learningTimeline: "Learning timeline",
  // Settings
  lockedFields: "Locked fields",
  subagentPreset: "Subagent preset",
} as const;

export type HubSectionKey = keyof typeof SECTION_TITLES;

/** Which tab owns each section. Every section has exactly one home. */
export const SECTION_TABS: Readonly<Record<HubSectionKey, HubTabId>> = {
  workingNow: "overview",
  liveness: "overview",
  performance: "overview",
  identity: "overview",
  soul: "overview",
  ownership: "overview",
  modelConfigSummary: "overview",
  screenSummary: "overview",
  evolutionSummary: "overview",
  chatHistory: "chats",
  routines: "work",
  directMessages: "work",
  boardTasks: "work",
  organizationPosition: "organization",
  companyEmployment: "organization",
  projects: "organization",
  groupsSubgroups: "organization",
  fleetContext: "organization",
  organizationEvents: "organization",
  swarms: "organization",
  capabilities: "access",
  mcpGrants: "access",
  providerKey: "access",
  sandboxPolicy: "access",
  channels: "access",
  memoryScope: "memory",
  memoryFacts: "memory",
  memoryItems: "memory",
  memoryRecall: "memory",
  memoryClear: "memory",
  skillsToolsets: "skills",
  skillCatalog: "skills",
  authoredSkills: "skills",
  skillPending: "skills",
  evolution: "learning",
  learningLedger: "learning",
  learningProposals: "learning",
  learningRevisions: "learning",
  learningTimeline: "learning",
  lockedFields: "settings",
  subagentPreset: "settings",
};

/** Stable id for a tab button; the panel points back at it. */
export function tabId(id: HubTabId): string {
  return `agent-hub-tab-${id}`;
}

/** Stable id for a tab panel; the tab button points at it. */
export function tabPanelId(id: HubTabId): string {
  return `agent-hub-panel-${id}`;
}

/**
 * The Gateway routes each tab renders, named so every panel says where its
 * data is from. One table, so a tab cannot drift from the reads it shows.
 */
export const TAB_SOURCES: Readonly<Record<HubTabId, string>> = {
  overview: "GET /api/bots/{name} · /performance · /working · /kill-switch",
  chats: "GET /api/bots/{name}/chat",
  work: "GET /api/bots/{name}/routines · /inbox · the fleet board (exact assignee match)",
  organization:
    "GET /api/bots/{name}/projects · /groups · /companies · /bots/organization-chart · /bots/health/overview · /bots/events?actor={name}",
  access:
    "GET/PUT /api/bots/{name}/capabilities · GET/PUT/DELETE /api/admin/bots/{bot_id}/provider-key · GET /channels + /channels/{channel}/bind-bot",
  memory: "GET/DELETE /api/bots/{name}/memory · POST /memory/cognitive/recall (this bot's scope)",
  skills: "GET /api/bots/{name} · GET /api/bots/{name}/skills",
  learning:
    "GET /api/bots/{name}/profile/proposals · /profile/revisions · GET /api/bots/{bot_id}/learning/proposals · /timeline · /ledger",
  settings:
    "GET/PATCH /api/bots/{name} · /settings/* · /model-config · /screen · /logs · /subagent-preset · /presets",
};

/** One tile in the summary strip. */
export interface AgentSummaryItem {
  label: string;
  value: string;
  sub: string;
  /** Raw server value (usually an ISO timestamp) kept as the tooltip. */
  title?: string;
}

/**
 * The already-read values the summary strip may show.
 *
 * `null` means "this read did not report a value" for every field. There is no
 * `0` default: a zero in the strip must be a zero the server actually sent.
 */
export interface AgentSummaryInput {
  tasks: number | null;
  boardTotal: number | null;
  successRatePercent: number | null;
  performanceBasis: string | null;
  lastActive: string | null;
  unread: number | null;
}

/**
 * The route's own words for "nothing has run yet".
 *
 * The live route sends `no_runs`; older payloads said
 * `no recorded runs - unverified`. Either sentence means there is no run
 * history to compute a rate from, so a `0` beside it is arithmetic, not a
 * measured failure rate.
 */
function isNoRunsBasis(basis: string | null): boolean {
  if (!basis) return false;
  return /^no[ _](?:recorded[ _])?runs?\b/i.test(basis.trim());
}

const TIMESTAMP_FORMAT = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeStyle: "short",
});

/**
 * A timestamp a person can read, or `null` when none was reported.
 *
 * A value that is present but unparseable is returned verbatim rather than
 * discarded: the server said *something*, and hiding it would be worse than
 * showing the odd format.
 */
export function readableTimestamp(value: string | null | undefined): string | null {
  if (!value) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return TIMESTAMP_FORMAT.format(date);
}

/** Four tiles: tasks, success rate, last active, unread. */
export function buildAgentSummary(input: AgentSummaryInput): AgentSummaryItem[] {
  const lastActive = readableTimestamp(input.lastActive);
  const lastActiveItem: AgentSummaryItem = {
    label: "Last active",
    value: lastActive ?? "not reported",
    sub: lastActive ? "most recent recorded activity" : "no timestamp reported",
  };
  if (input.lastActive) lastActiveItem.title = input.lastActive;

  // A rate the server could not measure is "no runs yet", never `0%`: the
  // route answers `success_rate_percent: 0` when nothing has ever run, and a
  // 0% would read as a failing history the Gateway never reported. A real 0%
  // (runs exist, all failed) still renders as 0%.
  const noRuns = isNoRunsBasis(input.performanceBasis);
  const rateValue = noRuns
    ? "no runs yet"
    : input.successRatePercent === null
      ? "not measured"
      : `${input.successRatePercent}%`;
  return [
    {
      label: "Tasks",
      value: input.tasks === null ? "not reported" : String(input.tasks),
      sub: input.tasks === null ? "the board count was not reported" : "assigned to this bot",
      // The board's total is a different fact from this bot's share, so it
      // never sits under the assigned count as if it were that count's
      // remainder; it stays available on hover and in the Board tasks section.
      ...(input.tasks !== null && input.boardTotal !== null
        ? {
            title: `${input.boardTotal} task${input.boardTotal === 1 ? "" : "s"} on the board in total`,
          }
        : {}),
    },
    {
      label: "Success rate",
      value: rateValue,
      sub: noRuns
        ? "nothing has run, so there is no rate to fail"
        : (input.performanceBasis ??
          (input.successRatePercent === null ? "no measured value" : "measured runs")),
    },
    lastActiveItem,
    {
      label: "Unread",
      value: input.unread === null ? "not reported" : String(input.unread),
      sub: input.unread === null ? "no unread count reported" : "unread messages",
    },
  ];
}
