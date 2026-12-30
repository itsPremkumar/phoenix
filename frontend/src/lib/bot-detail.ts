/**
 * Bot detail reader (`/bots/[name]`).
 *
 * This page has one job: answer *everything the Gateway knows about one bot*
 * from the operator's seat — profile, SOUL, capabilities, tools, model config,
 * project membership, group rooms, company employment, working state,
 * kanban tasks, chat history and organisation events — and, wherever the full
 * record lives on another surface, point at it instead of duplicating it.
 *
 * Why a separate module and not an extension of `lib/bots.ts`: `lib/bots.ts`
 * owns the fleet roster read (`GET /api/bots`) and stays cheap. This one fans
 * out to a dozen per-bot routes, and a page should be allowed to fail
 * per-section without the roster client dragging it down.
 *
 * The honesty contract (from `frontend/AGENTS.md`) is enforced here rather than
 * in JSX, so it cannot be bypassed by a panel that forgets:
 *
 *   - **absent is `null`**, never `0` / `""` / `[]` / `false`. A list the
 *     Gateway did not send is `null` — distinct from a list it sent empty.
 *   - **a failed read rejects with the server's own reason**, so an empty
 *     section always says *why* it is empty.
 *   - **sections are independent** — `Promise.allSettled`, never `Promise.all`.
 *     One corrupt group store must not blank a healthy project list.
 *   - **unknown enum strings survive verbatim**.
 */

import type { BotProfile } from "@/types/bots";
import { apiFetch } from "./api-client";
import { asRecord, optBool, optNum, optStr } from "./api-envelope";
import { type CapabilityScope, normalizeCapabilityScope } from "./bot-capabilities";
import { type BotRoutines, normalizeBotRoutines } from "./bot-routines";
import {
  type BotWorkReport,
  type BotWorkRun,
  type FleetHealthOverview,
  fetchPauseState,
  normalizeHealthOverview,
  normalizeWorkReport,
  type PauseState,
  workRunsFor,
} from "./bot-working-status";
import { normalizeBot } from "./bots";
import { type KanbanTask, listKanbanTasks } from "./kanban";

export type DetailState<T> =
  | { state: "ok"; value: T }
  /** The read was refused or failed; `reason` is the server's own words. */
  | { state: "error"; reason: string };

/** A per-section read the page can render independently of the others. */
export interface BotDetailBundle {
  profile: DetailState<BotProfile>;
  performance: DetailState<BotPerformance>;
  inbox: DetailState<BotInbox>;
  chat: DetailState<BotChatHistory>;
  fleetHealth: DetailState<FleetHealthOverview>;
  organization: DetailState<BotOrgPosition>;
  projects: DetailState<BotProjects>;
  groups: DetailState<BotGroups>;
  companies: DetailState<BotCompanies>;
  working: DetailState<BotWorkReport>;
  events: DetailState<BotOrgEvents>;
  capabilities: DetailState<CapabilityScope>;
  routines: DetailState<BotRoutines>;
  pause: DetailState<PauseState>;
  memory: DetailState<BotMemory>;
  skills: DetailState<BotSkillsWorkspace>;
  /**
   * Fields the profile route sends beside the `BotProfile` projection:
   * the record id, the concurrency cap and the budget. `null` when the
   * profile read failed - never a guessed value.
   */
  bot_limits: BotRouteExtras | null;
}

export interface BotInboxMessage {
  id?: string;
  sender?: string;
  body?: string;
  created_at?: number | string;
  read?: boolean;
  [key: string]: unknown;
}

export interface BotInbox {
  messages: BotInboxMessage[];
  /**
   * `null` when the server sent no counter. An absent `unread_count` is not a
   * measured zero, so it must not render as "0 unread".
   */
  unread_count: number | null;
}

/**
 * Fields `GET /api/bots/{name}` sends beside the `BotProfile` projection.
 *
 * `normalizeBot` keeps the rendering fields and drops these, but they are real
 * answers from the same read: the record id (which the memory scope and the
 * channel bindings are keyed by), the concurrency cap and the budget. Each is
 * `null` when the route did not send it - never defaulted.
 */
export interface BotRouteExtras {
  id: string | null;
  max_concurrency: number | null;
  budget: Record<string, unknown> | null;
}

/** Read the extras from one profile payload (exported for tests). */
export function normalizeRouteExtras(raw: Record<string, unknown>): BotRouteExtras {
  const row = asRecord(raw["data"]) ?? raw;
  return {
    id: optStr(row["id"]),
    max_concurrency: optNum(row["max_concurrency"]),
    budget: asRecord(row["budget"]),
  };
}

/** One membership row from `GET /api/bots/{name}/projects`. */
export interface BotProjectRow {
  id: string;
  name: string;
  status: string;
  /** The bot's `role_in_project`, verbatim — `""` when the server sent none. */
  role: string;
  /** The membership's own status (not the project's), verbatim. */
  member_status: string;
  updated_at: string | null;
}

/** A project (or room, or company) whose read failed, with the server's reason. */
export interface BotUnreadableRow {
  id: string;
  name: string;
  reason: string;
}

export interface BotProjects {
  bot: string;
  /** `null` when the Gateway sent no project list at all. */
  projects: BotProjectRow[] | null;
  unreadable: BotUnreadableRow[] | null;
  /**
   * Where cognitive memory is scoped. The Gateway answers `project` — there is
   * no per-bot memory store — so the page says that rather than showing an
   * empty per-bot memory block that reads as "this bot has no memory".
   */
  memory_scoped: string | null;
  memory_note: string | null;
}

/** One group-room membership row from `GET /api/bots/{name}/groups`. */
export interface BotGroupRoom {
  name: string;
  room_id: string;
  project_id: string | null;
  /** Room mode, verbatim. */
  mode: string;
  /** Room lifecycle, verbatim. */
  lifecycle: string;
  /**
   * Every roster bucket the bot appears in (`direct` / `rule_matched` /
   * `inherited` / `excluded` / `expired`). Membership is a live projection, so
   * an inherited member is reported as inherited — never as somebody who was
   * added to this room.
   */
  origins: string[];
  /** Whether the bot can actually take part (excluded/expired still list). */
  effective: boolean;
  /** Direct members only — travels beside `effective_count`, never instead. */
  direct_count: number | null;
  effective_count: number | null;
  parent_count: number | null;
  /** Root-first visibility-parent chain with the room appended. */
  path: string[];
}

export interface BotGroups {
  bot: string;
  /** `null` when the Gateway sent no room list at all. */
  rooms: BotGroupRoom[] | null;
  unreadable: BotUnreadableRow[] | null;
  /**
   * How many rooms were examined. `null` when the server omitted it, or when
   * the number it sent contradicts the memberships it listed (the Rust route
   * answers a literal `0` beside a populated `data`); `note` then says so.
   */
  rooms_checked: number | null;
  /** The server's note, plus the client's explanation of a contradicted count. */
  note: string | null;
}

