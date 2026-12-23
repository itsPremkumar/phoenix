import { roomMessageCount } from "./comm";
import { SEED_BLANK_TEMPLATE, SEED_PROJECT_TEMPLATES } from "./generated/project-templates";
import { get, pick, req, send } from "./http";
import { projectRooms } from "./project-hub";

export interface Project {
  id: string;
  name: string;
  instructions: string;
  presentation: Record<string, unknown>;
  status: string;
  company_id?: string | null;
  folder?: string | null;
  created_at: string;
  updated_at: string;
}

export interface ProjectAgentInput {
  name: string;
  role?: string | null;
}

export interface ProjectMember {
  project_id: string;
  bot_name: string;
  role_in_project: string;
  status: string;
  current_task_id: string | null;
  blocked_reason: string | null;
  joined_at: string;
  last_activity: string;
}

function toProject(p: Record<string, unknown>): Project {
  const id = p["id"] ?? p["project_id"];
  const name = p["name"];
  if (typeof id !== "string" || !id || typeof name !== "string") {
    throw new Error("The server returned an invalid project record.");
  }
  return {
    id,
    name,
    instructions: typeof p["instructions"] === "string" ? p["instructions"] : "",
    presentation:
      p["presentation"] && typeof p["presentation"] === "object"
        ? (p["presentation"] as Record<string, unknown>)
        : {},
    // An absent status is an absent status. `pick`'s fallback used to be
    // `"active"`, which made "the Gateway reported nothing" indistinguishable
    // from "the Gateway said active" at every surface that renders this field
    // — `projectStatusText` said so in its own docstring, and the in-chat
    // panel painted an emerald dot on it. The empty string is the honest
    // absence, and `projectStatusText` renders it as "status not reported".
    status: String(pick(p, ["status"], "")),
    company_id: typeof p["company_id"] === "string" && p["company_id"].trim() ? p["company_id"].trim() : null,
    folder: typeof p["folder"] === "string" && p["folder"].trim() ? p["folder"].trim() : null,
    created_at: String(pick(p, ["created_at"], "")),
    updated_at: String(pick(p, ["updated_at"], "")),
  };
}

/**
 * The directory a project owns, or null when it has none.
 *
 * A conversation is associated with a project through this folder: the
 * thread's `workspace` is the agent's filesystem jail, so it must stay a real
 * directory, and the project folder is the one project-owned directory that
 * is also a valid jail. Callers must not present a project without a folder as
 * owning a conversation.
 */
export function projectWorkspaceFolder(
  project: Pick<Project, "folder"> | null | undefined,
): string | null {
  const folder = project?.folder?.trim();
  return folder ? folder : null;
}

export async function listProjects(): Promise<Project[]> {
  const data = await get<unknown>("/projects");
  if (Array.isArray(data)) return data.map((project) => toProject(project as Record<string, unknown>));
  if (data && typeof data === "object") {
    // Three envelopes reach this function: the contract's `{projects}`, the
    // runtime's own `{data: [...]}`, and a bare array. Reading only the first two
    // made every page render "The server returned an unreadable project list"
    // against a runtime that had answered `{data: []}` successfully.
    const envelope = data as Record<string, unknown>;
    for (const key of ["projects", "data"] as const) {
      if (Array.isArray(envelope[key])) {
        return (envelope[key] as Array<Record<string, unknown>>).map(toProject);
      }
    }
  }
  throw new Error("The server returned an unreadable project list.");
}

export interface CreateProjectOptions {
  company_id?: string | null;
  folder?: string | null;
  constitution?: Record<string, unknown> | null;
  presentation?: Record<string, unknown> | null;
}

/**
 * Create a project.
 *
 * `instructions` is the project's one text field. The Gateway stores it in the
 * project's `description` column and serves it back as both `description` and
 * `instructions`, so a second `description` key in the same request would
 * silently override what the operator wrote here. There is deliberately no
 * option to send one.
 */
export async function createProject(
  name: string,
  instructions = "",
  agents: ProjectAgentInput[] = [],
  options?: CreateProjectOptions,
): Promise<Project> {
  const body: Record<string, unknown> = { name, instructions, agents };
  if (options?.company_id?.trim()) body["company_id"] = options.company_id.trim();
  if (options?.folder?.trim()) body["folder"] = options.folder.trim();
  if (options?.constitution) body["constitution"] = options.constitution;
  if (options?.presentation) body["presentation"] = options.presentation;
  const d = await send<Record<string, unknown>>("/projects", "POST", body);
  return toProject(d);
}

export async function updateProject(
  id: string,
  patch: {
    name?: string;
    instructions?: string;
    company_id?: string | null;
    folder?: string | null;
  },
): Promise<Project> {
  const d = await send<Record<string, unknown>>(`/projects/${encodeURIComponent(id)}`, "PATCH", patch);
  return toProject(d);
}

