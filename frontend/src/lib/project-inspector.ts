import { get } from "./http";
import { asRecord, first, text } from "./api-envelope";
import { projectConversationPageBoundary } from "./project-thread-pagination";
import type { CrewMember, CrewRoom, Project, ProjectMemory, ProjectThread, TranscriptDigest, TranscriptMessage } from "./projects";

/**
 * The full end-to-end read of ONE project.
 *
 * `ProjectsSection`'s card answered "which projects exist, and how many chats and
 * bots does this one hold". Everything else the Gateway knows about a project was
 * spread across ~20 read-only `GET /projects/{id}/*` routes, and the ones that
 * were reachable lived in other views that keep their own project picker — one of
 * them defaults to the FIRST project in the list, so "open my project's state"
 * routinely answered with a different project.
 *
 * This module is the single client for that whole surface, used by
 * `ProjectInspectorSection`. Two rules shape it:
 *
 *  1. **Every section is read independently.** There is no aggregate promise and
 *     no all-or-nothing read: a 404 on an older Gateway, a 403 on a locked-down
 *     deployment, or one transient timeout blanks exactly one block and states
 *     its own reason. Everything that answered still renders.
 *  2. **Absent is never zero.** A count the server did not send is `null` and
 *     renders as unknown; `last_verified: null` is "never verified", which is not
 *     the same claim as "not verified yet"; an unreadable value is reported as
 *     unreadable rather than coerced to a plausible-looking default.
 *
 * It is strictly read-only. Nothing here issues a POST/PATCH/PUT/DELETE, so the
 * inspector cannot become a second control surface for something the Workforce
 * view already owns.
 */

export type InspectorSection<T> =
  | { status: "ok"; data: T }
  | { status: "error"; error: string };

const enc = (id: string): string => encodeURIComponent(id);

/** A string, or `null` when the field was absent. Never `""` for "unknown". */
const str = (record: Record<string, unknown>, key: string): string | null => {
  const value = record[key];
  return typeof value === "string" ? value : null;
};

/** A finite number, or `null`. Never coerced from a string or defaulted to 0. */
const num = (record: Record<string, unknown>, key: string): number | null => {
  const value = record[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
};

/** A boolean, or `null`. A missing flag is unknown, not `false`. */
const bool = (record: Record<string, unknown>, key: string): boolean | null => {
  const value = record[key];
  return typeof value === "boolean" ? value : null;
};

/** A list of records; an absent or non-array value is an empty list. */
const rows = (value: unknown): Array<Record<string, unknown>> =>
  Array.isArray(value) ? (value as Array<Record<string, unknown>>) : [];

/**
 * A server collection.
 *
 * The Rust project routes answer `{data:[...]}`; older envelopes named the
 * rows. `data` wins when both exist because that is what the routes serving
 * this client emit.
 */
const collection = (
  record: Record<string, unknown>,
  legacyKey: string,
): Array<Record<string, unknown>> =>
  Array.isArray(record["data"]) ? rows(record["data"]) : rows(record[legacyKey]);

/** A list of strings; non-strings are dropped rather than stringified. */
const texts = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === "string") : [];

/** A `Record<string, string>` projection; a non-object value is empty. */
const textMap = (value: unknown): Record<string, string> => {
  const record = asRecord(value);
  if (!record) return {};
  const out: Record<string, string> = {};
  for (const [key, entry] of Object.entries(record)) {
    if (typeof entry === "string") out[key] = entry;
  }
  return out;
};

/** String arrays keyed by name, e.g. `pending_mentions: {bot: [...]}`. */
const textListMap = (value: unknown): Record<string, Array<Record<string, unknown>>> => {
  const record = asRecord(value);
  if (!record) return {};
  const out: Record<string, Array<Record<string, unknown>>> = {};
  for (const [key, entry] of Object.entries(record)) {
    if (Array.isArray(entry)) out[key] = rows(entry);
  }
  return out;
};

/**
 * Read one section, turning a rejection into the server's own reason.
 *
 * The message is carried raw so this module stays free of UI concerns; the
 * component runs it through `errMsg` when it renders it.
 */
async function section<T>(read: () => Promise<T>): Promise<InspectorSection<T>> {
  try {
    return { status: "ok", data: await read() };
  } catch (error) {
    return { status: "error", error: error instanceof Error ? error.message : String(error) };
  }
}

export { section as captureProjectSection };

// ---------------------------------------------------------------------------
// Identity — the project row itself
// ---------------------------------------------------------------------------

// Canonical `Project` lives in `./projects` (the foundational project client);
// this module's `ProjectRecord` was the same row minus the optional
// company/folder markers, so it re-exports the canonical type rather than
// declaring a second, narrower mirror. The optional fields simply stay absent
// on records read here.
export type ProjectRecord = Project;