/** One employment row from `GET /api/bots/{name}/companies`. */
export interface BotCompanyRow {
  company_id: string;
  name: string;
  archetype: string;
  /** Company state, verbatim. */
  state: string;
  created_at: string | null;
  /** The full employment record, mapped verbatim. */
  employment: Record<string, unknown>;
  /** `null` when the employment's `role_id` dangles — never a stub. */
  role: Record<string, unknown> | null;
  /** `null` when the employment's `unit_id` dangles — never a stub. */
  unit: Record<string, unknown> | null;
}

export interface BotCompanies {
  bot: string;
  /** `null` when the Gateway sent no employment list at all. */
  companies: BotCompanyRow[] | null;
  companies_checked: number | null;
  note: string | null;
}

/** The canonical DM thread plus its inbox summary, from `GET .../chat`. */
export interface BotChatHistory {
  bot_name: string | null;
  /** `null` when the server omitted the canonical id. */
  canonical_thread_id: string | null;
  unread_count: number | null;
  /** `null` when the Gateway sent no message list at all. */
  recent: BotInboxMessage[] | null;
}

/** One organisational event from `GET /api/bots/events`. */
export interface BotOrgEvent {
  event_type?: string;
  actor?: string;
  target?: string;
  created_at?: string | number;
  [key: string]: unknown;
}

export interface BotOrgEvents {
  /** `null` when the Gateway sent no event list at all. */
  events: BotOrgEvent[] | null;
  /** The server's own count of matching rows, `null` when it omitted it. */
  count: number | null;
  /** `true` when `count === events.length` — the two are separate facts. */
  complete: boolean | null;
}

/**
 * `GET /api/bots/{name}/performance`, mapped on the route's real keys.
 *
 * The key names here are load-bearing. `alpha.bots.performance` returns
 * `completed_runs` / `failed_runs` / `avg_duration_seconds` — *not*
 * `completed` / `failed` / `avg_duration_sec` — so a mapper using the plausible
 * names would render four permanently "not reported" rows over a payload that
 * carried every value. Wrong-key reads fail closed into a confident claim the
 * server sent nothing, which is the opposite of this page's job.
 *
 * `basis` is rendered beside the numbers on purpose: the route reports
 * `total_runs: 0` and `avg_duration_seconds: 0.0` for a bot that has never
 * run, with `basis: "no recorded runs - unverified"`. The zero is real, and
 * only the server's own sentence keeps it from reading as a measured idle run
 * history.
 */
export interface BotPerformance {
  bot_name: string | null;
  display_name: string | null;
  role: string | null;
  department: string | null;
  /** `null` while unmeasured — never coerced to `0` or to a perfect `1.0`. */
  reputation_score: number | null;
  /** The server's own tier word, verbatim; `null` when there is no score. */
  reputation_tier: string | null;
  success_rate_percent: number | null;
  basis: string | null;
  total_runs: number | null;
  completed_runs: number | null;
  failed_runs: number | null;
  avg_duration_seconds: number | null;
}

/** One flat graph node from `GET /api/bots/organization-chart`. */
export interface BotOrgNode {
  id: string;
  label: string;
  role: string;
  department: string;
  status: string;
}

/**
 * This bot's place in `GET /api/bots/organization-chart`.
 *
 * The chart's top level is `{departments, tree, graph, total_bots}` — there is
 * no top-level `department` / `reports_to` key, so reading those would render
 * two permanently-absent rows over a chart that holds the answer nested in a
 * node. The one fact here that appears nowhere else is **who reports to this
 * bot**: `reports_to` is on the profile, but its subordinates are not.
 */
export interface BotOrgPosition {
  /** `null` when the chart carries no node for this bot (archived bots are excluded). */
  node: BotOrgNode | null;
  /** Whether the bot sits at the top of `tree`; `null` when the tree held no entry for it. */
  is_root: boolean | null;
  /** Names reporting directly to this bot; `null` when the tree did not say. */
  direct_reports: string[] | null;
  /** Bots on the installation the chart counted; `null` when omitted. */
  total_bots: number | null;
}

/**
 * Read a list honestly: `null` when the key is absent or not an array, so
 * "the Gateway sent no list" stays distinguishable from "the list is empty".
 */
const asList = <T>(v: unknown): T[] | null => (Array.isArray(v) ? (v as T[]) : null);

function reasonOf(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  return String(error);
}

/** A transport failure as the operator needs to read it: status plus the server's own words. */
export interface TypedFailure {
  /** The HTTP status when the failure was an HTTP answer; `null` for a network or local error. */
  status: number | null;
  message: string;
}

/**
 * Read a caught error without assuming its class.
 *
 * `apiFetch` rejects with `ApiClientError` (an `Error` carrying `status` and the
 * server's `detail`). Reading those two fields here keeps the typed 422/409 the
 * Gateway sent available to the panel, while a plain `Error` or a thrown string
 * still yields a sentence. Never invents a status.
 */
export function typedFailure(error: unknown): TypedFailure {
  if (error instanceof Error) {
    // `in` narrowing keeps this assertion-free: ApiClientError carries these
    // fields, a plain Error does not, and anything else reads as absent.
    const statusValue = "status" in error ? error.status : null;
    const status =
      typeof statusValue === "number" && Number.isInteger(statusValue) && statusValue >= 100
        ? statusValue
        : null;
    const detailValue = "detail" in error ? error.detail : null;
    const detail = typeof detailValue === "string" && detailValue !== "" ? detailValue : null;
    return { status, message: detail ?? error.message };
  }
  if (typeof error === "string" && error !== "") return { status: null, message: error };
  return { status: null, message: "The action could not be completed." };
}

/**
 * Load one bot's full detail, per-section.
 *
 * Every section is settled independently with `Promise.allSettled`: a failing
 * inbox read must not blank the performance panel. Each rejection is converted
 * into an `error` state carrying the server's reason so the page can show *why*
 * a section is empty instead of implying the bot has nothing there.
 *
 * The two fleet-wide reads (`/bots/working`, `/bots/kill-switch`) are issued
 * alongside the per-bot ones rather than folded into them: they answer a
 * different question and 503 on a `database.backend: memory` deployment, where
 * the per-bot reads still work.
 */