/**
 * Give a project the default workspace it was missing.
 *
 * A project owns its conversations through its folder (the thread's
 * `workspace`, which is also the agent's filesystem jail), so a folder-less
 * project is a dead end: the chat chip refuses it and no thread can be bound
 * (D-26/D-30). The server derives the folder from the configured
 * `[security] workspace_roots` (`<first root>/projects/<project id>`), creates
 * it and stores it - never a hardcoded absolute path. A project that already
 * has a folder keeps it, so this is safe to call before every bind.
 */
export async function ensureProjectFolder(id: string): Promise<Project> {
  const d = await send<Record<string, unknown>>(`/projects/${encodeURIComponent(id)}`, "PATCH", {
    use_default_folder: true,
  });
  return toProject(d);
}

export async function archiveProject(id: string): Promise<void> {
  await send(`/projects/${encodeURIComponent(id)}/archive`, "POST", {});
}

export async function restoreProject(id: string): Promise<void> {
  await send(`/projects/${encodeURIComponent(id)}/restore`, "POST", {});
}

export async function deleteProject(id: string): Promise<void> {
  await send(`/projects/${encodeURIComponent(id)}`, "DELETE");
}

export interface ProjectThread {
  thread_id: string;
  /**
   * Absent is a real state; the UI shows the raw id rather than inventing a
   * title. `string | null` is the shared truth: this client maps an absent
   * title to `"Untitled"`, the inspector keeps it `null`, and both are honest
   * about "the server sent no name".
   */
  display_name: string | null;
  /**
   * When the conversation was created / last touched, per the server row.
   *
   * `GET /projects/{id}/threads` returns both, and the narrow
   * `ProjectThreadResponse` model on the Gateway deliberately keeps them. This
   * type declared only `thread_id` + `display_name`, so the timestamps were
   * unreachable and a project's chat list could say nothing about which
   * conversation actually ran most recently - the first thing you want to know
   * when you open a project.
   *
   * `""` means the server sent no timestamp. That renders as unknown, never as
   * an epoch.
   */
  created_at: string;
  updated_at: string;
  /**
   * The bot bound to this conversation, or null when none is bound.
   *
   * Optional because not every reader of this row type maps it (the project
   * hub's own client keeps the shared type); `undefined` is "not mapped
   * here", never "no bot".
   */
  bot_name?: string | null;
  /**
   * Stored messages on the thread, or null/absent when the server did not
   * report a count. `0` is a real count and must not be read as unknown.
   */
  message_count?: number | null;
  /** Redacted server metadata; `null` when the server sent none. */
  metadata: Record<string, unknown> | null;
}

/** Server `limit` ceiling for GET /projects/{id}/threads. */
const PROJECT_THREAD_PAGE_SIZE = 500;

/**
 * Every conversation the project holds, following all offset pages.
 *
 * The route caps `limit` at 1000, so a project with more chats than one page
 * would silently lose the tail. A page that repeats the previous boundary means
 * the offset is not being honored; that is reported rather than looped on.
 */
export async function projectThreads(id: string): Promise<ProjectThread[]> {
  const all: ProjectThread[] = [];
  const seen = new Set<string>();
  let offset = 0;
  let previousBoundary = "";
  while (true) {
    const query = new URLSearchParams({
      limit: String(PROJECT_THREAD_PAGE_SIZE),
      offset: String(offset),
    });
    const data = await get<unknown>(`/projects/${encodeURIComponent(id)}/threads?${query.toString()}`);
    const list = Array.isArray(data)
      ? data
      : data && typeof data === "object"
        ? (["threads", "data"] as const)
            .map((key) => (data as Record<string, unknown>)[key])
            .find(Array.isArray)
        : undefined;
    if (!Array.isArray(list)) throw new Error("The server returned an unreadable project conversation list.");
    const mapped = list.map((thread) => {
      const record = thread as Record<string, unknown>;
      const threadId = String(pick(record, ["thread_id", "id"], ""));
      if (!threadId) throw new Error("The server returned a project conversation without an id.");
      return {
        thread_id: threadId,
        // An absent display name is a real state, not a fabricated id.
        display_name: String(pick(record, ["display_name", "title"], "Untitled")),
        created_at: String(pick(record, ["created_at"], "")),
        updated_at: String(pick(record, ["updated_at"], "")),
        // Absent is not "no bot" and not zero: only a server-sent value is
        // mapped, so a row from an older server stays honestly unknown.
        bot_name:
          typeof record["bot_name"] === "string" && record["bot_name"].trim()
            ? record["bot_name"].trim()
            : null,
        message_count:
          typeof record["message_count"] === "number" && Number.isFinite(record["message_count"])
            ? record["message_count"]
            : null,
        metadata:
          record["metadata"] && typeof record["metadata"] === "object" && !Array.isArray(record["metadata"])
            ? (record["metadata"] as Record<string, unknown>)
            : null,
      };
    });
    const boundaryFirst = mapped[0];
    const boundaryLast = mapped[mapped.length - 1];
    const boundary =
      boundaryFirst && boundaryLast ? `${boundaryFirst.thread_id}:${boundaryLast.thread_id}` : "";
    if (mapped.length === PROJECT_THREAD_PAGE_SIZE && boundary && boundary === previousBoundary) {
      throw new Error("Project conversation pagination did not advance; stopped to avoid an endless loop.");
    }
    previousBoundary = boundary;
    for (const thread of mapped) {
      if (seen.has(thread.thread_id)) continue;
      seen.add(thread.thread_id);
      all.push(thread);
    }
    if (mapped.length < PROJECT_THREAD_PAGE_SIZE) break;
    offset += mapped.length;
  }
  return all;
}