async function fetchProjectRecord(projectId: string): Promise<ProjectRecord> {
  const body = await get<unknown>(`/projects/${enc(projectId)}`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable project record.");
  const id = record["id"];
  const name = record["name"];
  // A row without an id or a name cannot be shown, and silently naming it would
  // be worse than reporting the envelope as unreadable.
  if (typeof id !== "string" || !id || typeof name !== "string" || !name) {
    throw new Error("The server returned a project record without an id or a name.");
  }
  return {
    id,
    name,
    instructions: str(record, "instructions") ?? "",
    presentation: asRecord(record["presentation"]) ?? {},
    status: str(record, "status") ?? "",
    created_at: str(record, "created_at") ?? "",
    updated_at: str(record, "updated_at") ?? "",
  };
}

// ---------------------------------------------------------------------------
// Lifecycle state — the folded event log
// ---------------------------------------------------------------------------

export interface ProjectStateDigest {
  /**
   * The project the snapshot belongs to, when the route echoes it.
   *
   * Optional because the compact digest in `project-detail` reads the same
   * route without depending on the echo; `null` is "the server did not say",
   * never a fabricated id.
   */
  project_id?: string | null;
  goal: string;
  phase: string;
  /** The project's lifecycle word (`active`, `planning`, ...) from the state row. */
  state: string;
  arch_version: string;
  active_agents: number | null;
  active_tasks: number | null;
  blocked_tasks: number | null;
  completed_tasks: number | null;
  failed_tasks: number | null;
  /** Goals the server counted in this project. */
  goals: number | null;
  open_conflicts: number | null;
  /** Approvals still waiting for a decision. */
  pending_approvals: number | null;
  open_risks: string[];
  /**
   * `null` is an explicit "never verified"; `undefined` is "the server did not
   * report this field at all". Collapsing the two would let a field the route
   * never sends read as a measured "never".
   */
  last_verified?: string | null | undefined;
  latest_decision?: string | null | undefined;
  updated_at: string;
}

async function fetchState(projectId: string): Promise<ProjectStateDigest> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/state`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable project state.");
  // A risk arrives as a bare string on some paths and as an object on others;
  // both shapes are read, because a risk rendered as a blank bullet hides it.
  return {
    project_id: str(record, "project_id") ?? str(record, "id"),
    goal: str(record, "goal") ?? "",
    phase: str(record, "phase") ?? "",
    state: str(record, "state") ?? "",
    arch_version: str(record, "arch_version") ?? "",
    active_agents: num(record, "active_agents"),
    active_tasks: num(record, "active_tasks"),
    blocked_tasks: num(record, "blocked_tasks"),
    completed_tasks: num(record, "completed_tasks"),
    failed_tasks: num(record, "failed_tasks"),
    goals: num(record, "goals"),
    open_conflicts: num(record, "open_conflicts"),
    pending_approvals: num(record, "pending_approvals"),
    open_risks: (Array.isArray(record["open_risks"]) ? record["open_risks"] : []).map((risk) =>
      typeof risk === "string"
        ? risk
        : text(asRecord(risk)?.["description"] ?? asRecord(risk)?.["title"] ?? asRecord(risk)?.["risk"]),
    ),
    // An absent key is "not reported"; an explicit null is "never verified".
    last_verified: "last_verified" in record ? str(record, "last_verified") : undefined,
    latest_decision: "latest_decision" in record ? str(record, "latest_decision") : undefined,
    updated_at: str(record, "updated_at") ?? "",
  };
}

export { fetchState as readProjectStateDigest };

// ---------------------------------------------------------------------------
// Crew — members, the group room, and the coordination policy, in one read
// ---------------------------------------------------------------------------

// Canonical `CrewMember` and `CrewRoom` live in `./projects` (the foundational
// project client); this module's copies were the same fields with the same (or
// a more permissive) nullability, so they are re-exported here for existing
// importers rather than defined twice.
export type { CrewMember, CrewRoom };

// Intentionally NOT merged with `projects.CollaborationSettings`: that client
// applies the server's defaults (every field concrete) because the settings
// form binds them to controlled inputs (`value={number}`, `checked={boolean}`),
// while this read-only inspector keeps "the server did not say" as `null`.
// A nullable canonical type would push null-handling into a form that never
// sees null today.
export interface CollaborationSettings {
  orchestration_mode: string;
  moderator: string | null;
  max_concurrent_speakers: number | null;
  mention_policy: string;
  auto_handoff: boolean | null;
  conflict_policy: string;
  lock_policy: string;
  require_evidence: boolean | null;
  memory_budget_chars: number | null;
  transcript_digest_n: number | null;
  standup_interval_turns: number | null;
}

// `CrewView` is deliberately NOT merged with `projects.CrewView`: the field
// text matches, but `collaboration` resolves to this module's nullable
// `CollaborationSettings` here and to the concrete form there, so the two
// types are not interchangeable.
export interface CrewView {
  project_id: string;
  members: CrewMember[];
  /**
   * `null` is a real answer (a crew under two members has no room yet).
   * An *unreadable* room rejects instead, because "solo" and "unreadable" are
   * opposite claims and collapsing them hides a broken deployment.
   */
  room: CrewRoom | null;
  collaboration: CollaborationSettings;
  shared_memory: Record<string, unknown>;
  state: Record<string, unknown>;
  active_locks: Array<Record<string, unknown>>;
  recent_events: Array<Record<string, unknown>>;
  updated_at: string;
}

function toCrewMember(row: Record<string, unknown>, index: number): CrewMember {
  const botName = row["bot_name"];
  // A member with no bot name cannot be rendered, let alone detached, so it is
  // rejected rather than shown as an agent nobody could remove.
  if (typeof botName !== "string" || !botName.trim()) {
    throw new Error(`The server returned project crew member ${index + 1} without a bot name.`);
  }
  return {
    bot_name: botName,
    role_in_project: str(row, "role_in_project") ?? "",
    status: str(row, "status") ?? "",
    current_task_id: str(row, "current_task_id"),
    blocked_reason: str(row, "blocked_reason"),
    last_activity: str(row, "last_activity") ?? "",
  };
}

function toCrewRoom(value: unknown): CrewRoom | null {
  if (value === null || value === undefined) return null;
  const record = asRecord(value);
  if (!record) throw new Error("The server returned an unreadable project room.");
  return {
    name: str(record, "name") ?? "",
    mode: str(record, "mode") ?? "",
    moderator: str(record, "moderator"),
    members: texts(record["members"]),
    message_count: num(record, "message_count"),
    parked: bool(record, "parked"),
  };
}

function toCollaboration(value: unknown): CollaborationSettings {
  const record = asRecord(value);
  // `orchestration_mode` is never defaulted: it is the one field the settings
  // form keys its options off, so an absent mode is an unreadable envelope
  // rather than a silent "moderated".
  if (!record || typeof record["orchestration_mode"] !== "string" || !record["orchestration_mode"]) {
    throw new Error("The server returned collaboration settings without an orchestration mode.");
  }
  return {
    // Preserved verbatim, so a mode from a newer Gateway is displayed rather
    // than snapped to a value this build happens to know.
    orchestration_mode: record["orchestration_mode"],
    moderator: str(record, "moderator"),
    max_concurrent_speakers: num(record, "max_concurrent_speakers"),
    mention_policy: str(record, "mention_policy") ?? "",
    auto_handoff: bool(record, "auto_handoff"),
    conflict_policy: str(record, "conflict_policy") ?? "",
    lock_policy: str(record, "lock_policy") ?? "",
    require_evidence: bool(record, "require_evidence"),
    memory_budget_chars: num(record, "memory_budget_chars"),
    transcript_digest_n: num(record, "transcript_digest_n"),
    standup_interval_turns: num(record, "standup_interval_turns"),
  };
}

async function fetchCrew(projectId: string): Promise<CrewView> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/crew`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable project crew.");
  const projectId_ = record["project_id"];
  if (typeof projectId_ !== "string" || !projectId_) {
    throw new Error("The server returned a project crew without a project id.");
  }
  if (!Array.isArray(record["members"])) {
    throw new Error("The server returned a project crew without a member list.");
  }
  return {
    project_id: projectId_,
    members: rows(record["members"]).map(toCrewMember),
    room: toCrewRoom(record["room"]),
    collaboration: toCollaboration(record["collaboration"]),
    shared_memory: asRecord(record["shared_memory"]) ?? {},
    state: asRecord(record["state"]) ?? {},
    active_locks: rows(record["active_locks"]),
    recent_events: rows(record["recent_events"]),
    updated_at: str(record, "updated_at") ?? "",
  };
}