export async function fetchBotDetail(name: string): Promise<BotDetailBundle> {
  const key = encodeURIComponent(name);

  // `apiFetch` resolves a `Response`, so each body is parsed here. A non-2xx
  // already rejected inside the client with the server's reason, so `.json()`
  // here only runs on a real success envelope.
  const json = (path: string) =>
    apiFetch(path).then((res) => res.json() as Promise<Record<string, unknown>>);

  const [
    profile,
    performance,
    inbox,
    chat,
    fleetHealth,
    organization,
    projects,
    groups,
    companies,
    working,
    events,
    capabilities,
    routines,
    pause,
    memory,
    skills,
  ] = await Promise.allSettled([
    // The profile route carries more than the `BotProfile` projection
    // (`normalizeBot` drops the record id, the concurrency cap and the
    // budget). Those extras are kept from the same answer rather than
    // re-read.
    json(`/bots/${key}`).then((raw) => ({
      profile: normalizeBot(raw),
      extras: normalizeRouteExtras(raw),
    })),
    json(`/bots/${key}/performance`).then(normalizePerformance),
    // The inbox route defaults `unread_only` to true, so a bare read lists
    // ONLY unread mail and the section can never show read history. Ask for
    // the full inbox; `unread_count` in the answer still reports unread.
    json(`/bots/${key}/inbox?unread_only=false`).then(normalizeInbox),
    json(`/bots/${key}/chat`).then(normalizeChat),
    json("/bots/health/overview").then(normalizeHealthOverview),
    json("/bots/organization-chart").then((raw) => normalizeOrgPosition(raw, name)),
    json(`/bots/${key}/projects`).then(normalizeProjects),
    json(`/bots/${key}/groups`).then(normalizeGroups),
    json(`/bots/${key}/companies`).then(normalizeCompanies),
    json("/bots/working").then(normalizeWorkReport),
    json(`/bots/events?actor=${key}&limit=50`).then(normalizeEvents),
    json(`/bots/${key}/capabilities`).then(normalizeCapabilityScope),
    json(`/bots/${key}/routines`).then(normalizeBotRoutines),
    fetchPauseState().then((result) => {
      // `ReadResult` and `DetailState` carry the same two states under
      // different names; converting here keeps one vocabulary on this page
      // and lets `fetchPauseState`'s *resolve-with-a-refusal* contract
      // (`ok: false`) reach the same error branch a rejection would.
      if (!result.ok) throw new Error(result.error);
      return result.value;
    }),
    // The bot's own memory scope: items (every tier) and live semantic
    // facts, with the scope declaration and its storage key.
    json(`/bots/${key}/memory`).then(normalizeBotMemory),
    // The skills workspace: catalog selections and skills authored in the
    // bot's own workspace, each with an honest state.
    json(`/bots/${key}/skills`).then(normalizeBotSkills),
  ]);

  const settle = <T>(result: PromiseSettledResult<T>): DetailState<T> =>
    result.status === "fulfilled"
      ? { state: "ok", value: result.value }
      : { state: "error", reason: reasonOf(result.reason) };

  return {
    profile:
      profile.status === "fulfilled"
        ? { state: "ok", value: profile.value.profile }
        : { state: "error", reason: reasonOf(profile.reason) },
    bot_limits: profile.status === "fulfilled" ? profile.value.extras : null,
    performance: settle(performance),
    inbox: settle(inbox),
    chat: settle(chat),
    fleetHealth: settle(fleetHealth),
    organization: settle(organization),
    projects: settle(projects),
    groups: settle(groups),
    companies: settle(companies),
    working: settle(working),
    events: settle(events),
    capabilities: settle(capabilities),
    routines: settle(routines),
    pause: settle(pause),
    memory: settle(memory),
    skills: settle(skills),
  };
}

/**
 * One read of the org-event log for one bot (`GET /api/bots/events?actor=`).
 *
 * The detail page polls this on its own so a running bot's log stays live
 * without re-running the whole fan-out every tick.
 */
export async function fetchBotEvents(name: string): Promise<BotOrgEvents> {
  const key = encodeURIComponent(name);
  const res = await apiFetch(`/bots/events?actor=${key}&limit=50`);
  return normalizeEvents((await res.json()) as Record<string, unknown>);
}

/** Map `GET /api/bots/{name}/inbox` onto a typed shape (exported for tests). */
export function normalizeInbox(raw: Record<string, unknown>): BotInbox {
  const messages = Array.isArray(raw["messages"]) ? (raw["messages"] as BotInboxMessage[]) : [];
  return {
    messages,
    unread_count: optNum(raw["unread_count"]),
  };
}

/** Map `GET /api/bots/{name}/chat` onto a typed shape (exported for tests). */
export function normalizeChat(raw: Record<string, unknown>): BotChatHistory {
  return {
    bot_name: optStr(raw["bot_name"]),
    canonical_thread_id: optStr(raw["canonical_thread_id"]),
    unread_count: optNum(raw["unread_count"]),
    recent: asList<BotInboxMessage>(raw["recent"]),
  };
}

function normalizeUnreadable(raw: unknown): BotUnreadableRow[] | null {
  const list = asList<unknown>(raw);
  if (list === null) return null;
  return list.map((row) => {
    const obj = asRecord(row) ?? {};
    return {
      id: optStr(obj["id"]) ?? "",
      name: optStr(obj["name"]) ?? "",
      reason: optStr(obj["reason"]) ?? "",
    };
  });
}

/** Map `GET /api/bots/{name}/projects` (exported for tests). */
export function normalizeProjects(raw: Record<string, unknown>): BotProjects {
  const list = asList<unknown>(raw["projects"]);
  return {
    bot: optStr(raw["bot"]) ?? "",
    projects:
      list === null
        ? null
        : list.map((row) => {
            const obj = asRecord(row) ?? {};
            return {
              id: optStr(obj["id"]) ?? "",
              name: optStr(obj["name"]) ?? "",
              status: optStr(obj["status"]) ?? "",
              role: optStr(obj["role"]) ?? "",
              member_status: optStr(obj["member_status"]) ?? "",
              updated_at: optStr(obj["updated_at"]),
            };
          }),
    unreadable: normalizeUnreadable(raw["unreadable"]),
    memory_scoped: optStr(raw["memory_scoped"]),
    memory_note: optStr(raw["memory_note"]),
  };
}

/** Map `GET /api/bots/{name}/groups` (exported for tests). */
export function normalizeGroups(raw: Record<string, unknown>): BotGroups {
  // The Rust route puts membership rows under `data` and leaves `rooms` empty;
  // older Gateway builds used `rooms`. Accept either so the group section is
  // never blank merely because of an envelope difference. An empty array is a
  // real answer, not a missing one, so `??` is wrong here: the non-empty list
  // wins, and only when both are empty (or absent) is the answer empty/unread.
  const rooms = asList<unknown>(raw["rooms"]);
  const data = asList<unknown>(raw["data"]);
  const list = data && data.length > 0 ? data : rooms && rooms.length > 0 ? rooms : (rooms ?? data);
  // The Rust route answers a literal `rooms_checked: 0` while filling `data`.
  // A checked count below the memberships it just listed cannot describe the
  // check that produced them, so it is not rendered as a measurement: the
  // server's number is kept only when it can be true.
  const reportedChecked = optNum(raw["rooms_checked"]);
  const checkedContradicted =
    reportedChecked !== null && list !== null && reportedChecked < list.length;
  const serverNote = optStr(raw["note"]);
  const note = checkedContradicted
    ? [
        serverNote,
        `The Gateway reported ${reportedChecked} group${reportedChecked === 1 ? "" : "s"} checked while listing ${
          list.length
        } membership${list.length === 1 ? "" : "s"}; the checked count is shown as unreported because the two disagree.`,
      ]
        .filter((part): part is string => Boolean(part))
        .join(" ")
    : serverNote;
  return {
    bot: optStr(raw["bot"]) ?? "",
    rooms:
      list === null
        ? null
        : list.map((row) => {
            const obj = asRecord(row) ?? {};
            return {
              name: optStr(obj["name"]) ?? "",
              room_id: optStr(obj["room_id"]) ?? "",
              project_id: optStr(obj["project_id"]),
              mode: optStr(obj["mode"]) ?? "",
              lifecycle: optStr(obj["lifecycle"]) ?? "",
              origins: asList<string>(obj["origins"]) ?? [],
              effective: optBool(obj["effective"]) ?? false,
              direct_count: optNum(obj["direct_count"]),
              effective_count: optNum(obj["effective_count"]),
              parent_count: optNum(obj["parent_count"]),
              path: asList<string>(obj["path"]) ?? [],
            };
          }),
    unreadable: normalizeUnreadable(raw["unreadable"]),
    rooms_checked: checkedContradicted ? null : reportedChecked,
    note,
  };
}