/**
 * The agent chip for one conversation row.
 *
 * A bound bot is named as stored; an unbound conversation is handled by the
 * operator/default agent, so it says so instead of rendering an empty chip.
 */
export function conversationAgentLabel(botName: string | null | undefined): string {
  const handle = botName?.trim();
  return handle ? handle : "operator";
}

/**
 * The message-count label for one conversation row.
 *
 * `null`/absent means the server reported no count - rendered as the honest
 * unknown, never as `0`, which is a measured empty conversation.
 */
export function conversationMessageCountLabel(
  count: number | null | undefined,
): string {
  if (count === null || count === undefined) return "count not reported";
  return `${count} message${count === 1 ? "" : "s"}`;
}

/**
 * Validate one presence row. A row without a bot name is unusable for
 * membership management, so it is rejected instead of rendered as an
 * unnamed member that the user could never remove.
 */
function toProjectMember(row: unknown, projectId: string): ProjectMember {
  if (!row || typeof row !== "object") {
    throw new Error("The server returned an invalid project team row.");
  }
  const record = row as Record<string, unknown>;
  const botName = record["bot_name"];
  if (typeof botName !== "string" || !botName.trim()) {
    throw new Error("The server returned a project team row without a bot name.");
  }
  return {
    project_id: typeof record["project_id"] === "string" && record["project_id"] ? record["project_id"] : projectId,
    bot_name: botName,
    role_in_project: String(pick(record, ["role_in_project", "role"], "worker")),
    // Render the server's own enum string; an unknown status stays unknown.
    status: String(pick(record, ["status"], "unknown")),
    current_task_id: typeof record["current_task_id"] === "string" && record["current_task_id"] ? record["current_task_id"] : null,
    blocked_reason: typeof record["blocked_reason"] === "string" && record["blocked_reason"] ? record["blocked_reason"] : null,
    joined_at: String(pick(record, ["joined_at"], "")),
    last_activity: String(pick(record, ["last_activity"], "")),
  };
}

export async function listProjectAgents(
  projectId: string,
  signal?: AbortSignal,
): Promise<ProjectMember[]> {
  const path = `/projects/${encodeURIComponent(projectId)}/presence`;
  const data = signal
    ? await req<{ members?: unknown }>(path, { signal })
    : await get<{ members?: unknown }>(path);
  if (!Array.isArray(data.members)) throw new Error("The server returned an unreadable project team.");
  return data.members.map((row) => toProjectMember(row, projectId));
}

/** Re-read the confirmed roster; used to verify a membership mutation. */
export async function confirmProjectAgents(
  projectId: string,
  expected: string[],
  present: boolean,
): Promise<ProjectMember[]> {
  const members = await listProjectAgents(projectId);
  const roster = new Set(members.map((member) => member.bot_name));
  const missing = expected.filter((name) => (roster.has(name) !== present));
  if (missing.length > 0) {
    throw new Error(
      present
        ? `The server did not confirm ${missing.join(", ")} in this project's team.`
        : `The server still lists ${missing.join(", ")} in this project's team.`,
    );
  }
  return members;
}

export async function attachProjectAgents(
  projectId: string,
  agents: ProjectAgentInput[],
  role = "worker",
): Promise<unknown> {
  return send(`/projects/${encodeURIComponent(projectId)}/agents`, "POST", { agents, role });
}

export async function detachProjectAgent(projectId: string, botName: string): Promise<unknown> {
  return send(`/projects/${encodeURIComponent(projectId)}/agents/${encodeURIComponent(botName)}`, "DELETE");
}

/**
 * One project a bot is staffed to, from `GET /api/bots/{name}/projects`.
 *
 * The Gateway answers this from the project crew rows - the same membership
 * table `GET /projects/{id}/presence` reads - so it is an authoritative
 * membership answer for the whole workspace in ONE request, instead of one
 * presence read per project.
 */