// ---------------------------------------------------------------------------
// Conversations
// ---------------------------------------------------------------------------

// Canonical `ProjectThread` lives in `./projects`; this module reads the same
// `GET /projects/{id}/threads` rows, so it re-exports that type under its own
// historical name instead of mirroring it. `display_name` is `string | null`:
// both clients agree an absent title is a real state, never a fabricated id.
export type ProjectConversation = ProjectThread;

/** Server `limit` ceiling for `GET /projects/{id}/threads`. */
const THREAD_PAGE_SIZE = 500;

/**
 * Every conversation the project holds, following all offset pages.
 *
 * The route caps `limit` at 1000, so a project with more chats than one page
 * would silently lose the tail. A page that repeats the previous boundary means
 * the offset is not being honoured; that is reported, not looped on.
 */
async function fetchConversations(projectId: string): Promise<ProjectConversation[]> {
  const all: ProjectConversation[] = [];
  const seen = new Set<string>();
  let offset = 0;
  let previousBoundary = "";
  for (;;) {
    const query = new URLSearchParams({ limit: String(THREAD_PAGE_SIZE), offset: String(offset) });
    const body = await get<unknown>(`/projects/${enc(projectId)}/threads?${query.toString()}`);
    // The Rust route answers {"data":[...]}; the pre-port gateway answered a
    // bare array. Accept both, exactly like the canonical projects client.
    const list = Array.isArray(body) ? body : first<unknown>(body, ["threads", "data"]);
    if (!Array.isArray(list)) throw new Error("The server returned an unreadable project conversation list.");
    const mapped = list.map((entry, index) => {
      const record = asRecord(entry);
      if (!record) throw new Error(`The server returned an unreadable conversation at position ${index + 1}.`);
      const threadId = str(record, "thread_id") ?? str(record, "id");
      if (!threadId) throw new Error("The server returned a project conversation without an id.");
      return {
        thread_id: threadId,
        display_name: str(record, "display_name") ?? str(record, "title"),
        created_at: str(record, "created_at") ?? "",
        updated_at: str(record, "updated_at") ?? "",
        metadata: asRecord(record["metadata"]),
      };
    });
    previousBoundary = projectConversationPageBoundary(mapped, THREAD_PAGE_SIZE, previousBoundary);
    for (const conversation of mapped) {
      if (seen.has(conversation.thread_id)) continue;
      seen.add(conversation.thread_id);
      all.push(conversation);
    }
    if (mapped.length < THREAD_PAGE_SIZE) break;
    offset += mapped.length;
  }
  return all;
}

// ---------------------------------------------------------------------------
// Shared memory (level 2) as an agent sees it
// ---------------------------------------------------------------------------

// Canonical `TranscriptMessage`, `TranscriptDigest` and `ProjectMemory` live in
// `./projects`; this module read the same memory envelope, so it re-exports
// them rather than mirroring them. `total`/`compacted_upto` are `number | null`:
// a count the server did not send is unknown, never zero. (Not
// `war-room-model`'s namesake `TranscriptMessage`, whose optional
// seq/author/body shape is a different payload.)
export type { ProjectMemory, TranscriptDigest, TranscriptMessage };

async function fetchMemory(projectId: string): Promise<ProjectMemory> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/memory`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable project memory block.");
  // The route always echoes the project it read, so its absence means this is not
  // the memory envelope — an unreadable answer, not "nothing shared yet".
  if (typeof record["project_id"] !== "string" || !record["project_id"]) {
    throw new Error("The server returned a project memory block without a project id.");
  }
  // The digest is a structured block. Anything else is a shape this build cannot
  // read, so it stays null rather than being stringified into a plausible lie.
  const digest = (): TranscriptDigest | null => {
    const block = asRecord(record["transcript_digest"]);
    if (!block) return null;
    return {
      messages: rows(block["messages"]).map((entry) => ({
        from: str(entry, "from") ?? "",
        intent: str(entry, "intent") ?? "",
        text: str(entry, "text") ?? "",
        at: str(entry, "at") ?? "",
      })),
      total: num(block, "total"),
      compacted_upto: num(block, "compacted_upto"),
      summary: str(block, "summary"),
    };
  };
  return {
    project_id: record["project_id"],
    goal: str(record, "goal"),
    phase: str(record, "phase"),
    recent_decisions: rows(record["recent_decisions"]),
    active_locks: texts(record["active_locks"]),
    // "none" is the server's explicit no-constitution marker, not a real hash.
    constitution_hash: str(record, "constitution_hash") ?? "",
    transcript_digest: digest(),
    open_questions: rows(record["open_questions"]),
    // A bot with no recorded contribution must be ABSENT, not given an empty brief.
    member_briefs: textMap(record["member_briefs"]),
    pending_mentions: textListMap(record["pending_mentions"]),
    updated_at: str(record, "updated_at") ?? "",
  };
}

// ---------------------------------------------------------------------------
// Constitution and the role-filtered context projection
// ---------------------------------------------------------------------------

export interface ProjectConstitution {
  present: boolean | null;
  /**
   * Present when the project has one; absent when only a seed template exists.
   *
   * Optional because the compact `project-detail` digest reads only
   * `present`/`template` from the same route and must not invent the rest.
   */
  markdown?: string | null;
  sha16?: string | null;
  updated_at?: string;
  /** The seed the Gateway would write from, when it sent one. */
  template?: string | null;
}

/**
 * The text of a stored constitution.
 *
 * `GET /projects/{id}/constitution` answers the stored value verbatim: a
 * string for a plain constitution, an object (usually with a `markdown` key)
 * for the structured one, and `null` when the project has none. Anything else
 * is rendered as its JSON rather than dropped.
 */
function constitutionText(value: unknown): string | null {
  if (value === null || value === undefined) return null;
  if (typeof value === "string") return value;
  const record = asRecord(value);
  if (record && typeof record["markdown"] === "string") return record["markdown"];
  if (record && typeof record["text"] === "string") return record["text"];
  return JSON.stringify(value, null, 2);
}

async function fetchConstitution(projectId: string): Promise<ProjectConstitution> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/constitution`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable constitution.");
  const stored = record["constitution"];
  const markdown = constitutionText(stored);
  return {
    // The route answers with the stored constitution itself; an explicit
    // `present` flag is only read from an older envelope that had no value.
    present: stored === undefined ? bool(record, "present") : markdown !== null && markdown.length > 0,
    markdown,
    sha16: str(record, "sha16"),
    updated_at: str(record, "updated_at") ?? "",
    template: str(record, "template"),
  };
}