/** Map `GET /api/bots/{name}/companies` (exported for tests). */
export function normalizeCompanies(raw: Record<string, unknown>): BotCompanies {
  const list = asList<unknown>(raw["companies"]);
  return {
    bot: optStr(raw["bot"]) ?? "",
    companies:
      list === null
        ? null
        : list.map((row) => {
            const obj = asRecord(row) ?? {};
            return {
              company_id: optStr(obj["company_id"]) ?? "",
              name: optStr(obj["name"]) ?? "",
              archetype: optStr(obj["archetype"]) ?? "",
              state: optStr(obj["state"]) ?? "",
              created_at: optStr(obj["created_at"]),
              employment: asRecord(obj["employment"]) ?? {},
              role: asRecord(obj["role"]),
              unit: asRecord(obj["unit"]),
            };
          }),
    companies_checked: optNum(raw["companies_checked"]),
    note: optStr(raw["note"]),
  };
}

/** Map `GET /api/bots/events` (exported for tests). */
export function normalizeEvents(raw: Record<string, unknown>): BotOrgEvents {
  const list = asList<unknown>(raw["events"]);
  const count = optNum(raw["count"]);
  return {
    events: list === null ? null : (list as BotOrgEvent[]),
    count,
    // The server's `count` is its own `len(events)`, so a mismatch is real
    // information (a newer Gateway may count what it filtered) rather than
    // something to paper over.
    complete: list === null || count === null ? null : count === list.length,
  };
}

/** Map `GET /api/bots/{name}/performance` (exported for tests). */
export function normalizePerformance(raw: Record<string, unknown>): BotPerformance {
  return {
    bot_name: optStr(raw["bot_name"]),
    display_name: optStr(raw["display_name"]),
    role: optStr(raw["role"]),
    department: optStr(raw["department"]),
    reputation_score: optNum(raw["reputation_score"]),
    reputation_tier: optStr(raw["reputation_tier"]),
    success_rate_percent: optNum(raw["success_rate_percent"]),
    basis: optStr(raw["basis"]),
    total_runs: optNum(raw["total_runs"]),
    completed_runs: optNum(raw["completed_runs"]),
    failed_runs: optNum(raw["failed_runs"]),
    avg_duration_seconds: optNum(raw["avg_duration_seconds"]),
  };
}

/* ---------------------------------------------------------------------- */
/* Memory (`GET/DELETE /api/bots/{name}/memory`, recall)                    */
/* ---------------------------------------------------------------------- */

/** One live semantic fact from the memory read. */
export interface BotMemoryFact {
  id: string | null;
  scope: string | null;
  tier: string | null;
  subject: string | null;
  predicate: string | null;
  object: string | null;
  content: string | null;
  /** The server's state word, verbatim (`asserted` / `supported` / …). */
  state: string | null;
  confidence: number | null;
  created_at: string | null;
  updated_at: string | null;
  superseded_by: string | null;
}

/** One memory item (any tier) from the memory read. */
export interface BotMemoryItem {
  id: string | null;
  kind: string | null;
  memory_type: string | null;
  scope: string | null;
  content: string | null;
  summary: string | null;
  tags: string[];
  state: string | null;
  confidence: number | null;
}

/**
 * `GET /api/bots/{name}/memory` - the bot's own memory scope.
 *
 * `scope.declared` is the variant the profile resolves to (`bot`,
 * `project:<id>`, `shared:<name>` or `workspace`), `scope.key` the storage key
 * it expands to, and `scope.source` whether the variant was declared or is the
 * private default. Counts are the server's: `item_count` is a real COUNT (null
 * only if the route omitted it), while the fact count is not measured at all
 * today and travels as `facts_count_basis` instead of a fabricated zero.
 */
export interface BotMemory {
  bot_id: string | null;
  bot_name: string | null;
  declared: string | null;
  key: string | null;
  source: string | null;
  items: BotMemoryItem[] | null;
  item_count: number | null;
  items_returned: number | null;
  items_limit: number | null;
  items_truncated: boolean | null;
  facts: BotMemoryFact[] | null;
  facts_returned: number | null;
  facts_limit: number | null;
  facts_truncated: boolean | null;
  facts_count: number | null;
  facts_count_basis: string | null;
}

function memoryItemFrom(value: unknown): BotMemoryItem {
  const row = asRecord(value) ?? {};
  return {
    id: optStr(row["id"]),
    kind: optStr(row["kind"]),
    memory_type: optStr(row["memory_type"]),
    scope: optStr(row["scope"]),
    content: optStr(row["content"]),
    summary: optStr(row["summary"]),
    tags: stringList(row["tags"]),
    state: optStr(row["state"]),
    confidence: optNum(row["confidence"]),
  };
}

function memoryFactFrom(value: unknown): BotMemoryFact {
  const row = asRecord(value) ?? {};
  return {
    id: optStr(row["id"]),
    scope: optStr(row["scope"]),
    tier: optStr(row["tier"]),
    subject: optStr(row["subject"]),
    predicate: optStr(row["predicate"]),
    object: optStr(row["object"]),
    content: optStr(row["content"]),
    state: optStr(row["state"]),
    confidence: optNum(row["confidence"]),
    created_at: optStr(row["created_at"]),
    updated_at: optStr(row["updated_at"]),
    superseded_by: optStr(row["superseded_by"]),
  };
}

/** Map `GET /api/bots/{name}/memory` (exported for tests). */
export function normalizeBotMemory(raw: Record<string, unknown>): BotMemory {
  const bot = asRecord(raw["bot"]) ?? {};
  const scope = asRecord(raw["scope"]) ?? {};
  const items = asRecord(raw["items"]) ?? {};
  const facts = asRecord(raw["facts"]) ?? {};
  return {
    bot_id: optStr(bot["id"]),
    bot_name: optStr(bot["name"]),
    declared: optStr(scope["declared"]),
    key: optStr(scope["key"]),
    source: optStr(scope["source"]),
    items: mapList(items["data"], memoryItemFrom),
    item_count: optNum(items["count"]),
    items_returned: optNum(items["returned"]),
    items_limit: optNum(items["limit"]),
    items_truncated: optBool(items["truncated"]),
    facts: mapList(facts["data"], memoryFactFrom),
    facts_returned: optNum(facts["returned"]),
    facts_limit: optNum(facts["limit"]),
    facts_truncated: optBool(facts["truncated"]),
    facts_count: optNum(facts["count"]),
    facts_count_basis: optStr(facts["count_basis"]),
  };
}