export interface BotProjectMembership {
  id: string;
  name: string;
  role: string;
}

/**
 * Every project one bot belongs to.
 *
 * A project with no crew row for the bot is absent, which is a real answer
 * ("not a member"), not a failed read: failures reject with the server's own
 * reason instead of returning a short list.
 */
export async function listBotProjects(botName: string): Promise<BotProjectMembership[]> {
  const handle = botName.trim();
  if (!handle) throw new Error("A bot name is required to list its projects.");
  const data = await get<Record<string, unknown>>(`/bots/${encodeURIComponent(handle)}/projects`);
  const rows = data?.["projects"];
  if (!Array.isArray(rows)) {
    throw new Error("The server returned an unreadable project membership list.");
  }
  return rows.map((row) => {
    const record = row as Record<string, unknown>;
    const id = typeof record["id"] === "string" ? record["id"] : "";
    if (!id) throw new Error("The server returned a project membership without a project id.");
    return {
      id,
      name: typeof record["name"] === "string" && record["name"] ? record["name"] : id,
      role: typeof record["role"] === "string" ? record["role"] : "",
    };
  });
}

/**
 * The projects a bot's space may show.
 *
 * `memberProjectIds` is the set the membership read answered with, or `null`
 * when it has not answered. `null` is UNKNOWN, never "member of everything":
 * with a bot selected an unread membership yields no rows (the caller renders
 * the read's own state beside them), so a slow or failed request cannot make
 * the rail list every project as if the bot belonged to all of them. With no
 * bot selected the whole workspace is the correct scope.
 */
export function scopeProjectsToBot<T extends { id: string }>(
  projects: ReadonlyArray<T>,
  botName: string | null,
  memberProjectIds: ReadonlySet<string> | null,
): T[] {
  if (!botName) return [...projects];
  if (memberProjectIds === null) return [];
  return projects.filter((project) => memberProjectIds.has(project.id));
}

// ------------------------------------------------------------------ crew layer

/**
 * One agent's participation, as `ProjectCrewService` flattens it.
 *
 * `status` is the server's own enum string and is kept verbatim: a status this
 * build has never heard of must render as itself, not collapse to "active".
 */
export interface CrewMember {
  bot_name: string;
  role_in_project: string;
  status: string;
  /** Task the agent is on, or null when it has none / the server did not say. */
  current_task_id: string | null;
  /** Why the agent is stuck, or null when it is not blocked. */
  blocked_reason: string | null;
  last_activity: string;
}

/**
 * One lock the crew holds, as the crew route reports it.
 *
 * The route flattens each held lock to a display string, `"resource (by
 * holder)"`. Parsing it once here keeps every consumer from re-reading the
 * same string, and a structured row from another envelope is accepted too.
 */
export interface CrewLock {
  resource: string;
  holder: string | null;
}

function toCrewLock(value: unknown): CrewLock | null {
  if (typeof value === "string") {
    const text = value.trim();
    if (!text) return null;
    const match = /^(.*?)\s*\(by\s+(.+)\)$/.exec(text);
    if (!match) return { resource: text, holder: null };
    const resource = match[1] ?? "";
    const holder = match[2] ?? "";
    if (!resource) return { resource: text, holder: null };
    return { resource, holder: holder.trim() };
  }
  if (value && typeof value === "object") {
    const record = value as Record<string, unknown>;
    const resource =
      typeof record["resource"] === "string" && record["resource"]
        ? record["resource"]
        : typeof record["scope"] === "string"
          ? record["scope"]
          : "";
    if (!resource) return null;
    const holder =
      typeof record["holder"] === "string" && record["holder"]
        ? record["holder"]
        : typeof record["owner_bot"] === "string" && record["owner_bot"]
          ? record["owner_bot"]
          : null;
    return { resource, holder };
  }
  return null;
}

/**
 * The project's group room. `null` is a real state, not a failure: no room is
 * bound to the project yet (a crew of fewer than two agents never gets one).
 * The room service is the authority on which room a project owns; `getCrew`
 * joins its by-project read when the crew envelope does not carry the room.
 *
 * `message_count`/`parked` are nullable because the read-only inspector reads
 * the same row without defaulting: a missing count is unknown, not zero, and a
 * missing park flag is unknown, not "active". This client still supplies the
 * server defaults when it maps the row.
 */
export interface CrewRoom {
  name: string;
  mode: string;
  moderator: string | null;
  members: string[];
  message_count: number | null;
  /** True when the room kept its history but is not currently active. */
  parked: boolean | null;
}

