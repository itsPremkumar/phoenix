/**
 * The project hub's own reads: the rooms a project owns, the company it sits
 * under, the skills its crew carries and the board rows that belong to it.
 *
 * Every one of these is a **join over reads that already exist**. The Gateway
 * has no "project hub" endpoint and this module deliberately does not invent
 * one: a hub assembled from a second projection would drift from the very
 * surfaces it claims to summarise, so each panel names its own source read.
 *
 * Three shapes are load-bearing across all of them:
 *
 * - **A failed read is never an empty answer.** Every loader that can fail
 *   returns the reason (or names the rows it could not read) beside the data
 *   it did get, because "no rooms" and "the room service did not answer" look
 *   identical once you drop the failure.
 * - **Counts travel with their basis.** `count` is `null` when it was not
 *   reported, never `0`.
 * - **A join claims only what it matched.** A board card with no `projectId`
 *   is not this project's work, and a skill is attributed to the agent that
 *   actually carries it.
 */

import { text } from "./api-envelope";
import { fetchBot } from "./bots";
import { createRoom, getRoom } from "./comm";
import { getCompany, listCompanies, type ProjectLink } from "./company";
import { DUMMY_URL_ORIGIN } from "./dummy-url";
import { fetchGroupProjectLink, linkGroupProject } from "./groups-profile";
import { errMsg, get } from "./http";
import { listKanbanTasks, listPluginKanbanCards } from "./kanban";
import {
  type Card,
  COLUMNS,
  hydrateKanbanCards,
  loadCards,
  mergeServerCards,
} from "./kanban-board";

// ---------------------------------------------------------------- rooms

/** One room bound to a project: the crew channel, or a subgroup of it. */
export interface ProjectRoomRef {
  name: string;
  /** The server's own lifecycle string; `unknown` when it reported none. */
  status: string;
  memberCount: number;
  /** Member handles the server listed, in its order. */
  members: string[];
  /** The room's own mode word; `unknown` when the server sent none. */
  mode: string;
  /** The server's moderator, or `null` when it named none. */
  moderator: string | null;
}

export interface ProjectRoomsView {
  /**
   * Every room the group service has bound to this project.
   *
   * `null` only where the Gateway did not report a count at all — it is never
   * derived from `rooms.length`, which would make an unreadable list claim
   * "zero rooms" instead of "not reported".
   */
  count: number | null;
  rooms: ProjectRoomRef[];
}

/**
 * Read every message room bound to one project.
 *
 * `GET /groups/by-project/{project_id}` is the server's own answer to "which
 * rooms does this project own" — the crew channel once one exists (created on
 * demand by `ensureProjectRoom`), and any subgroup created with this project
 * id. Nothing here synthesises the room name: a project whose room was
 * renamed or parked still resolves.
 */
export async function projectRooms(projectId: string): Promise<ProjectRoomsView> {
  const body = await get<Record<string, unknown>>(
    `/groups/by-project/${encodeURIComponent(projectId)}`,
  );
  const rows = Array.isArray(body?.["rooms"]) ? (body["rooms"] as unknown[]) : null;
  if (!rows) throw new Error("The server returned an unreadable room list for this project.");
  return {
    rooms: rows.map((row) => {
      const rec = (row ?? {}) as Record<string, unknown>;
      const members = Array.isArray(rec["members"])
        ? rec["members"].map((member) => String(member))
        : [];
      return {
        name: text(rec["name"]),
        status: text(rec["status"], "unknown"),
        memberCount: members.length,
        members,
        mode: typeof rec["mode"] === "string" && rec["mode"].trim() ? rec["mode"] : "unknown",
        moderator:
          typeof rec["moderator"] === "string" && rec["moderator"].trim() ? rec["moderator"] : null,
      };
    }),
    // A count the Gateway skipped is `null`, not a zero read off the array.
    count:
      typeof body["count"] === "number" && Number.isFinite(body["count"]) ? body["count"] : null,
  };
}

/**
 * The name a project room is created under when a project has none.
 *
 * Deterministic on purpose: two clients ensuring the same project at once
 * collide on this name instead of minting two rooms under different ones. It
 * is only a creation key — every later read finds the room through its
 * project link, so a rename does not break the lookup.
 */
export function projectRoomName(projectId: string): string {
  return `project-${projectId}`;
}

/** What the Room action should do for one project, from what was already read. */
export type ProjectRoomPlan =
  | { action: "reuse"; room: ProjectRoomRef }
  | { action: "create"; name: string }
  | { action: "refuse"; reason: string };