/** One hit of a recall run. */
export interface BotRecallHit {
  id: string | null;
  /** The tier that answered; `null` when that tier's row carries no tier field. */
  tier: string | null;
  content: string | null;
  state: string | null;
  confidence: number | null;
}

export interface BotRecallResult {
  query: string;
  /** `null` when the answer carried no hit list at all. */
  hits: BotRecallHit[] | null;
  tiers: string[] | null;
  count: number | null;
}

/** Map `POST /memory/cognitive/recall` (exported for tests). */
export function normalizeRecall(raw: Record<string, unknown>, query: string): BotRecallResult {
  return {
    query,
    hits: mapList(raw["hits"], (value): BotRecallHit => {
      const row = asRecord(value) ?? {};
      return {
        id: optStr(row["id"]),
        tier: optStr(row["tier"]),
        content: optStr(row["content"]),
        state: optStr(row["state"]),
        confidence: optNum(row["confidence"]),
      };
    }),
    tiers: asStringList(raw["tiers"]),
    count: optNum(raw["count"]),
  };
}

/**
 * Recall inside the bot's own memory scope.
 *
 * The scope is the key the bot memory read reported (`bot:<id>`,
 * `project:<id>`, …): the same scope a bot-mode turn writes to, so this search
 * can never surface another scope's rows as this bot's.
 */
export async function recallBotMemory(
  scope: string,
  query: string,
  limit = 10,
): Promise<BotRecallResult> {
  const res = await apiFetch("/memory/cognitive/recall", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ query, limit, scope }),
  });
  return normalizeRecall((await res.json()) as Record<string, unknown>, query);
}

/** What the server said it cleared. */
export interface BotMemoryCleared {
  cleared: number | null;
  scope: string | null;
  declared: string | null;
  tiers: Array<{ tier: string; cleared: number | null }> | null;
}

/** Map the `DELETE /api/bots/{name}/memory` answer (exported for tests). */
export function normalizeClearedMemory(raw: Record<string, unknown>): BotMemoryCleared {
  return {
    cleared: optNum(raw["cleared"]),
    scope: optStr(raw["scope"]),
    declared: optStr(raw["declared"]),
    tiers: mapList(raw["tiers"], (value) => {
      const row = asRecord(value) ?? {};
      return { tier: optStr(row["tier"]) ?? "unknown tier", cleared: optNum(row["cleared"]) };
    }),
  };
}

/**
 * Clear the bot's own memory scope. Destructive and irreversible, so the
 * caller must supply the bot's id or name as `confirm` (the server refuses
 * anything else), and the UI must ask through a confirmation first.
 */
export async function clearBotMemory(name: string, confirm: string): Promise<BotMemoryCleared> {
  const res = await apiFetch(`/bots/${encodeURIComponent(name)}/memory`, {
    method: "DELETE",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ confirm }),
  });
  return normalizeClearedMemory((await res.json()) as Record<string, unknown>);
}

/* ---------------------------------------------------------------------- */
/* Skills (`GET /api/bots/{name}/skills`)                                   */
/* ---------------------------------------------------------------------- */

/** One catalog-selected or authored skill row. */
export interface BotSkillRow {
  name: string | null;
  /** `enabled` / `disabled` / `missing` for catalog picks; authored state otherwise. */
  state: string | null;
  description: string | null;
  path: string | null;
  installed: boolean | null;
  catalog_enabled: boolean | null;
}

/** One pending skill-library proposal. */
export interface BotSkillPending {
  id: string | null;
  action: string | null;
  name: string | null;
  reason: string | null;
  created_at: string | null;
}

/**
 * `GET /api/bots/{name}/skills` - the two sections the Skills tab renders.
 *
 * `unrestricted` means the bot has no stored selection, so every catalog skill
 * is loadable and `selected` is `null` (the route sends no list) - not an empty
 * selection.
 */
export interface BotSkillsWorkspace {
  bot_id: string | null;
  bot: string | null;
  workspace: string | null;
  unrestricted: boolean | null;
  selected: BotSkillRow[] | null;
  authored: BotSkillRow[] | null;
  pending: BotSkillPending[] | null;
}

function skillRowFrom(value: unknown): BotSkillRow {
  const row = asRecord(value) ?? {};
  return {
    name: optStr(row["name"]),
    state: optStr(row["state"]),
    description: optStr(row["description"]),
    path: optStr(row["path"]),
    installed: optBool(row["installed"]),
    catalog_enabled: optBool(row["catalog_enabled"]),
  };
}

/** Map `GET /api/bots/{name}/skills` (exported for tests). */
export function normalizeBotSkills(raw: Record<string, unknown>): BotSkillsWorkspace {
  return {
    bot_id: optStr(raw["bot_id"]),
    bot: optStr(raw["bot"]),
    workspace: optStr(raw["workspace"]),
    unrestricted: optBool(raw["unrestricted"]),
    selected: mapList(raw["selected"], skillRowFrom),
    authored: mapList(raw["authored"], skillRowFrom),
    pending: mapList(raw["pending"], (value) => {
      const row = asRecord(value) ?? {};
      return {
        id: optStr(row["id"]),
        action: optStr(row["action"]),
        name: optStr(row["name"]),
        reason: optStr(row["reason"]),
        created_at: optStr(row["created_at"]),
      };
    }),
  };
}

/* ---------------------------------------------------------------------- */
/* Learning (`/api/bots/{bot_id}/learning/*`)                              */
/* ---------------------------------------------------------------------- */

/**
 * How many rows one learning read asks for.
 *
 * Mirrors the Rust route's own `DEFAULT_LIMIT` (200). The route keeps the
 * NEWEST rows when a partition is larger, so a page of exactly this many rows
 * is a cap, not the whole ledger - the panel says so instead of implying the
 * count is complete.
 */
export const LEARNING_READ_LIMIT = 200;

/** The stored verdict of one evaluation (`EvaluationView`). */
export interface BotLearningEvaluation {
  score: number | null;
  passed: boolean | null;
  reasons: string | null;
}

/** One proposal as `ProposalView` answers it. */
export interface BotLearningProposal {
  id: string | null;
  bot_id: string | null;
  name: string | null;
  body: string | null;
  /** `pending` / `evaluated` / `rejected` / `promoted`, verbatim. */
  state: string | null;
  evaluation: BotLearningEvaluation | null;
  evidence: string | null;
  confidence: number | null;
  salience: number | null;
}

/** One revision as `RevisionView` answers it. */
export interface BotLearningRevision {
  id: string | null;
  bot_id: string | null;
  name: string | null;
  version: number | null;
  body: string | null;
  proposal_id: string | null;
  /** The revision a rollback restored; `null` for a promotion. */
  rolled_back_from: number | null;
}

/** One entry of the bot's timeline, as the Learning tab renders it. */
export interface BotLearningTimelineEvent {
  bot_id: string | null;
  actor: string | null;
  at: string | null;
  /** `proposed` / `evaluated` / `rejected` / `promoted` / `rolled_back`, verbatim. */
  state: string | null;
  outcome: string | null;
  proposal_id: string | null;
  skill: string | null;
  revision: number | null;
}