/**
 * Per-project coordination policy (`project-config/collaboration.json`).
 *
 * Intentionally NOT merged with `project-inspector.CollaborationSettings`:
 * this client applies the server defaults (concrete values) because the
 * settings form binds them to controlled inputs, while the read-only
 * inspector keeps an absent field as `null`.
 */
export interface CollaborationSettings {
  orchestration_mode: string;
  moderator: string | null;
  max_concurrent_speakers: number;
  mention_policy: string;
  auto_handoff: boolean;
  conflict_policy: string;
  lock_policy: string;
  require_evidence: boolean;
  memory_budget_chars: number;
  transcript_digest_n: number;
  standup_interval_turns: number;
}

/** `CrewView` — members, room, settings, memory, locks, and events in one read. */
export interface CrewView {
  project_id: string;
  members: CrewMember[];
  room: CrewRoom | null;
  collaboration: CollaborationSettings;
  shared_memory: Record<string, unknown>;
  state: Record<string, unknown>;
  active_locks: CrewLock[];
  recent_events: Array<Record<string, unknown>>;
  updated_at: string;
}

/**
 * Enum sets mirrored from `alpha.projects.crew` for the settings form. They
 * drive the *choices* offered, never the value displayed: if the Gateway
 * reports a mode this build does not know, the form adds it as an option so a
 * newer server's setting is never silently rewritten to a known value.
 */
export const ORCHESTRATION_MODES = ["mention", "moderated", "quorum", "parallel", "round_robin"] as const;
export const MENTION_POLICIES = ["strict", "advisory"] as const;
export const CONFLICT_POLICIES = ["block", "vote", "moderator"] as const;
export const LOCK_POLICIES = ["advisory", "strict"] as const;

/**
 * Every key the server's `CollaborationConfig` accepts. A patch containing
 * anything else is rejected there with a 422, so callers filter against this
 * rather than discovering it from an error.
 */
export const COLLABORATION_KEYS = [
  "orchestration_mode",
  "moderator",
  "max_concurrent_speakers",
  "mention_policy",
  "auto_handoff",
  "conflict_policy",
  "lock_policy",
  "require_evidence",
  "memory_budget_chars",
  "transcript_digest_n",
  "standup_interval_turns",
] as const;

/** A partial settings patch; only the keys the user actually changed are sent. */
export type CollaborationPatch = Partial<CollaborationSettings>;

/**
 * Validate one crew member. A row without a bot name cannot be rendered, let
 * alone detached, so it is rejected instead of shown as an unnamed agent.
 */
function toCrewMember(row: unknown): CrewMember {
  if (!row || typeof row !== "object") {
    throw new Error("The server returned an invalid project crew member.");
  }
  const record = row as Record<string, unknown>;
  const botName = record["bot_name"] ?? record["agent"];
  if (typeof botName !== "string" || !botName.trim()) {
    throw new Error("The server returned a project crew member without a bot name.");
  }
  return {
    bot_name: botName,
    role_in_project: String(pick(record, ["role_in_project", "role"], "worker")),
    status: String(pick(record, ["status", "presence", "state"], "unknown")),
    current_task_id: typeof record["current_task_id"] === "string" && record["current_task_id"] ? record["current_task_id"] : null,
    blocked_reason: typeof record["blocked_reason"] === "string" && record["blocked_reason"] ? record["blocked_reason"] : null,
    last_activity: String(pick(record, ["last_activity", "joined_at"], "")),
  };
}

/**
 * The room is optional by design. A non-null, non-object `room` is a shape this
 * build cannot read, so it is reported rather than rendered as "no room" —
 * those are opposite claims (one says solo, the other says unreadable).
 */
function toCrewRoom(value: unknown): CrewRoom | null {
  if (value === null || value === undefined) return null;
  if (typeof value !== "object") {
    throw new Error("The server returned an unreadable project room.");
  }
  const record = value as Record<string, unknown>;
  return {
    name: String(pick(record, ["name"], "")),
    mode: String(pick(record, ["mode"], "unknown")),
    moderator: typeof record["moderator"] === "string" && record["moderator"] ? record["moderator"] : null,
    members: Array.isArray(record["members"]) ? record["members"].map((m) => String(m)) : [],
    message_count: typeof record["message_count"] === "number" ? record["message_count"] : 0,
    parked: record["parked"] === true,
  };
}

/**
 * Map the collaboration block.
 *
 * The fallbacks below mirror each field's default in the server's
 * `CollaborationConfig` dataclass and are only reached if a Gateway omits the
 * key entirely. `orchestration_mode` is not defaulted: the settings form keys
 * its options off it, so an absent mode is an unreadable envelope, not a
 * silently substituted "moderated".
 */