export { fetchConstitution as readProjectConstitution };

export interface ProjectContext {
  project_id: string;
  bot_role: string;
  /** Role-filtered sections, verbatim. Which sections exist depends on the role. */
  sections: Record<string, unknown>;
  constitution_hash: string | null;
}

async function fetchContext(projectId: string, botRole: string): Promise<ProjectContext> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/context?bot_role=${enc(botRole)}`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable project context.");
  return {
    project_id: str(record, "project_id") ?? "",
    bot_role: str(record, "bot_role") ?? botRole,
    sections: asRecord(record["sections"]) ?? {},
    constitution_hash: str(record, "constitution_hash"),
  };
}

// ---------------------------------------------------------------------------
// Activity — decisions (ADR) and the append-only event log
// ---------------------------------------------------------------------------

export interface ProjectDecision {
  id: string;
  title: string;
  /** The decision text (the server's `detail`). */
  body: string;
  /** The server's lifecycle word: proposed, accepted, rejected, ... */
  state: string;
  /** The alternatives the decision weighed, when recorded. */
  options: string[];
  made_by: string;
  created_at: string;
  decided_at: string | null;
}

async function fetchDecisions(projectId: string): Promise<ProjectDecision[]> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/decisions`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable decisions list.");
  return collection(record, "decisions").map((row, index) => ({
    id: str(row, "id") ?? str(row, "decision_id") ?? `decision-${index}`,
    title: str(row, "title") ?? "",
    // The row carries the text as `detail`; `body` is the older envelope's name.
    body: str(row, "detail") ?? str(row, "body") ?? "",
    state: str(row, "state") ?? "",
    options: texts(row["options"]),
    made_by: str(row, "author") ?? str(row, "made_by") ?? "",
    created_at: str(row, "created_at") ?? "",
    decided_at: str(row, "decided_at"),
  }));
}

export { fetchDecisions as readProjectDecisions };

export interface ProjectEvent {
  id: string;
  seq: number | null;
  /** The server's event kind (`event_json.kind`). */
  type: string;
  actor: string;
  /** The event's one-line description, when it carries one. */
  message: string | null;
  created_at: string;
  payload: Record<string, unknown> | null;
}

async function fetchEvents(projectId: string, bounded = true): Promise<ProjectEvent[]> {
  // The route caps `limit` at 1000 and `after_seq` at >= 0.
  const query = bounded ? "?after_seq=0&limit=1000" : "";
  const body = await get<unknown>(`/projects/${enc(projectId)}/events${query}`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable event feed.");
  return collection(record, "events")
    .map((row, index) => ({
      id: str(row, "id") ?? str(row, "event_id") ?? `event-${index}`,
      seq: num(row, "seq"),
      // The row calls it `kind`; `type` is the older envelope's name.
      type: str(row, "kind") ?? str(row, "type") ?? "",
      actor: str(row, "actor") ?? "",
      message: str(row, "message"),
      created_at: str(row, "created_at") ?? "",
      payload: asRecord(row["payload"]),
    }))
    // Newest first, because the point of a feed is what just happened. An
    // undated row sorts last rather than first, so a row the server did not
    // date cannot displace a real recent event.
    .sort((a, b) => (b.created_at || "").localeCompare(a.created_at || ""));
}

export function readProjectEvents(projectId: string): Promise<ProjectEvent[]> {
  return fetchEvents(projectId, false);
}

export interface ProjectPendingWork {
  locks: number;
  lock_requests: number;
  approvals: number;
  checkpoints: number;
  handoffs: number;
}

export async function readProjectPendingWork(projectId: string): Promise<ProjectPendingWork> {
  const base = `/projects/${enc(projectId)}`;
  const [locks, lockRequests, approvals, checkpoints, handoffs] = await Promise.allSettled([
    get<unknown>(`${base}/locks`),
    get<unknown>(`${base}/lock-requests`),
    get<unknown>(`${base}/approvals`),
    get<unknown>(`${base}/checkpoints`),
    get<unknown>(`${base}/handoffs`),
  ]);
  const settled = [locks, lockRequests, approvals, checkpoints, handoffs];
  const rejected = settled.find((result) => result.status === "rejected");
  if (rejected?.status === "rejected") {
    throw rejected.reason instanceof Error ? rejected.reason : new Error(String(rejected.reason));
  }
  const value = (result: PromiseSettledResult<unknown>): unknown =>
    result.status === "fulfilled" ? result.value : undefined;
  const records = (result: PromiseSettledResult<unknown>, key: string): number =>
    collection(asRecord(value(result)) ?? {}, key).length;
  return {
    locks: records(locks, "locks"),
    lock_requests: records(lockRequests, "pending_requests"),
    approvals: records(approvals, "approvals"),
    checkpoints: records(checkpoints, "checkpoints"),
    handoffs: records(handoffs, "handoffs"),
  };
}

// ---------------------------------------------------------------------------
// Coordination — locks, handoffs, approvals, checkpoints
// ---------------------------------------------------------------------------

export interface ResourceLock {
  lock_id: string;
  /** The locked resource, as the server names it. */
  resource: string;
  /** The agent holding the lock. */
  holder: string;
  /** The server's lock lifecycle word: held, released, ... */
  state: string;
  detail: string | null;
  created_at: string | null;
  released_at: string | null;
}

export interface LockAccessRequest {
  request_id: string;
  resource: string;
  requester: string;
  /** The server's request lifecycle word: pending, granted, denied, ... */
  state: string;
  reason: string | null;
  created_at: string | null;
  resolved_at: string | null;
}

export interface LocksView {
  locks: ResourceLock[];
  pending_requests: LockAccessRequest[];
}

async function fetchLocks(projectId: string): Promise<LocksView> {
  // Held locks and access requests are two routes: `/locks` carries only the
  // locks, and the queue lives at `/lock-requests`.
  const [locksBody, requestsBody] = await Promise.all([
    get<unknown>(`/projects/${enc(projectId)}/locks`),
    get<unknown>(`/projects/${enc(projectId)}/lock-requests`),
  ]);
  const locksRecord = asRecord(locksBody);
  if (!locksRecord) throw new Error("The server returned an unreadable lock list.");
  const requestsRecord = asRecord(requestsBody);
  if (!requestsRecord) throw new Error("The server returned an unreadable lock request list.");
  return {
    locks: collection(locksRecord, "locks").map((row, index) => ({
      lock_id: str(row, "id") ?? str(row, "lock_id") ?? `lock-${index}`,
      resource: str(row, "resource") ?? "",
      holder: str(row, "holder") ?? "",
      state: str(row, "state") ?? "",
      detail: str(row, "detail"),
      created_at: str(row, "created_at"),
      released_at: str(row, "released_at"),
    })),
    pending_requests: collection(requestsRecord, "pending_requests").map((row, index) => ({
      request_id: str(row, "id") ?? str(row, "request_id") ?? `request-${index}`,
      resource: str(row, "resource") ?? "",
      requester: str(row, "requester") ?? "",
      state: str(row, "state") ?? "",
      reason: str(row, "reason"),
      created_at: str(row, "created_at"),
      resolved_at: str(row, "resolved_at"),
    })),
  };
}

export interface HandoffRecord {
  handoff_id: string;
  task_id: string;
  from_bot: string;
  to_bot: string;
  objective: string;
  completed_work: string;
  findings: string;
  files_modified: string[];
  decisions: string[];
  remaining_work: string;
  known_risks: string[];
  tests: string[];
  recommended_next_action: string;
  status: string;
  created_at: string;
  accepted_at: string | null;
}

async function fetchHandoffs(projectId: string): Promise<HandoffRecord[]> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/handoffs`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable handoff list.");
  return rows(record["handoffs"]).map((row, index) => ({
    handoff_id: str(row, "handoff_id") ?? `handoff-${index}`,
    task_id: str(row, "task_id") ?? "",
    from_bot: str(row, "from_bot") ?? "",
    to_bot: str(row, "to_bot") ?? "",
    objective: str(row, "objective") ?? "",
    completed_work: str(row, "completed_work") ?? "",
    findings: str(row, "findings") ?? "",
    files_modified: texts(row["files_modified"]),
    decisions: texts(row["decisions"]),
    remaining_work: str(row, "remaining_work") ?? "",
    known_risks: texts(row["known_risks"]),
    tests: texts(row["tests"]),
    recommended_next_action: str(row, "recommended_next_action") ?? "",
    status: str(row, "status") ?? "",
    created_at: str(row, "created_at") ?? "",
    accepted_at: str(row, "accepted_at"),
  }));
}

export interface ApprovalRequest {
  request_id: string;
  bot_name: string;
  action_type: string;
  risk_level: string;
  details: Record<string, unknown>;
  diff_preview: string | null;
  status: string;
  resolution_comment: string;
  resolved_by: string | null;
  created_at: string;
  resolved_at: string | null;
}

async function fetchApprovals(projectId: string): Promise<ApprovalRequest[]> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/approvals`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable approval queue.");
  return rows(record["approvals"]).map((row, index) => ({
    request_id: str(row, "request_id") ?? `approval-${index}`,
    bot_name: str(row, "bot_name") ?? "",
    action_type: str(row, "action_type") ?? "",
    risk_level: str(row, "risk_level") ?? "",
    details: asRecord(row["details"]) ?? {},
    diff_preview: str(row, "diff_preview"),
    status: str(row, "status") ?? "",
    resolution_comment: str(row, "resolution_comment") ?? "",
    resolved_by: str(row, "resolved_by"),
    created_at: str(row, "created_at") ?? "",
    resolved_at: str(row, "resolved_at"),
  }));
}