/**
 * Decide create vs reuse vs refuse for a project's room. Pure: it never calls.
 *
 * - `reuse`  a room is already bound to the project; open THAT one (the first
 *            active room, else the first), never mint a second.
 * - `create` no room is bound, the crew is readable and has at least two
 *            agents: create under one deterministic name.
 * - `refuse` nothing can be created honestly: the room list is unreadable,
 *            the crew is unknown, or the crew is too small.
 *
 * `rooms: null` means "the read failed", not "no rooms"; `crewCount: null`
 * means "the roster was not read", not "zero agents". Both refuse, so a
 * broken read can never be painted as a deliberate solo project.
 */
export function planProjectRoom(input: {
  projectId: string;
  rooms: ProjectRoomRef[] | null;
  crewCount: number | null;
}): ProjectRoomPlan {
  if (input.rooms === null) {
    return {
      action: "refuse",
      reason: "This project's rooms could not be read, so no room is opened.",
    };
  }
  const [first] = input.rooms;
  if (first) {
    const active = input.rooms.find((row) => row.status === "active");
    return { action: "reuse", room: active ?? first };
  }
  if (input.crewCount === null) {
    return {
      action: "refuse",
      reason: "This project's crew could not be read, so a room cannot be created yet.",
    };
  }
  if (input.crewCount < 2) {
    return {
      action: "refuse",
      reason: `A shared room opens once this project has 2 agents. It has ${input.crewCount}.`,
    };
  }
  return { action: "create", name: projectRoomName(input.projectId) };
}

/** The room a project now has, and whether this call is what gave it one. */
export interface ProjectRoomEnsure {
  room: ProjectRoomRef;
  /** True when this call's create succeeded; joining a pre-existing room is false. */
  created: boolean;
}

/**
 * Make sure one project has a room, without ever minting a second.
 *
 * Reads the project's room list first (or takes one already read) and only
 * creates when the planner says so. The deterministic name makes the create
 * idempotent across clients: the loser of a race re-reads and joins the
 * winner's room. A room that exists under that name but is linked to a
 * DIFFERENT project is refused, never taken over.
 */
export async function ensureProjectRoom(input: {
  projectId: string;
  /** Crew handles, from the project's presence roster. */
  crew: string[];
  /** A room list already read by the caller, to avoid a second read. */
  rooms?: ProjectRoomsView;
  /** The project's display name, for the created room's description. */
  projectName?: string;
}): Promise<ProjectRoomEnsure> {
  const initial = input.rooms ?? (await projectRooms(input.projectId));
  const plan = planProjectRoom({
    projectId: input.projectId,
    rooms: initial.rooms,
    crewCount: input.crew.length,
  });
  if (plan.action === "refuse") throw new Error(plan.reason);
  if (plan.action === "reuse") return { room: plan.room, created: false };

  const crew = [...new Set(input.crew)];
  let created = false;
  let createError: unknown = null;
  try {
    await createRoom(plan.name, crew, {
      project_id: input.projectId,
      description: input.projectName
        ? `Shared project room for ${input.projectName}.`
        : "Shared project room.",
    });
    created = true;
  } catch (error) {
    // A name collision is the expected outcome of a second ensure, not a
    // failure. The store answers it with more than one status (the index
    // violation is a 500 today, not a 409), so the status is not trusted:
    // the deferred error is re-raised below only if no room turns up.
    createError = error;
  }

  const after = await projectRooms(input.projectId);
  const [first] = after.rooms;
  if (first) {
    const active = after.rooms.find((row) => row.status === "active");
    return { room: active ?? first, created };
  }

  // No room is bound to the project. The deterministic name may still exist:
  // a concurrent ensure that has not linked it yet, or a create the store
  // rejected as a duplicate. Probe it before giving up, and join it only when
  // it is unlinked or already ours.
  const named = await getRoom(plan.name).catch(() => null);
  if (named) {
    const existing = await fetchGroupProjectLink(plan.name);
    if (existing && existing.project_id !== input.projectId) {
      throw new Error(
        `A room named ${plan.name} already belongs to another project (${existing.project_id}); it was not taken over.`,
      );
    }
    await linkGroupProject(plan.name, { project_id: input.projectId });
    const linked = await projectRooms(input.projectId);
    const [room] = linked.rooms;
    if (!room) throw new Error("The room exists but the server does not list it for this project.");
    return { room, created };
  }

  if (createError) throw createError;
  throw new Error("The room was created but the server does not list it for this project.");
}

// ---------------------------------------------------------------- company

/** The company a project sits under, from the company's own portfolio row. */
export interface ProjectCompanyRef {
  company_id: string;
  name: string;
}

/** Companies scanned per attribution read. A scan is a fan-out of one read per company. */
const MAX_COMPANIES_SCANNED = 25;