function toCollaboration(value: unknown): CollaborationSettings {
  if (!value || typeof value !== "object") {
    throw new Error("The server returned an unreadable collaboration settings block.");
  }
  const record = value as Record<string, unknown>;
  const mode = record["orchestration_mode"];
  if (typeof mode !== "string" || !mode) {
    throw new Error("The server returned collaboration settings without an orchestration mode.");
  }
  const int = (key: string, fallback: number): number =>
    typeof record[key] === "number" ? (record[key] as number) : fallback;
  return {
    orchestration_mode: mode,
    moderator: typeof record["moderator"] === "string" && record["moderator"] ? record["moderator"] : null,
    max_concurrent_speakers: int("max_concurrent_speakers", 3),
    mention_policy: String(pick(record, ["mention_policy"], "strict")),
    auto_handoff: record["auto_handoff"] !== false,
    conflict_policy: String(pick(record, ["conflict_policy"], "moderator")),
    lock_policy: String(pick(record, ["lock_policy"], "advisory")),
    require_evidence: record["require_evidence"] !== false,
    memory_budget_chars: int("memory_budget_chars", 6000),
    transcript_digest_n: int("transcript_digest_n", 40),
    standup_interval_turns: int("standup_interval_turns", 10),
  };
}

function toCrewView(value: unknown, fallbackProjectId?: string): CrewView {
  if (!value || typeof value !== "object") {
    throw new Error("The server returned an unreadable project crew.");
  }
  const record = value as Record<string, unknown>;
  const hasExplicitId = "project_id" in record;
  const projectId = hasExplicitId
    ? record["project_id"]
    : Array.isArray(record["data"])
      ? fallbackProjectId
      : undefined;
  if (typeof projectId !== "string" || !projectId) {
    throw new Error("The server returned a project crew without a project id.");
  }
  const rawMembers = Array.isArray(record["members"])
    ? record["members"]
    : Array.isArray(record["data"])
      ? record["data"]
      : Array.isArray(record["crew"])
        ? record["crew"]
        : null;
  if (!rawMembers) {
    throw new Error("The server returned a project crew without a member list.");
  }
  return {
    project_id: projectId,
    members: rawMembers.map(toCrewMember),
    room: toCrewRoom(record["room"]),
    collaboration: toCollaboration(record["collaboration"]),
    shared_memory:
      record["shared_memory"] && typeof record["shared_memory"] === "object"
        ? (record["shared_memory"] as Record<string, unknown>)
        : {},
    state: record["state"] && typeof record["state"] === "object" ? (record["state"] as Record<string, unknown>) : {},
    active_locks: Array.isArray(record["active_locks"])
      ? record["active_locks"]
          .map(toCrewLock)
          .filter((lock): lock is CrewLock => lock !== null)
      : [],
    recent_events: Array.isArray(record["recent_events"])
      ? (record["recent_events"] as Array<Record<string, unknown>>)
      : [],
    updated_at: String(pick(record, ["updated_at"], "")),
  };
}

/**
 * Fill the crew's room from the project's room list when the crew envelope
 * does not carry one.
 *
 * The crew route answers `room: null` unconditionally today: the execution API
 * cannot reach the group store, so it cannot say which room a project owns.
 * That null is documented as "no room", which would keep the crew panel saying
 * a two-agent project has none even after its room exists. The by-project room
 * read IS the server's answer, so it is joined here instead of re-implemented.
 *
 * A failed join leaves the crew's own answer untouched: the crew is still
 * readable, and the Messages tab reports the room read's failure separately.
 * A room the server did report is never re-read or overridden.
 */
async function withProjectRoom(view: CrewView): Promise<CrewView> {
  if (view.room) return view;
  try {
    const rooms = await projectRooms(view.project_id);
    const [first] = rooms.rooms;
    if (!first) return view;
    const row = rooms.rooms.find((room) => room.status === "active") ?? first;
    // A count the server will not report stays null (unknown), never a zero.
    const messageCount = await roomMessageCount(row.name).catch(() => null);
    return {
      ...view,
      room: {
        name: row.name,
        mode: row.mode,
        moderator: row.moderator,
        members: row.members,
        message_count: messageCount,
        // The group lifecycle word is the server's own: anything but active
        // is kept with its history, i.e. parked.
        parked: row.status !== "active",
      },
    };
  } catch {
    // The join is additive. The crew read already answered; hiding it behind a
    // failed room read would turn a partial answer into no answer at all.
    return view;
  }
}

/**
 * Read the whole crew in one request.
 *
 * The crew route is a read in this build and does not provision the group
 * room, so a project with two agents can answer `room: null` while its room
 * exists. `withProjectRoom` joins the room service's own by-project answer
 * (never a composed name) so the panel reflects the room that is really there.
 */
export async function getCrew(projectId: string): Promise<CrewView> {
  const data = await get<unknown>(`/projects/${encodeURIComponent(projectId)}/crew`);
  return withProjectRoom(toCrewView(data, projectId));
}