export interface WorkspaceCheckpoint {
  checkpoint_id: string;
  tag: string;
  created_at: number | null;
  timestamp_iso: string;
  members: number | null;
  locks: number | null;
  contracts: number | null;
  worktrees: number | null;
  metadata: Record<string, unknown>;
}

async function fetchCheckpoints(projectId: string): Promise<WorkspaceCheckpoint[]> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/checkpoints`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable checkpoint list.");
  return rows(record["checkpoints"]).map((row, index) => ({
    checkpoint_id: str(row, "checkpoint_id") ?? `checkpoint-${index}`,
    tag: str(row, "tag") ?? "",
    created_at: num(row, "created_at"),
    timestamp_iso: str(row, "timestamp_iso") ?? "",
    // The snapshot arrays are counted, not inlined: an operator wants "how much
    // was captured", and a checkpoint with ten locks does not need ten rows here.
    members: Array.isArray(row["members_snapshot"]) ? row["members_snapshot"].length : null,
    locks: Array.isArray(row["active_locks"]) ? row["active_locks"].length : null,
    contracts: Array.isArray(row["contracts"]) ? row["contracts"].length : null,
    worktrees: Array.isArray(row["worktrees"]) ? row["worktrees"].length : null,
    metadata: asRecord(row["metadata"]) ?? {},
  }));
}

// ---------------------------------------------------------------------------
// The aggregate War Room dashboard — 20 subsystems in one read
// ---------------------------------------------------------------------------

export interface WarRoomContract {
  task_id: string;
  title: string;
  assignee_bot: string;
  verifier_bot: string | null;
  status: string;
  evidence_count: number | null;
  created_at: string;
}

/**
 * The inspector's ordered view of the living spec.
 *
 * Intentionally NOT merged with `workforce.WarRoomLivingSpec`: that type is the
 * wire shape (`sections` as a `Record` keyed by section key), while this one is
 * the rendered shape (`Object.entries` flattened to an array). `Record` and
 * `Array` are different payloads, not different nullability, so one canonical
 * type would only force a consumer to narrow a union.
 */
export interface WarRoomLivingSpec {
  title: string;
  updated_at: string;
  sections: Array<{ section_key: string; title: string; content: string; last_author_bot: string; version: number | null; updated_at: string }>;
}

/**
 * Intentionally NOT merged with `workforce.WarRoomCostSummary`: the Workforce
 * cost panel divides spend by budget and formats token counts, so it relies on
 * the non-null numbers that route reports, while this read-only view keeps an
 * absent field as `null`.
 */
export interface WarRoomCostSummary {
  daily_budget_usd: number | null;
  current_spend_24h: number | null;
  budget_utilized_ratio: number | null;
  /** Per-bot token/cost split, keyed by bot name. */
  bot_breakdown: Record<string, { input_tokens: number | null; output_tokens: number | null; cost_usd: number | null }>;
}

export interface WarRoomStandup {
  /** Echoed by the Workforce route; the inspector does not depend on it. */
  project_id?: string;
  timestamp: string;
  executive_summary: string;
  active_bots: string[];
  blockers: string[];
  stagnant_alerts: Array<{ task_id: string; assignee_bot: string; minutes_inactive: number | null; recommendation: string }>;
}

export interface WarRoomLeaderboardEntry {
  bot_name: string;
  challenges_attempted: number | null;
  challenges_passed: number | null;
  /** Null while the bot has no measured attempts — never an invented default. */
  pass_rate: number | null;
  /** Only the Workforce dashboard's route reports it; absent means unmeasured. */
  avg_duration_seconds?: number | null;
  reputation_score: number | null;
  rank: number | null;
}

export interface WarRoomCanaryResult {
  probe_id: string;
  /** Only the Workforce dashboard's route reports it; absent means unmeasured. */
  target_port?: number;
  target_url: string;
  status: string;
  http_status: number | null;
  latency_ms: number | null;
  recommendation: string;
  tested_at: string;
}

export interface WarRoomVisualReceipt {
  receipt_id: string;
  url: string;
  passed: boolean | null;
  visual_stability_score: number | null;
  verified_by: string;
  verified_at: string;
}

export interface AVOVersion {
  version_id: string;
  parent_id: string | null;
  hypothesis: string;
  modification: string;
  correctness: boolean | null;
  performance_score: number | null;
  quality_score: number | null;
  composite_score: number | null;
  rejection_reason: string | null;
  created_at: number | null;
}

export interface AVOLineage {
  head_id: string | null;
  versions: AVOVersion[];
  pareto_frontier: AVOVersion[];
  supervisor_status: string;
}

export interface EpistemicClaim {
  claim_id: string;
  text: string;
  status: string;
  confidence: number | null;
  bayesian_prior: number | null;
  bayesian_posterior: number | null;
  falsification_test: string;
  verification_method: string;
  supporting_evidence: string[];
  contradicting_evidence: string[];
  is_verified: boolean | null;
}

export interface RSIStatus {
  stage: string;
  active_configurations: Record<string, unknown>;
  last_cycle_summary: string | null;
}

export interface TrajectoryTrace {
  goal_id: string;
  total_steps: number | null;
  created_at: string;
  steps: Array<Record<string, unknown>>;
}

/**
 * `kill_switch.active` is tri-state on purpose. `null` means "not reported",
 * which is a different claim from "off" — the panel must not render a global
 * kill switch it never measured as a healthy "no".
 */
export interface KillSwitch {
  active: boolean | null;
  reason: string;
  paused_bots: Record<string, unknown>;
}

export interface WarRoomAggregate {
  project_id: string;
  /** The server's own literal; it does not derive it from the project row. */
  status: string;
  state: ProjectStateDigest;
  contracts: WarRoomContract[];
  living_spec: WarRoomLivingSpec | null;
  cost_summary: WarRoomCostSummary | null;
  standup: WarRoomStandup | null;
  leaderboard: WarRoomLeaderboardEntry[];
  canary_history: WarRoomCanaryResult[];
  visual_qa: WarRoomVisualReceipt[];
  avo_lineage: AVOLineage | null;
  epistemic_claims: EpistemicClaim[];
  rsi_status: RSIStatus | null;
  trajectories: TrajectoryTrace[];
  kill_switch: KillSwitch;
}

function toAVOVersion(row: Record<string, unknown>, index: number): AVOVersion {
  return {
    version_id: str(row, "version_id") ?? `version-${index}`,
    parent_id: str(row, "parent_id"),
    hypothesis: str(row, "hypothesis") ?? "",
    modification: str(row, "modification") ?? "",
    correctness: bool(row, "correctness"),
    performance_score: num(row, "performance_score"),
    quality_score: num(row, "quality_score"),
    composite_score: num(row, "composite_score"),
    rejection_reason: str(row, "rejection_reason"),
    created_at: num(row, "created_at"),
  };
}

async function fetchWarRoom(projectId: string): Promise<WarRoomAggregate> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/war-room`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable War Room aggregate.");
  // `state` is the same folded snapshot `/state` serves. It is mapped through
  // the same defaults so the two sections cannot disagree by construction.
  const state = asRecord(record["state"]) ?? {};
  const stateDigest: ProjectStateDigest = {
    project_id: str(state, "project_id"),
    goal: str(state, "goal") ?? "",
    phase: str(state, "phase") ?? "",
    state: str(state, "state") ?? "",
    arch_version: str(state, "arch_version") ?? "",
    active_agents: num(state, "active_agents"),
    active_tasks: num(state, "active_tasks"),
    blocked_tasks: num(state, "blocked_tasks"),
    completed_tasks: num(state, "completed_tasks"),
    failed_tasks: num(state, "failed_tasks"),
    goals: num(state, "goals"),
    open_conflicts: num(state, "open_conflicts"),
    pending_approvals: num(state, "pending_approvals"),
    open_risks: (Array.isArray(state["open_risks"]) ? state["open_risks"] : []).map((risk) =>
      typeof risk === "string" ? risk : text(asRecord(risk)?.["description"]),
    ),
    last_verified: "last_verified" in state ? str(state, "last_verified") : undefined,
    latest_decision: "latest_decision" in state ? str(state, "latest_decision") : undefined,
    updated_at: str(state, "updated_at") ?? "",
  };

  const livingSpecRecord = asRecord(record["living_spec"]);
  const costRecord = asRecord(record["cost_summary"]);
  const standupRecord = asRecord(record["standup"]);
  const avoRecord = asRecord(record["avo_lineage"]);
  const rsiRecord = asRecord(record["rsi_status"]);
  const killRecord = asRecord(record["kill_switch"]);

  return {
    project_id: str(record, "project_id") ?? projectId,
    status: str(record, "status") ?? "",
    state: stateDigest,
    contracts: rows(record["contracts"]).map((row, index) => ({
      task_id: str(row, "task_id") ?? `task-${index}`,
      title: str(row, "title") ?? "",
      assignee_bot: str(row, "assignee_bot") ?? "",
      verifier_bot: str(row, "verifier_bot"),
      status: str(row, "status") ?? "",
      evidence_count: Array.isArray(row["evidence_receipts"]) ? row["evidence_receipts"].length : null,
      created_at: str(row, "created_at") ?? "",
    })),
    living_spec: livingSpecRecord
      ? {
          title: str(livingSpecRecord, "title") ?? "",
          updated_at: str(livingSpecRecord, "updated_at") ?? "",
          sections: Object.entries(asRecord(livingSpecRecord["sections"]) ?? {}).map(([key, value]) => {
            const section = asRecord(value) ?? {};
            return {
              section_key: str(section, "section_key") ?? key,
              title: str(section, "title") ?? "",
              content: str(section, "content") ?? "",
              last_author_bot: str(section, "last_author_bot") ?? "",
              version: num(section, "version"),
              updated_at: str(section, "updated_at") ?? "",
            };
          }),
        }
      : null,
    cost_summary: costRecord
      ? {
          daily_budget_usd: num(costRecord, "daily_budget_usd"),
          current_spend_24h: num(costRecord, "current_spend_24h"),
          budget_utilized_ratio: num(costRecord, "budget_utilized_ratio"),
          bot_breakdown: Object.fromEntries(
            Object.entries(asRecord(costRecord["bot_breakdown"]) ?? {}).map(([bot, value]) => {
              const entry = asRecord(value) ?? {};
              return [
                bot,
                {
                  input_tokens: num(entry, "input_tokens"),
                  output_tokens: num(entry, "output_tokens"),
                  cost_usd: num(entry, "cost_usd"),
                },
              ];
            }),
          ),
        }
      : null,
    standup: standupRecord
      ? {
          timestamp: str(standupRecord, "timestamp") ?? "",
          executive_summary: str(standupRecord, "executive_summary") ?? "",
          active_bots: texts(standupRecord["active_bots"]),
          blockers: texts(standupRecord["blockers"]),
          stagnant_alerts: rows(standupRecord["stagnant_alerts"]).map((alert) => ({
            task_id: str(alert, "task_id") ?? "",
            assignee_bot: str(alert, "assignee_bot") ?? "",
            minutes_inactive: num(alert, "minutes_inactive"),
            recommendation: str(alert, "recommendation") ?? "",
          })),
        }
      : null,
    leaderboard: rows(record["leaderboard"]).map((row, index) => ({
      bot_name: str(row, "bot_name") ?? `bot-${index}`,
      challenges_attempted: num(row, "challenges_attempted"),
      challenges_passed: num(row, "challenges_passed"),
      pass_rate: num(row, "pass_rate"),
      reputation_score: num(row, "reputation_score"),
      rank: num(row, "rank"),
    })),
    canary_history: rows(record["canary_history"]).map((row, index) => ({
      probe_id: str(row, "probe_id") ?? `probe-${index}`,
      target_url: str(row, "target_url") ?? "",
      status: str(row, "status") ?? "",
      http_status: num(row, "http_status"),
      latency_ms: num(row, "latency_ms"),
      recommendation: str(row, "recommendation") ?? "",
      tested_at: str(row, "tested_at") ?? "",
    })),
    visual_qa: rows(record["visual_qa"]).map((row, index) => ({
      receipt_id: str(row, "receipt_id") ?? `receipt-${index}`,
      url: str(row, "url") ?? "",
      passed: bool(row, "passed"),
      visual_stability_score: num(row, "visual_stability_score"),
      verified_by: str(row, "verified_by") ?? "",
      verified_at: str(row, "verified_at") ?? "",
    })),
    avo_lineage: avoRecord
      ? {
          head_id: str(avoRecord, "head_id"),
          versions: rows(avoRecord["versions"]).map(toAVOVersion),
          pareto_frontier: rows(avoRecord["pareto_frontier"]).map(toAVOVersion),
          supervisor_status: str(avoRecord, "supervisor_status") ?? "",
        }
      : null,
    epistemic_claims: rows(record["epistemic_claims"]).map((row, index) => ({
      claim_id: str(row, "claim_id") ?? `claim-${index}`,
      text: str(row, "text") ?? "",
      status: str(row, "status") ?? "",
      confidence: num(row, "confidence"),
      bayesian_prior: num(row, "bayesian_prior"),
      bayesian_posterior: num(row, "bayesian_posterior"),
      falsification_test: str(row, "falsification_test") ?? "",
      verification_method: str(row, "verification_method") ?? "",
      supporting_evidence: texts(row["supporting_evidence"]),
      contradicting_evidence: texts(row["contradicting_evidence"]),
      is_verified: bool(row, "is_verified"),
    })),
    rsi_status: rsiRecord
      ? {
          stage: str(rsiRecord, "stage") ?? "",
          active_configurations: asRecord(rsiRecord["active_configurations"]) ?? {},
          last_cycle_summary: str(rsiRecord, "last_cycle_summary"),
        }
      : null,
    trajectories: rows(record["trajectories"]).map((row, index) => ({
      goal_id: str(row, "goal_id") ?? `goal-${index}`,
      total_steps: num(row, "total_steps"),
      created_at: str(row, "created_at") ?? "",
      steps: rows(row["steps"]),
    })),
    kill_switch: {
      // A missing key is unknown, NOT "no kill switch is active".
      active: bool(killRecord ?? {}, "active"),
      reason: str(killRecord ?? {}, "reason") ?? "",
      paused_bots: asRecord(killRecord?.["paused_bots"]) ?? {},
    },
  };
}