/**
 * Index company links by project id.
 *
 * The link is stored on the company (`Company.projects[]`) and the project row
 * carries no `company_id`, so attribution is this reverse lookup and nothing
 * else. Companies the Gateway would not let us read are named rather than
 * dropped: an unreadable company is exactly the case where "this project is in
 * no company" would be a lie.
 */
export async function projectCompanyIndex(): Promise<{
  byProject: Map<string, ProjectCompanyRef[]>;
  /** Company ids whose own read failed — the attribution is partial, not clean. */
  unreadable: string[];
}> {
  const companies = await listCompanies();
  const scanned = companies.slice(0, MAX_COMPANIES_SCANNED);
  const settled = await Promise.allSettled(scanned.map((c) => getCompany(c.company_id)));
  const byProject = new Map<string, ProjectCompanyRef[]>();
  const unreadable: string[] = [];
  settled.forEach((result, index) => {
    const company = scanned[index];
    if (!company) return;
    if (result.status === "rejected") {
      unreadable.push(company.company_id);
      return;
    }
    const links: ProjectLink[] = Array.isArray(result.value.company?.projects)
      ? result.value.company.projects
      : [];
    for (const link of links) {
      if (!link?.project_id) continue;
      const list = byProject.get(link.project_id) ?? [];
      list.push({ company_id: company.company_id, name: company.name });
      byProject.set(link.project_id, list);
    }
  });
  return { byProject, unreadable };
}

// ---------------------------------------------------------------- skills

/** One skill and the agents that actually carry it. */
export interface ProjectSkill {
  skill: string;
  agents: string[];
}

/**
 * Union the crew's skills, keeping who carries each.
 *
 * There is no project-scoped skill registry on the Gateway — a skill belongs to
 * an agent — so a project's skills are exactly the skills of the agents on it,
 * and the union keeps provenance so the panel can say *which* agent brings it
 * rather than implying the project owns it.
 */
export function unionProjectSkills(
  profiles: Array<{ name: string; skills: string[] }>,
): ProjectSkill[] {
  const bySkill = new Map<string, string[]>();
  for (const profile of profiles) {
    for (const raw of profile.skills) {
      const skill = typeof raw === "string" ? raw.trim() : "";
      if (!skill) continue;
      const agents = bySkill.get(skill) ?? [];
      if (!agents.includes(profile.name)) agents.push(profile.name);
      bySkill.set(skill, agents);
    }
  }
  return [...bySkill.entries()]
    .map(([skill, agents]) => ({ skill, agents }))
    .sort((a, b) => a.skill.localeCompare(b.skill));
}

/**
 * The skills held by this project's crew, read from each agent's own profile.
 *
 * One agent's profile failing must not silently shrink the union — that is how
 * "every skill is gone" gets painted from a single bad read — so the failures
 * travel back by name beside the skills that did resolve.
 */
export async function projectSkillUnion(botNames: string[]): Promise<{
  skills: ProjectSkill[];
  /** Agents whose profile could not be read; their skills are NOT counted as absent. */
  unreadable: string[];
}> {
  const settled = await Promise.allSettled(botNames.map((name) => fetchBot(name)));
  const readable: Array<{ name: string; skills: string[] }> = [];
  const unreadable: string[] = [];
  settled.forEach((result, index) => {
    // `fetchBot` resolves to `null` for a name the registry does not know, and
    // a rejection is a failed read — both are "this agent's skills are not
    // known", and neither may be rendered as "this agent has none".
    const bot = result.status === "fulfilled" ? result.value : null;
    if (!bot) {
      const name = botNames[index];
      if (name !== undefined) unreadable.push(name);
      return;
    }
    readable.push({ name: bot.name, skills: Array.isArray(bot.skills) ? bot.skills : [] });
  });
  return { skills: unionProjectSkills(readable), unreadable };
}

// ---------------------------------------------------------------- board

/** The board rows that belong to ONE project. Pure: no read, no claim beyond the id. */
export function projectBoardCards(cards: Card[], projectId: string): Card[] {
  return cards.filter((card) => (card.projectId || "") === projectId);
}

/** Columns of a card list, in board order, with the empty ones kept visible. */
export function boardColumns(
  cards: Card[],
): Array<{ id: string; label: string; hint: string; cards: Card[] }> {
  return COLUMNS.map((column) => ({
    ...column,
    cards: cards.filter((card) => card.status === column.id),
  }));
}

/**
 * One project's board: the local board merged with the server company board,
 * then narrowed to this project.
 *
 * A failed server read is reported, never absorbed — the Kanban view already
 * refuses to degrade to local-only cards without saying so, and a project hub
 * that quietly dropped the server half would make "this project has no cards"
 * indistinguishable from "the company board did not answer".
 */