/** Does this body carry actual crew member rows? */
function hasCrewRows(record: Record<string, unknown>): boolean {
  return Array.isArray(record["members"]) || Array.isArray(record["data"]) || Array.isArray(record["crew"]);
}

/**
 * Apply a collaboration-settings patch. Returns the reconciled crew so the UI
 * renders what the server actually stored rather than the values it hoped for.
 *
 * The route acknowledges a successful save with
 * `{updated: true, crew: <count>, collaboration: <settings>}` (or without the
 * count when members were sent) instead of returning the crew, so that shape is
 * recognized and the crew is re-read. `crew` there is a number, not the member
 * list, and rendering it as one would be a fabricated roster.
 *
 * An empty patch is never sent: the route rejects it with a 422, and silently
 * shipping one would look like a successful save.
 */
export async function updateCollaboration(
  projectId: string,
  patch: CollaborationPatch,
): Promise<CrewView> {
  const clean = Object.fromEntries(
    Object.entries(patch).filter(([, value]) => value !== undefined),
  );
  if (Object.keys(clean).length === 0) {
    throw new Error("No collaboration settings were changed, so nothing was sent.");
  }
  const data = await send<unknown>(
    `/projects/${encodeURIComponent(projectId)}/collaboration`,
    "PATCH",
    clean,
  );
  const record =
    data && typeof data === "object" && !Array.isArray(data)
      ? (data as Record<string, unknown>)
      : null;
  if (record && record["updated"] === true && !hasCrewRows(record)) {
    // The acknowledged settings are the server's reconciled answer; the roster
    // itself only comes back from a read.
    const view = await getCrew(projectId);
    return record["collaboration"] === undefined
      ? view
      : { ...view, collaboration: toCollaboration(record["collaboration"]) };
  }
  return withProjectRoom(toCrewView(data));
}

/** One message inside the crew's shared transcript digest. */
export interface TranscriptMessage {
  from: string;
  intent: string;
  text: string;
  at: string;
}

/**
 * The crew's shared conversation, as the memory bridge folds it.
 *
 * This is a structured object, not a blob of prose: `messages` is the window
 * from `compacted_upto` onward, `summary` is what the earlier overflow was
 * compacted into, and `total` is the room's full message count. A crew that
 * has not talked reports `messages: []` — which is a real "nothing yet", not a
 * missing field.
 */
export interface TranscriptDigest {
  messages: TranscriptMessage[];
  /**
   * `null` is "the server did not report a count", never `0`. When mapping the
   * crew memory this client substitutes the message-window length and `0`;
   * the inspector keeps the honest `null`.
   */
  total: number | null;
  compacted_upto: number | null;
  summary: string | null;
}

export interface ProjectMemory {
  project_id: string;
  goal: string | null;
  phase: string | null;
  recent_decisions: Array<Record<string, unknown>>;
  active_locks: string[];
  constitution_hash: string;
  /** Last group messages, role-tagged — the crew's shared conversation. */
  transcript_digest: TranscriptDigest | null;
  /** Unresolved proposals/votes pulled out of the transcript. */
  open_questions: Array<Record<string, unknown>>;
  /** One line per agent: its most recent contribution. */
  member_briefs: Record<string, string>;
  /** Unanswered @mentions per agent — the per-agent work queue. */
  pending_mentions: Record<string, Array<Record<string, unknown>>>;
  updated_at: string;
}

/**
 * Level-2 shared memory as an agent sees it, for the crew inspector.
 *
 * Every field is optional in practice: `get_project_memory` merges the event
 * fold, the decision log, locks, the constitution, and the transcript bridge,
 * and a project that has never run may legitimately have none of them. Absent
 * values map to null / empty rather than being invented.
 */