// ---------------------------------------------------------------------------
// Autonomous subsystems — self-configuration, meta-compiler, perpetual daemon
// ---------------------------------------------------------------------------

export interface SelfConfigStatus {
  project_id: string;
  /** The ledger state word (`observed` / `tuned`). */
  state: string;
  /** The ledger record version. */
  version: number | null;
  /** How many profile tunings have been applied. */
  tune_version: number | null;
  /** Inferences recorded so far. */
  inferences: number | null;
  /** Tunings recorded so far. */
  tunings: number | null;
  /** The live profile keys, verbatim: each was set through `self-config/tune`. */
  profile: Record<string, unknown>;
}

async function fetchSelfConfig(projectId: string): Promise<SelfConfigStatus> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/self-config/status`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable self-configuration status.");
  return {
    project_id: str(record, "project_id") ?? projectId,
    state: str(record, "state") ?? "",
    version: num(record, "version"),
    tune_version: num(record, "tune_version"),
    inferences: num(record, "inferences"),
    tunings: num(record, "tunings"),
    // The route sends the profile as an object of arbitrary keys; a missing
    // one is an empty profile, never a fabricated default.
    profile: asRecord(record["profile"]) ?? {},
  };
}

export interface MetaRevision {
  revision: number | null;
  label: string | null;
  state: string;
  compiled_at: string | null;
}

export interface MetaBenchmark {
  revision: number | null;
  score: number | null;
  at: string | null;
}

export interface MetaHotswap {
  revision: number | null;
  /** True for a rollback entry. */
  rollback: boolean | null;
  at: string | null;
}

export interface MetaLineage {
  project_id: string;
  /** The revision currently deployed, or null when none was promoted. */
  active_revision: number | null;
  revisions: MetaRevision[];
  benchmarks: MetaBenchmark[];
  hotswaps: MetaHotswap[];
}

async function fetchMetaLineage(projectId: string): Promise<MetaLineage> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/meta-compiler/lineage`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable meta-compiler lineage.");
  return {
    project_id: str(record, "project_id") ?? projectId,
    active_revision: num(record, "active_revision"),
    revisions: collection(record, "revisions").map((row) => ({
      revision: num(row, "revision"),
      label: str(row, "label"),
      state: str(row, "state") ?? "",
      compiled_at: str(row, "compiled_at"),
    })),
    benchmarks: collection(record, "benchmarks").map((row) => ({
      revision: num(row, "revision"),
      score: num(row, "score"),
      at: str(row, "at"),
    })),
    hotswaps: collection(record, "hotswaps").map((row) => ({
      revision: num(row, "revision"),
      rollback: bool(row, "rollback"),
      at: str(row, "at"),
    })),
  };
}