/** `GET /api/bots/{bot_id}/learning/proposals` - rows plus the server's count. */
export interface BotLearningProposals {
  bot_id: string | null;
  /** `null` when the Gateway sent no list at all. */
  proposals: BotLearningProposal[] | null;
  count: number | null;
}

/** `GET /api/bots/{bot_id}/learning/timeline` - events plus the server's count. */
export interface BotLearningTimeline {
  bot_id: string | null;
  /** `null` when the Gateway sent no list at all. */
  events: BotLearningTimelineEvent[] | null;
  count: number | null;
}

/** One skill's currently active revision. */
export interface BotLearningActiveVersion {
  skill: string;
  version: number | null;
  body: string | null;
}

/** `GET /api/bots/{bot_id}/learning/ledger` - the whole partition. */
export interface BotLearningLedger {
  bot_id: string | null;
  proposals: BotLearningProposal[] | null;
  revisions: BotLearningRevision[] | null;
  /** The `active` + `active_body` maps joined into rows; `null` when neither was sent. */
  active: BotLearningActiveVersion[] | null;
  timeline: BotLearningTimelineEvent[] | null;
}

function evaluationFrom(value: unknown): BotLearningEvaluation | null {
  const row = asRecord(value);
  if (row === null) return null;
  return {
    score: optNum(row["score"]),
    passed: optBool(row["passed"]),
    reasons: optStr(row["reasons"]),
  };
}

function learningProposalFrom(value: unknown): BotLearningProposal {
  const row = asRecord(value) ?? {};
  return {
    id: optStr(row["id"]),
    bot_id: optStr(row["bot_id"]),
    name: optStr(row["name"]),
    body: optStr(row["body"]),
    state: optStr(row["state"]),
    evaluation: evaluationFrom(row["evaluation"]),
    evidence: optStr(row["evidence"]),
    confidence: optNum(row["confidence"]),
    salience: optNum(row["salience"]),
  };
}

function learningRevisionFrom(value: unknown): BotLearningRevision {
  const row = asRecord(value) ?? {};
  return {
    id: optStr(row["id"]),
    bot_id: optStr(row["bot_id"]),
    name: optStr(row["name"]),
    version: optNum(row["version"]),
    body: optStr(row["body"]),
    proposal_id: optStr(row["proposal_id"]),
    rolled_back_from: optNum(row["rolled_back_from"]),
  };
}

function learningEventFrom(value: unknown): BotLearningTimelineEvent {
  const row = asRecord(value) ?? {};
  return {
    bot_id: optStr(row["bot_id"]),
    actor: optStr(row["actor"]),
    at: optStr(row["at"]),
    state: optStr(row["state"]),
    outcome: optStr(row["outcome"]),
    proposal_id: optStr(row["proposal_id"]),
    skill: optStr(row["skill"]),
    revision: optNum(row["revision"]),
  };
}

/**
 * Join the ledger's `active` (skill -> version) and `active_body`
 * (skill -> body) maps into one row per skill.
 *
 * `null` only when NEITHER map was sent: a skill present in one map alone is a
 * real row with the other half unreported, never a dropped row.
 */
function learningActive(activeRaw: unknown, bodyRaw: unknown): BotLearningActiveVersion[] | null {
  const active = asRecord(activeRaw);
  const bodies = asRecord(bodyRaw);
  if (active === null && bodies === null) return null;
  const skills = [...new Set([...Object.keys(active ?? {}), ...Object.keys(bodies ?? {})])].sort();
  return skills.map((skill) => ({
    skill,
    version: active === null ? null : optNum(active[skill]),
    body: bodies === null ? null : optStr(bodies[skill]),
  }));
}

/** Map `GET /api/bots/{bot_id}/learning/proposals` (exported for tests). */
export function normalizeLearningProposals(raw: Record<string, unknown>): BotLearningProposals {
  return {
    bot_id: optStr(raw["bot_id"]),
    proposals: mapList(raw["proposals"], learningProposalFrom),
    count: optNum(raw["count"]),
  };
}

/** Map `GET /api/bots/{bot_id}/learning/timeline` (exported for tests). */
export function normalizeLearningTimeline(raw: Record<string, unknown>): BotLearningTimeline {
  return {
    bot_id: optStr(raw["bot_id"]),
    events: mapList(raw["timeline"], learningEventFrom),
    count: optNum(raw["count"]),
  };
}

/** Map `GET /api/bots/{bot_id}/learning/ledger` (exported for tests). */
export function normalizeLearningLedger(raw: Record<string, unknown>): BotLearningLedger {
  return {
    bot_id: optStr(raw["bot_id"]),
    proposals: mapList(raw["proposals"], learningProposalFrom),
    revisions: mapList(raw["revisions"], learningRevisionFrom),
    active: learningActive(raw["active"], raw["active_body"]),
    timeline: mapList(raw["timeline"], learningEventFrom),
  };
}

/** The bot learning route family's base path. */
const learningPath = (botId: string): string => `/bots/${encodeURIComponent(botId)}/learning`;

/** Read this bot's proposals (`GET .../learning/proposals`). */
export async function fetchBotLearningProposals(
  botId: string,
  limit = LEARNING_READ_LIMIT,
): Promise<BotLearningProposals> {
  const res = await apiFetch(`${learningPath(botId)}/proposals?limit=${limit}`);
  return normalizeLearningProposals((await res.json()) as Record<string, unknown>);
}

/** Read this bot's timeline (`GET .../learning/timeline`). */
export async function fetchBotLearningTimeline(
  botId: string,
  limit = LEARNING_READ_LIMIT,
): Promise<BotLearningTimeline> {
  const res = await apiFetch(`${learningPath(botId)}/timeline?limit=${limit}`);
  return normalizeLearningTimeline((await res.json()) as Record<string, unknown>);
}

/** Read this bot's whole partition (`GET .../learning/ledger`). */
export async function fetchBotLearningLedger(botId: string): Promise<BotLearningLedger> {
  const res = await apiFetch(`${learningPath(botId)}/ledger`);
  return normalizeLearningLedger((await res.json()) as Record<string, unknown>);
}

/** One evaluation verdict the operator submits. */
export interface BotLearningVerdict {
  score: number;
  passed: boolean;
  reasons: string;
}

async function learningPost<T>(
  path: string,
  body: Record<string, unknown>,
  map: (raw: Record<string, unknown>) => T,
): Promise<T> {
  const res = await apiFetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  return map((await res.json()) as Record<string, unknown>);
}

/**
 * Store a verdict on one proposal (`POST .../proposals/{id}/evaluate`).
 *
 * A refusal (404 for another bot's proposal, 409 for an already-promoted one)
 * rejects with the server's typed text; the caller must render it, never a
 * locally-invented success.
 */
export async function evaluateBotLearningProposal(
  botId: string,
  proposalId: string,
  verdict: BotLearningVerdict,
): Promise<BotLearningProposal> {
  return learningPost(
    `${learningPath(botId)}/proposals/${encodeURIComponent(proposalId)}/evaluate`,
    { score: verdict.score, passed: verdict.passed, reasons: verdict.reasons },
    learningProposalFrom,
  );
}