export async function loadProjectBoard(projectId: string): Promise<{
  cards: Card[];
  /** The server board's own failure message, or `null` when it answered. */
  serverBoardError: string | null;
}> {
  const local = typeof hydrateKanbanCards === "function" ? await hydrateKanbanCards() : loadCards();
  try {
    // The fleet board carries every company card; the project's own board
    // carries cards created while the Board was scoped to this project. Both
    // are reads of the same Kanban store, and a card row belongs to exactly
    // one board, so the id de-duplication can only drop a re-read, never a
    // distinct card.
    const [fleet, projectBoard] = await Promise.all([
      listKanbanTasks(),
      listPluginKanbanCards(`project:${projectId}`),
    ]);
    const seen = new Set<string>();
    const server = [...projectBoard, ...fleet].filter((row) => {
      if (seen.has(row.id)) return false;
      seen.add(row.id);
      return true;
    });
    const merged = mergeServerCards(local, server);
    return { cards: projectBoardCards(merged, projectId), serverBoardError: null };
  } catch (err) {
    return {
      cards: projectBoardCards(local, projectId),
      serverBoardError: err instanceof Error ? err.message : errMsg(err),
    };
  }
}

// ------------------------------------------------------- inline project panels

/**
 * The deep-read panels of one project page, in reading order.
 *
 * One list feeds the panel headings, the jump row and the `?panel=` deep link,
 * so a section cannot exist in the UI but be unreachable from a URL (or the
 * reverse). `label` is the operator-facing name; `id` is the URL token.
 */
export const PROJECT_PANELS = [
  { id: "overview", label: "Overview" },
  { id: "crew", label: "Crew & room" },
  { id: "board", label: "Board" },
  { id: "conversations", label: "Conversations" },
  { id: "memory", label: "Memory & context" },
  { id: "governance", label: "Governance" },
  { id: "activity", label: "Activity" },
  { id: "operations", label: "Work & cost" },
  { id: "autonomy", label: "Autonomy" },
] as const;

export type ProjectPanel = (typeof PROJECT_PANELS)[number]["id"];

/** A tab in the project inspector. Each is one cluster of related reads. */
export type InspectorTab = ProjectPanel;

/** The query parameter that names an expanded project panel. */
export const PROJECT_PANEL_PARAM = "panel";

/** A panel token from a URL, or null when it names no known panel. */
export function parseProjectPanel(value: string | null | undefined): ProjectPanel | null {
  if (!value) return null;
  return PROJECT_PANELS.find((panel) => panel.id === value)?.id ?? null;
}

/**
 * `href` with the project panel set, or removed when `panel` is null.
 *
 * Everything else in the URL is preserved: the panel rides beside `?view=`
 * and `?project=` and must never drop them.
 */
export function projectPanelUrl(href: string, panel: ProjectPanel | null): string {
  const url = new URL(href, DUMMY_URL_ORIGIN);
  if (panel) url.searchParams.set(PROJECT_PANEL_PARAM, panel);
  else url.searchParams.delete(PROJECT_PANEL_PARAM);
  return `${url.pathname}${url.search}${url.hash}`;
}

/**
 * Whether the project page's inline section stack is expanded, and on which
 * panel.
 *
 * `projectId` is the project the stack belongs to, so only one project can be
 * expanded at a time; `panel` is kept while collapsed so re-opening returns to
 * the section the operator was reading.
 */
export interface ProjectPanelsState {
  projectId: string | null;
  panel: ProjectPanel;
}

export const PROJECT_PANELS_COLLAPSED: ProjectPanelsState = {
  projectId: null,
  panel: "overview",
};

/** The state a URL implies: a project AND a panel token open the stack. */
export function projectPanelsFromUrl(search: string): ProjectPanelsState {
  const params = new URLSearchParams(search);
  const projectId = params.get("project");
  const panel = parseProjectPanel(params.get(PROJECT_PANEL_PARAM));
  if (!projectId || !panel) return { ...PROJECT_PANELS_COLLAPSED };
  return { projectId, panel };
}

/** Toggle one project's stack; collapsing keeps the last panel for re-opening. */
export function toggleProjectPanels(
  state: ProjectPanelsState,
  projectId: string,
): ProjectPanelsState {
  if (state.projectId === projectId) return { ...state, projectId: null };
  return { projectId, panel: state.panel };
}

/** Select one panel, expanding its project's stack. */
export function selectProjectPanel(
  _state: ProjectPanelsState,
  projectId: string,
  panel: ProjectPanel,
): ProjectPanelsState {
  return { projectId, panel };
}

/**
 * Why the bot workspace rail can list fewer conversations than a project does.
 *
 * The rail is bot-scoped; the project page reads the project's own record.
 */
export const PROJECT_CONVERSATION_SCOPE_NOTE =
  "The bot workspace rail lists only the selected bot's conversations; this list covers the whole project.";