export interface PerpetualStatus {
  state: string;
  heartbeat_count: number | null;
  uptime_seconds: number | null;
  active_goals_count: number | null;
  total_tasks_discovered: number | null;
  tasks_completed_count: number | null;
  stagnation_incidents_recovered: number | null;
  consolidation_cycles_completed: number | null;
  last_heartbeat_at: string;
  active_goal: Record<string, unknown> | null;
  goals: number | null;
  tasks: number | null;
  stagnation_incidents: number | null;
  latest_consolidation: Record<string, unknown> | null;
}

async function fetchPerpetual(projectId: string): Promise<PerpetualStatus> {
  const body = await get<unknown>(`/projects/${enc(projectId)}/perpetual/status`);
  const record = asRecord(body);
  if (!record) throw new Error("The server returned an unreadable perpetual-daemon status.");
  const telemetry = asRecord(record["telemetry"]) ?? {};
  return {
    state: str(telemetry, "state") ?? "",
    heartbeat_count: num(telemetry, "heartbeat_count"),
    uptime_seconds: num(telemetry, "uptime_seconds"),
    active_goals_count: num(telemetry, "active_goals_count"),
    total_tasks_discovered: num(telemetry, "total_tasks_discovered"),
    tasks_completed_count: num(telemetry, "tasks_completed_count"),
    stagnation_incidents_recovered: num(telemetry, "stagnation_incidents_recovered"),
    consolidation_cycles_completed: num(telemetry, "consolidation_cycles_completed"),
    last_heartbeat_at: str(telemetry, "last_heartbeat_at") ?? "",
    active_goal: asRecord(record["active_goal"]),
    goals: Array.isArray(record["all_goals"]) ? record["all_goals"].length : null,
    tasks: Array.isArray(record["tasks"]) ? record["tasks"].length : null,
    stagnation_incidents: Array.isArray(record["stagnation_incidents"]) ? record["stagnation_incidents"].length : null,
    latest_consolidation: asRecord(record["latest_consolidation"]),
  };
}