/**
 * Promote an evaluated proposal (`POST .../proposals/{id}/promote`).
 *
 * An un-evaluated proposal is refused by the server with a 409 whose typed text
 * says it has not passed evaluation; that rejection is the answer to render.
 */
export async function promoteBotLearningProposal(
  botId: string,
  proposalId: string,
): Promise<BotLearningRevision> {
  return learningPost(
    `${learningPath(botId)}/proposals/${encodeURIComponent(proposalId)}/promote`,
    {},
    learningRevisionFrom,
  );
}

/** Restore an older revision as a new active one (`POST .../learning/rollback`). */
export async function rollbackBotLearningRevision(
  botId: string,
  skill: string,
  revision: number,
): Promise<BotLearningRevision> {
  return learningPost(`${learningPath(botId)}/rollback`, { skill, revision }, learningRevisionFrom);
}

/* ---------------------------------------------------------------------- */
/* Provider-key reference (`/api/admin/bots/{bot_id}/provider-key`)        */
/* ---------------------------------------------------------------------- */

/**
 * The provider-key REFERENCE stored on a bot: a provider id plus the NAME of a
 * configured secret. The route never returns key material, and nothing here
 * accepts any - the write body is `{provider, key_ref}` only.
 */
export interface BotProviderKeyReference {
  provider: string | null;
  key_ref: string | null;
}

/** One `GET/PUT/DELETE /api/admin/bots/{bot_id}/provider-key` answer. */
export interface BotProviderKey {
  bot_id: string | null;
  /** `configured` / `not_configured`, verbatim. */
  state: string | null;
  configured: boolean | null;
  reference: BotProviderKeyReference | null;
  /** Whether the referenced key currently exists in the provider-key store. */
  resolvable: boolean | null;
  secret_store_available: boolean | null;
  secret_store_repository: string | null;
  /** The server's sentence for `not_configured`; `null` otherwise. */
  reason: string | null;
  /** Only on a DELETE answer: whether a stored reference was actually removed. */
  cleared: boolean | null;
}

/** Map one provider-key answer (exported for tests). */
export function normalizeBotProviderKey(raw: Record<string, unknown>): BotProviderKey {
  const reference = asRecord(raw["reference"]);
  const store = asRecord(raw["secret_store"]);
  return {
    bot_id: optStr(raw["bot_id"]),
    state: optStr(raw["state"]),
    configured: optBool(raw["configured"]),
    reference:
      reference === null
        ? null
        : { provider: optStr(reference["provider"]), key_ref: optStr(reference["key_ref"]) },
    resolvable: optBool(raw["resolvable"]),
    secret_store_available: store === null ? null : optBool(store["available"]),
    secret_store_repository: store === null ? null : optStr(store["repository"]),
    reason: optStr(raw["reason"]),
    cleared: optBool(raw["cleared"]),
  };
}

const providerKeyPath = (botId: string): string =>
  `/admin/bots/${encodeURIComponent(botId)}/provider-key`;

/** Read the bot's stored provider-key reference. */
export async function fetchBotProviderKey(botId: string): Promise<BotProviderKey> {
  const res = await apiFetch(providerKeyPath(botId));
  return normalizeBotProviderKey((await res.json()) as Record<string, unknown>);
}

/**
 * Point the bot at a configured provider key by NAME.
 *
 * An unknown provider is a 422 whose body names the configured providers; the
 * caller renders that refusal (with its status) instead of claiming a save.
 */
export async function setBotProviderKey(
  botId: string,
  provider: string,
  keyRef: string,
): Promise<BotProviderKey> {
  const res = await apiFetch(providerKeyPath(botId), {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ provider, key_ref: keyRef }),
  });
  return normalizeBotProviderKey((await res.json()) as Record<string, unknown>);
}

/** Remove the bot's provider-key reference (the secret itself is untouched). */
export async function clearBotProviderKey(botId: string): Promise<BotProviderKey> {
  const res = await apiFetch(providerKeyPath(botId), { method: "DELETE" });
  return normalizeBotProviderKey((await res.json()) as Record<string, unknown>);
}

/* ---------------------------------------------------------------------- */
/* Channel bindings (`GET /channels` + `GET /channels/{channel}/bind-bot`)  */
/* ---------------------------------------------------------------------- */

/**
 * How many channels one Access read probes for a bot binding.
 *
 * The bind-bot route is keyed by channel, so finding "which channels answer as
 * this bot" costs one read per channel. The cap is disclosed in the panel; a
 * roster above it is marked as capped rather than silently shortened.
 */
export const CHANNEL_BINDING_READ_CAP = 25;

/** One row of the channel roster (`GET /channels`). */
export interface ChannelRosterRow {
  name: string;
  enabled: boolean | null;
  status: string | null;
}

/**
 * Read the channel roster tolerantly: the Rust route answers a map keyed by
 * channel id (`{channels: {slack: {enabled, state}}}`), older payloads an
 * array. Anything else is "no roster", never an invented channel.
 */
export function channelRoster(raw: Record<string, unknown>): ChannelRosterRow[] {
  const source = raw["channels"] ?? raw["data"] ?? raw;
  if (Array.isArray(source)) {
    return source.flatMap((entry) => {
      const row = asRecord(entry);
      const name = optStr(row?.["id"]) ?? optStr(row?.["name"]) ?? optStr(row?.["channel"]);
      if (!row || !name) return [];
      return [
        {
          name,
          enabled: optBool(row["enabled"]),
          status: optStr(row["state"]) ?? optStr(row["status"]),
        },
      ];
    });
  }
  const record = asRecord(source);
  if (record === null) return [];
  return Object.entries(record).flatMap(([key, entry]) => {
    const row = asRecord(entry);
    if (row === null) return [];
    return [
      {
        name: optStr(row["id"]) ?? key,
        enabled: optBool(row["enabled"]),
        status: optStr(row["state"]) ?? optStr(row["status"]),
      },
    ];
  });
}

/** One channel that answers as this bot (`GET /channels/{channel}/bind-bot`). */
export interface BotChannelBinding {
  channel: string;
  bot_id: string | null;
  enabled: boolean | null;
  status: string | null;
  default_thread_id: string | null;
  admin_principals: string[];
  /** `null` keeps the channel's current allowlist, so absent is not empty. */
  allowed_users: string[] | null;
  allowed_chats: string[] | null;
  user_allowed_commands: string[];
  updated_at: string | null;
}

/** Map one bind-bot answer; `null` when the channel has no binding at all. */
export function normalizeChannelBinding(
  roster: ChannelRosterRow,
  raw: Record<string, unknown>,
): BotChannelBinding | null {
  const binding = asRecord(raw["binding"]);
  if (binding === null) return null;
  return {
    channel: optStr(binding["channel"]) ?? roster.name,
    bot_id: optStr(binding["bot_id"]),
    enabled: roster.enabled,
    status: roster.status,
    default_thread_id: optStr(binding["default_thread_id"]),
    admin_principals: stringList(binding["admin_principals"]),
    allowed_users: asStringList(binding["allowed_users"]),
    allowed_chats: asStringList(binding["allowed_chats"]),
    user_allowed_commands: stringList(binding["user_allowed_commands"]),
    updated_at: optStr(binding["updated_at"]),
  };
}