export async function getProjectMemory(projectId: string): Promise<ProjectMemory> {
  const data = await get<unknown>(`/projects/${encodeURIComponent(projectId)}/memory`);
  if (!data || typeof data !== "object") {
    throw new Error("The server returned an unreadable project memory block.");
  }
  const record = data as Record<string, unknown>;
  // The route always echoes the project it read, so its absence means this is
  // not the memory envelope — an unreadable answer, not "nothing shared yet".
  if (typeof record["project_id"] !== "string" || !record["project_id"]) {
    throw new Error("The server returned a project memory block without a project id.");
  }
  const text = (key: string): string | null =>
    typeof record[key] === "string" && record[key] ? (record[key] as string) : null;

  // The digest is an object, not a string. Anything else is a shape this build
  // cannot read, so it stays null rather than being stringified into a lie.
  const digest = (): TranscriptDigest | null => {
    const value = record["transcript_digest"];
    if (!value || typeof value !== "object") return null;
    const block = value as Record<string, unknown>;
    const messages: TranscriptMessage[] = [];
    if (Array.isArray(block["messages"])) {
      for (const entry of block["messages"]) {
        if (!entry || typeof entry !== "object") continue;
        const row = entry as Record<string, unknown>;
        messages.push({
          from: String(pick(row, ["from"], "unknown")),
          intent: String(pick(row, ["intent"], "unknown")),
          text: String(pick(row, ["text"], "")),
          at: String(pick(row, ["at"], "")),
        });
      }
    }
    return {
      messages,
      total: typeof block["total"] === "number" ? block["total"] : messages.length,
      compacted_upto: typeof block["compacted_upto"] === "number" ? block["compacted_upto"] : 0,
      summary: typeof block["summary"] === "string" && block["summary"] ? block["summary"] : null,
    };
  };
  const briefs: Record<string, string> = {};
  if (record["member_briefs"] && typeof record["member_briefs"] === "object") {
    for (const [bot, brief] of Object.entries(record["member_briefs"] as Record<string, unknown>)) {
      if (typeof brief === "string") briefs[bot] = brief;
    }
  }
  const pending: Record<string, Array<Record<string, unknown>>> = {};
  if (record["pending_mentions"] && typeof record["pending_mentions"] === "object") {
    for (const [bot, items] of Object.entries(record["pending_mentions"] as Record<string, unknown>)) {
      if (Array.isArray(items)) pending[bot] = items as Array<Record<string, unknown>>;
    }
  }
  return {
    project_id: String(pick(record, ["project_id"], projectId)),
    goal: text("goal"),
    phase: text("phase"),
    recent_decisions: Array.isArray(record["recent_decisions"])
      ? (record["recent_decisions"] as Array<Record<string, unknown>>)
      : [],
    active_locks: Array.isArray(record["active_locks"])
      ? (record["active_locks"] as string[]).filter((l): l is string => typeof l === "string")
      : [],
    // "none" is the server's explicit no-constitution marker, not a real hash.
    constitution_hash: String(pick(record, ["constitution_hash"], "")),
    transcript_digest: digest(),
    open_questions: Array.isArray(record["open_questions"])
      ? (record["open_questions"] as Array<Record<string, unknown>>)
      : [],
    member_briefs: briefs,
    pending_mentions: pending,
    updated_at: String(pick(record, ["updated_at"], "")),
  };
}

// ------------------------------------------------------------- quick-start

/**
 * A pre-filled starting point: instructions to write once, plus the agent
 * *roles* a crew of this shape needs.
 *
 * Roles are intentions, not names. Bots are runtime data in the roster, never
 * configuration, so a template cannot promise that a bot called "reviewer"
 * exists — the picker maps each role onto whatever bots the Gateway reports and
 * lets the user change the mapping before anything is created.
 */
export interface ProjectTemplate {
  id: string;
  name: string;
  summary: string;
  instructions: string;
  roles: string[];
  collaboration: CollaborationPatch;
}

/**
 * Quick-start templates are configuration, not runtime bot data: the initial
 * list is generated from `seed/templates/project-templates.json` into
 * `./generated/project-templates`, so the bundle ships a usable default while
 * the names/roles still live in one seed config file. The runtime/DB may
 * override the list later via `setProjectTemplates`; until then these generated
 * defaults are what the picker shows.
 */
function fromSeed(template: (typeof SEED_PROJECT_TEMPLATES)[number]): ProjectTemplate {
  return {
    ...template,
    roles: [...template.roles],
    collaboration: { ...template.collaboration },
  };
}

export let PROJECT_TEMPLATES: ProjectTemplate[] = SEED_PROJECT_TEMPLATES.map(fromSeed);

/** Replace the picker's templates with runtime data (e.g. a server/DB response). */
export function setProjectTemplates(templates: ProjectTemplate[]): void {
  // Runtime/DB templates are untrusted data. Normalize the fields the picker
  // dereferences unconditionally, otherwise a partial record crashes the view
  // with "Cannot read properties of undefined (reading 'roles')".
  PROJECT_TEMPLATES = Array.isArray(templates)
    ? templates.map((template) => ({
        ...template,
        roles: Array.isArray(template?.roles) ? template.roles : [],
        collaboration: template?.collaboration ?? ({} as ProjectTemplate["collaboration"]),
      }))
    : SEED_PROJECT_TEMPLATES.map(fromSeed);
}

/**
 * Look a template up by id. An unknown id yields the blank template, never a
 * crash — even if a runtime override arrived without a blank entry.
 */
export function getProjectTemplate(id: string): ProjectTemplate {
  return (
    PROJECT_TEMPLATES.find((template) => template.id === id) ??
    PROJECT_TEMPLATES.find((template) => template.id === SEED_BLANK_TEMPLATE.id) ??
    fromSeed(SEED_BLANK_TEMPLATE)
  );
}