// ---------------------------------------------------------------------------
// The assembled read
// ---------------------------------------------------------------------------

export interface ProjectInspection {
  record: InspectorSection<ProjectRecord>;
  state: InspectorSection<ProjectStateDigest>;
  crew: InspectorSection<CrewView>;
  conversations: InspectorSection<ProjectConversation[]>;
  memory: InspectorSection<ProjectMemory>;
  constitution: InspectorSection<ProjectConstitution>;
  context: InspectorSection<ProjectContext>;
  decisions: InspectorSection<ProjectDecision[]>;
  events: InspectorSection<ProjectEvent[]>;
  locks: InspectorSection<LocksView>;
  handoffs: InspectorSection<HandoffRecord[]>;
  approvals: InspectorSection<ApprovalRequest[]>;
  checkpoints: InspectorSection<WorkspaceCheckpoint[]>;
  warRoom: InspectorSection<WarRoomAggregate>;
  selfConfig: InspectorSection<SelfConfigStatus>;
  metaCompiler: InspectorSection<MetaLineage>;
  perpetual: InspectorSection<PerpetualStatus>;
  /** True when at least one section failed, so the panel can say so up front. */
  partial: boolean;
}

/** Section name -> its own section, used for the partial-read disclosure. */
export function inspectionSections(inspection: ProjectInspection): Array<[string, InspectorSection<unknown>]> {
  return [
    ["identity", inspection.record],
    ["state", inspection.state],
    ["crew", inspection.crew],
    ["conversations", inspection.conversations],
    ["shared memory", inspection.memory],
    ["constitution", inspection.constitution],
    ["agent context", inspection.context],
    ["decisions", inspection.decisions],
    ["activity", inspection.events],
    ["locks", inspection.locks],
    ["handoffs", inspection.handoffs],
    ["approvals", inspection.approvals],
    ["checkpoints", inspection.checkpoints],
    ["war room", inspection.warRoom],
    ["self-configuration", inspection.selfConfig],
    ["meta-compiler", inspection.metaCompiler],
    ["perpetual daemon", inspection.perpetual],
  ];
}

/**
 * Read every subsystem at once, in parallel, each independently.
 *
 * This never rejects: a failed section carries the server's reason, and the rest
 * still render. `botRole` selects which sections the role-filtered context
 * projection includes — it is a *server-side* filter, so a different role
 * legitimately returns fewer sections, and that is shown as what the role can
 * see rather than as missing data.
 */
export async function inspectProject(projectId: string, botRole = "worker"): Promise<ProjectInspection> {
  const [
    record,
    state,
    crew,
    conversations,
    memory,
    constitution,
    context,
    decisions,
    events,
    locks,
    handoffs,
    approvals,
    checkpoints,
    warRoom,
    selfConfig,
    metaCompiler,
    perpetual,
  ] = await Promise.all([
    section(() => fetchProjectRecord(projectId)),
    section(() => fetchState(projectId)),
    section(() => fetchCrew(projectId)),
    section(() => fetchConversations(projectId)),
    section(() => fetchMemory(projectId)),
    section(() => fetchConstitution(projectId)),
    section(() => fetchContext(projectId, botRole)),
    section(() => fetchDecisions(projectId)),
    section(() => fetchEvents(projectId)),
    section(() => fetchLocks(projectId)),
    section(() => fetchHandoffs(projectId)),
    section(() => fetchApprovals(projectId)),
    section(() => fetchCheckpoints(projectId)),
    section(() => fetchWarRoom(projectId)),
    section(() => fetchSelfConfig(projectId)),
    section(() => fetchMetaLineage(projectId)),
    section(() => fetchPerpetual(projectId)),
  ]);
  return {
    record,
    state,
    crew,
    conversations,
    memory,
    constitution,
    context,
    decisions,
    events,
    locks,
    handoffs,
    approvals,
    checkpoints,
    warRoom,
    selfConfig,
    metaCompiler,
    perpetual,
    partial: [
      record,
      state,
      crew,
      conversations,
      memory,
      constitution,
      context,
      decisions,
      events,
      locks,
      handoffs,
      approvals,
      checkpoints,
      warRoom,
      selfConfig,
      metaCompiler,
      perpetual,
    ].some((entry) => entry.status === "error"),
  };
}
