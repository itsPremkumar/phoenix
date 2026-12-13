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

export type HubTabId = "overview" | "chats" | "work" | "organization" | "settings";

export interface HubTab {
  id: HubTabId;
  label: string;
}

/** The five tabs, in the order they render. */
export const HUB_TABS: readonly HubTab[] = [
  { id: "overview", label: "Overview" },
  { id: "chats", label: "Chats" },
  { id: "work", label: "Work" },
  { id: "organization", label: "Organization" },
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
  capabilities: "Capabilities",
  skillsToolsets: "Skills & toolsets",
  modelConfigSummary: "Model config summary",
  screenSummary: "Screen summary",
  evolutionSummary: "Evolution summary",
  organizationEvents: "Organization events",
  // Chats
  chatHistory: "Chat history",
  directMessages: "Direct messages",
  // Work
  routines: "Routines",
  boardTasks: "Board tasks",
  projects: "Projects",
  // Organization
  companyEmployment: "Company employment",
  organizationPosition: "Organization position",
  groupsSubgroups: "Groups & subgroups",
  fleetContext: "Fleet context",
  // Settings
  evolution: "Evolution",
} as const;

export type HubSectionKey = keyof typeof SECTION_TITLES;

/** Which tab owns each section. Every section has exactly one home. */
export const SECTION_TABS: Readonly<Record<HubSectionKey, HubTabId>> = {
  workingNow: "overview",
  liveness: "overview",
  performance: "overview",
  identity: "overview",
  soul: "overview",
  capabilities: "overview",
  skillsToolsets: "overview",
  modelConfigSummary: "overview",
  screenSummary: "overview",
  evolutionSummary: "overview",
  organizationEvents: "overview",
  chatHistory: "chats",
  directMessages: "chats",
  routines: "work",
  boardTasks: "work",
  projects: "work",
  companyEmployment: "organization",
  organizationPosition: "organization",
  groupsSubgroups: "organization",
  fleetContext: "organization",
  evolution: "settings",
};

/** Stable id for a tab button; the panel points back at it. */
export function tabId(id: HubTabId): string {
  return `agent-hub-tab-${id}`;
}

/** Stable id for a tab panel; the tab button points at it. */
export function tabPanelId(id: HubTabId): string {
  return `agent-hub-panel-${id}`;
}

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
  unreadSource: string | null;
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

  // A rate the server could not measure is "not measured", never `0%`:
  // `no_runs` means nothing has run yet, and a 0% would read as a failing
  // history the Gateway never reported.
  const noRuns = input.performanceBasis?.trim().toLowerCase() === "no_runs";
  return [
    {
      label: "Tasks",
      value: input.tasks === null ? "not reported" : String(input.tasks),
      sub:
        input.tasks === null
          ? "the board count was not reported"
          : input.boardTotal === null
            ? "assigned on the board"
            : `${input.boardTotal} on the board`,
    },
    {
      label: "Success rate",
      value:
        input.successRatePercent === null
          ? noRuns
            ? "no runs yet"
            : "not measured"
          : `${input.successRatePercent}%`,
      sub: noRuns
        ? "nothing has run, so there is no rate to fail"
        : (input.performanceBasis ?? (input.successRatePercent === null ? "no measured value" : "measured runs")),
    },
    lastActiveItem,
    {
      label: "Unread",
      value: input.unread === null ? "not reported" : String(input.unread),
      sub:
        input.unread === null
          ? "no unread count reported"
          : input.unreadSource
            ? `from ${input.unreadSource}`
            : "unread messages",
    },
  ];
}