/** The channel surface of one bot: its bindings, plus what could not be read. */
export interface BotChannels {
  roster_size: number;
  channels_checked: number;
  /** `true` when the roster exceeded {@link CHANNEL_BINDING_READ_CAP}. */
  capped: boolean;
  bindings: BotChannelBinding[];
  failures: BotUnreadableRow[];
}

/**
 * Find the channels bound to one bot.
 *
 * The Gateway has no "channels of a bot" route: bindings are stored per
 * channel, so this reads the roster and then each channel's binding. A
 * channel whose binding names another bot is not this bot's and is left out;
 * a channel that could not be read is a failure row with its reason, never
 * treated as "not bound".
 */
export async function fetchBotChannelBindings(botId: string): Promise<BotChannels> {
  const rosterRes = await apiFetch("/channels");
  const roster = channelRoster((await rosterRes.json()) as Record<string, unknown>);
  const capped = roster.length > CHANNEL_BINDING_READ_CAP;
  const probed = roster.slice(0, CHANNEL_BINDING_READ_CAP);
  const results = await Promise.allSettled(
    probed.map(async (row) => {
      const res = await apiFetch(`/channels/${encodeURIComponent(row.name)}/bind-bot`);
      return normalizeChannelBinding(row, (await res.json()) as Record<string, unknown>);
    }),
  );
  const bindings: BotChannelBinding[] = [];
  const failures: BotUnreadableRow[] = [];
  results.forEach((result, index) => {
    const row = probed[index];
    if (row === undefined) return;
    if (result.status === "rejected") {
      failures.push({ id: row.name, name: row.name, reason: reasonOf(result.reason) });
      return;
    }
    if (result.value !== null && result.value.bot_id === botId) bindings.push(result.value);
  });
  return {
    roster_size: roster.length,
    channels_checked: probed.length,
    capped,
    bindings,
    failures,
  };
}

/* ---------------------------------------------------------------------- */
/* Small list readers shared by the normalizers above                      */
/* ---------------------------------------------------------------------- */

/** Map a list value, keeping "not sent" (`null`) apart from "sent empty" (`[]`). */
function mapList<T>(value: unknown, map: (row: unknown) => T): T[] | null {
  const list = asList<unknown>(value);
  return list === null ? null : list.map(map);
}

/** A string list where an absent value is `[]` (for fields that are always a list). */
function stringList(value: unknown): string[] {
  return (asList<unknown>(value) ?? []).filter((row): row is string => typeof row === "string");
}

/** A string list where an absent value stays `null` (absent is not empty). */
function asStringList(value: unknown): string[] | null {
  const list = asList<unknown>(value);
  return list === null ? null : list.filter((row): row is string => typeof row === "string");
}

/** Depth-first search of the chart's `tree` for one bot, returning its node. */
function findTreeEntry(rows: unknown, key: string): Record<string, unknown> | null {
  if (!Array.isArray(rows)) return null;
  for (const row of rows) {
    const node = asRecord(row);
    if (node === null) continue;
    if (optStr(node["name"])?.trim().toLowerCase() === key) return node;
    const nested = findTreeEntry(node["subordinates"], key);
    if (nested !== null) return nested;
  }
  return null;
}

/** Map `GET /api/bots/organization-chart` onto this bot's position (exported for tests). */
export function normalizeOrgPosition(raw: Record<string, unknown>, name: string): BotOrgPosition {
  const key = name.trim().toLowerCase();

  const graph = asRecord(raw["graph"]);
  const nodes = graph === null ? null : asList<unknown>(graph["nodes"]);
  const graphNode =
    nodes === null
      ? null
      : (nodes
          .map(asRecord)
          .find((n) => n !== null && optStr(n?.["id"])?.trim().toLowerCase() === key) ?? null);

  // `tree` is root-first, so reaching the top-level array at all is what makes
  // the bot a root; finding it only after descending says the opposite.
  const top = asList<unknown>(raw["tree"]);
  const topNode =
    top === null
      ? null
      : (top
          .map(asRecord)
          .find((n) => n !== null && optStr(n?.["name"])?.trim().toLowerCase() === key) ?? null);
  const treeEntry = topNode ?? findTreeEntry(raw["tree"], key);

  const subs = treeEntry === null ? null : asList<unknown>(treeEntry["subordinates"]);
  const directReports =
    subs === null
      ? null
      : subs.map((row) => optStr(asRecord(row)?.["name"])).filter((n): n is string => n !== null);

  return {
    node:
      graphNode === null
        ? null
        : {
            id: optStr(graphNode["id"]) ?? "",
            label: optStr(graphNode["label"]) ?? "",
            role: optStr(graphNode["role"]) ?? "",
            department: optStr(graphNode["department"]) ?? "",
            status: optStr(graphNode["status"]) ?? "",
          },
    // A bot the chart omits entirely is neither a root nor a subordinate; both
    // readings would be guesses about a chart that never mentioned it.
    is_root: treeEntry === null ? null : topNode !== null,
    direct_reports: directReports,
    total_bots: optNum(raw["total_bots"]),
  };
}

/**
 * The kanban tasks assigned to this bot, filtered client-side.
 *
 * The board route is fleet-wide, so this is a *filter*, not a count: an
 * assignee string is compared exactly (case-insensitively) and nothing is
 * inferred from a missing `assignee`. A task the server left unassigned is
 * not this bot's task.
 */
export function kanbanTasksFor(tasks: KanbanTask[], botName: string): KanbanTask[] {
  const key = botName.trim().toLowerCase();
  if (!key) return [];
  return tasks.filter(
    (task) =>
      String(task.assignee ?? "")
        .trim()
        .toLowerCase() === key,
  );
}

/**
 * The runs currently attributed to this bot, or `null` when the run-store read
 * could not be taken at all.
 *
 * `reported: false` is the Gateway's own refusal (`database.backend: memory`
 * has no run history), which is a different fact from "no runs", so it is
 * preserved rather than folded into an empty list.
 */
export function workRunsForBot(report: BotWorkReport | null, botName: string): BotWorkRun[] {
  if (report === null || !report.reported) return [];
  return workRunsFor(report, botName);
}

/** Load the fleet board once so the page can filter it per bot. */
export async function fetchKanbanTasks(): Promise<KanbanTask[]> {
  return listKanbanTasks();
}

/**
 * Render an unknown enum verbatim.
 *
 * A `status` this client has never heard of is still a real answer from the
 * server, so it is passed through untouched rather than coerced to a known
 * value — `frontend/AGENTS.md` requires unknown enum values to be displayed
 * rather than silently snapped.
 */
export function enumOrUnknown(
  value: unknown,
  known: readonly string[],
): { value: string; known: boolean } {
  const text = typeof value === "string" ? value : null;
  if (text === null) return { value: "not reported", known: false };
  return { value: text, known: known.includes(text) };
}
