import { get, send, asList, pick } from "./http";
import { subscribeSseChannel, type SseChannelStatus } from "./sse-channel";

/**
 * The same-origin API prefix the SSE stream opens against. A literal, so the
 * unit suites' `./http` stub contract stays intact (same rationale as comm.ts).
 */
const KANBAN_SSE_BASE = "/api";

/**
 * The server's own card vocabulary.
 *
 * `CompanyKanbanEngine.TaskStatus` (backend/packages/harness/alpha/company/
 * kanban.py:18) is a `StrEnum` of exactly six values:
 *
 *     backlog | todo | in_progress | review | done | blocked
 *
 * The board previously declared its own narrower four-value
 * `KanbanStatus` (`ready | in_progress | review | done`) and mapped the
 * server's status string through verbatim. `ready` is not a value the server
 * can ever hold, and `backlog`, `todo` and `blocked` were therefore values the
 * board had no column for. `TeamOpsSection` buckets cards with
 * `tasks.filter((t) => t.status === col.id)`, so a real `backlog`/`todo`/
 * `blocked` card matched NO column and was never rendered — while the header
 * still counted it, so the board read "Work board (3)" and showed one card
 * with nothing explaining the difference.
 *
 * `ready` survives as the on-the-wire spelling the UI and the `update` route
 * use for "todo" (the backend's own `list_tasks` filter does the same
 * translation: `clean_status == "ready" and t.status.value in ("todo",
 * "backlog")`, kanban.py:125). The two vocabularies are therefore mapped
 * explicitly here instead of by accident.
 */
export const SERVER_KANBAN_STATUSES = [
  "backlog",
  "todo",
  "in_progress",
  "review",
  "done",
  "blocked",
] as const;

export type ServerKanbanStatus = (typeof SERVER_KANBAN_STATUSES)[number];

/**
 * The board's four columns, named with the server's own statuses.
 *
 * `KANBAN_COLUMNS` is what the board renders, and every id in it is a value
 * the server can actually hold, so `filter(t => t.status === col.id)` can no
 * longer drop a real card. A status from a NEWER Gateway that is still not one
 * of these four is NOT snapped to a column: it is surfaced by
 * `unmappedKanbanTasks` and rendered in its own column (TeamOpsSection), so an
 * unfamiliar status is displayed rather than silently hidden or rewritten.
 */
export type KanbanStatus = "todo" | "in_progress" | "review" | "done";

export const KANBAN_COLUMNS: Array<{ id: KanbanStatus; label: string; hint: string }> = [
  { id: "todo", label: "To do", hint: "Waiting to start" },
  { id: "in_progress", label: "Doing", hint: "Someone is on it" },
  { id: "review", label: "Review", hint: "Needs a check" },
  { id: "done", label: "Done", hint: "Finished" },
];

/**
 * The column that carries a status the four real columns cannot hold.
 *
 * `backlog` and `blocked` are real server statuses with no column of their
 * own, and inventing a stage for them would be a fabrication — so they are
 * rendered in one explicitly-labelled "other statuses" column, next to any
 * status a newer Gateway might add. Nothing is coerced and nothing is dropped.
 */
export const UNMAPPED_COLUMN_ID = "unmapped";

/** Human label for one server status, or `null` when we do not recognise it. */
export function kanbanStatusLabel(status: string): string | null {
  if (status === "todo" || status === "ready") return "To do";
  if (status === "in_progress") return "Doing";
  if (status === "review") return "Review";
  if (status === "done") return "Done";
  if (status === "backlog") return "Backlog";
  if (status === "blocked") return "Blocked";
  return null;
}

export interface KanbanTask {
  /**
   * The id this row is addressed by.
   *
   * Canonical rows (read from the Kanban card store) use the durable card id
   * verbatim. The transitional aggregate namespaces a company work item as
   * `<company>::<task>` so two companies listing the same task cannot collide;
   * `cardId` carries the durable id behind such a name.
   */
  id: string;
  /** The durable card id, when `id` is a namespaced/legacy spelling. */
  cardId?: string | null;
  /** The Kanban board the card is stored on, when the row came from the store. */
  boardId?: string | null;
  /** The card's durable version (server `updated_at`, RFC3339) for compare-and-set moves. */
  version?: string | null;
  /** `kanban` for the canonical card store; `legacy` for the read-only aggregate. */
  source?: "kanban" | "legacy";
  title: string;
  /** The server's status, verbatim. Never coerced into a board column. */
  status: string;
  assignee: string;
  description: string;
  /** Server `created_at` (epoch seconds) / `updated_at`, or null when absent. */
  createdAt: number | null;
  updatedAt: number | null;
  /** Server `priority` (`low|normal|high|critical`), verbatim, or null. */
  priority: string | null;
  /** Server `result` text, or null when the server sent none. */
  result: string | null;
  /** Owning company id stored on the card, or null for a personal/standalone card. */
  companyId?: string | null;
  /** Owning project id stored on the card, or null. */
  projectId?: string | null;
  /** Denormalized project name stored on the card, or null. */
  projectName?: string | null;
  /** The effort the card is expected to take, in hours. */
  estimateHours: number | null;
  /** Total logged work, in seconds. */
  timeSpentSeconds: number;
  /** Whether a work timer is running right now, and for whom. */
  openSessionFor: string | null;
  /** Card ids this card depends on; none may be open for the card to finish. */
  dependencies: string[];
  /** The card's own audit trail, oldest entries first. */
  history: Array<{ at: number | null; text: string }>;
  /** The card's due time as the server stored it (RFC3339), or null. */
  deadline?: string | null;
  /** The task record's acceptance criteria (Definition of Done), or null. */
  acceptance?: string | null;
}

function asEpoch(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
}

/**
 * Failure propagates: an unreachable `/company/kanban/tasks` must not resolve
 * to `[]`, or the board would render "Work board (0)" for a Gateway that is
 * down. Callers show the reason instead (`serverBoardError` in KanbanSection,
 * `onError` in TeamOpsSection).
 */
const KANBAN_PLUGIN_BASE = "/plugins/phoenix.kanban.core/v1";

function pluginCardToTask(raw: Record<string, unknown>, boardId?: string): KanbanTask {
  const createdRaw = raw.created_at;
  const updatedRaw = raw.updated_at;
  const parseStamp = (v: unknown): number | null => {
    if (typeof v === "number" && Number.isFinite(v) && v > 0) return v;
    if (typeof v === "string" && v.trim()) {
      const ms = Date.parse(v);
      return Number.isFinite(ms) ? Math.floor(ms / 1000) : null;
    }
    return null;
  };
  const text = (v: unknown): string | null =>
    typeof v === "string" && v.trim() ? v.trim() : null;
  return {
    id: String(pick(raw, ["id", "card_id", "task_id"], "")),
    // A canonical row is addressed by its durable card id already.
    cardId: String(pick(raw, ["id", "card_id", "task_id"], "")),
    boardId: boardId ?? null,
    // The server's own `updated_at` is the compare-and-set version a move
    // sends back. It is kept as the server's exact string, never re-derived
    // from the rounded epoch second above.
    version: typeof updatedRaw === "string" && updatedRaw.trim() ? updatedRaw : null,
    source: "kanban",
    title: String(pick(raw, ["title", "name", "summary"], "")),
    status: String(pick(raw, ["status", "column", "state"], "")),
    assignee: String(pick(raw, ["assignee", "bot_name", "owner"], "")),
    description: String(pick(raw, ["description", "body", "notes"], "")),
    createdAt: parseStamp(createdRaw),
    updatedAt: parseStamp(updatedRaw),
    priority: typeof raw.priority === "string" && raw.priority !== "" ? raw.priority : null,
    result: typeof raw.result === "string" && raw.result !== "" ? raw.result : null,
    companyId: (() => {
      const stored = typeof raw.company_id === "string" && raw.company_id.trim()
        ? raw.company_id.trim()
        : null;
      // Board scope is a fallback for older cards that predate the stored
      // field; the card's own value wins when present.
      return stored ?? (boardId?.startsWith("company:")
        ? boardId.slice("company:".length)
        : null);
    })(),
    projectId:
      typeof raw.project_id === "string" && raw.project_id.trim()
        ? raw.project_id.trim()
        : null,
    projectName:
      typeof raw.project_name === "string" && raw.project_name.trim()
        ? raw.project_name.trim()
        : null,
    estimateHours:
      typeof raw.estimate_hours === "number" && Number.isFinite(raw.estimate_hours)
        ? raw.estimate_hours
        : null,
    timeSpentSeconds:
      typeof raw.time_spent_seconds === "number" && raw.time_spent_seconds > 0
        ? raw.time_spent_seconds
        : 0,
    openSessionFor: openSessionWho(raw.work_sessions),
    dependencies: Array.isArray(raw.dependencies)
      ? (raw.dependencies as unknown[]).map((id) => String(id)).filter((id) => id !== "")
      : [],
    history: Array.isArray(raw.history)
      ? (raw.history as Array<{ at?: unknown; text?: unknown }>).map((entry) => historyEntry(entry))
      : [],
    deadline: text(raw.deadline),
    acceptance: text(raw.acceptance),
  };
}

/** The name on a card's still-open work timer, or `null`. */
function openSessionWho(sessions: unknown): string | null {
  if (!Array.isArray(sessions)) return null;
  for (const session of sessions as Array<{ ended_at?: unknown; who?: unknown }>) {
    if (session.ended_at === null || session.ended_at === undefined) {
      return typeof session.who === "string" ? session.who : "someone";
    }
  }
  return null;
}

/** One history entry as the board renders it, or a silent drop for junk. */
function historyEntry(entry: { at?: unknown; text?: unknown }): {
  at: number | null;
  text: string;
} {
  let at: number | null = null;
  if (typeof entry.at === "string" && entry.at.trim()) {
    const parsed = Date.parse(entry.at);
    at = Number.isFinite(parsed) ? Math.floor(parsed / 1000) : null;
  } else if (typeof entry.at === "number" && Number.isFinite(entry.at)) {
    at = entry.at;
  }
  return { at, text: typeof entry.text === "string" ? entry.text : "" };
}

export async function listPluginKanbanCards(boardId = "default"): Promise<KanbanTask[]> {
  const query = boardId ? `?board_id=${encodeURIComponent(boardId)}` : "";
  const data = await get<unknown>(`${KANBAN_PLUGIN_BASE}/cards${query}`);
  return asList(data, ["cards", "tasks", "data"]).map((row) => pluginCardToTask(row, boardId));
}

/**
 * One row per durable card.
 *
 * The transitional aggregate can name the same task twice - once as a company
 * work item (`company::task`) and once as a parity-board row, or under two
 * companies that both carry a stale link. Keying on the durable id keeps the
 * first row and drops the duplicates, so no view renders one card twice.
 */
function oneRowPerCard(rows: KanbanTask[]): KanbanTask[] {
  const seen = new Set<string>();
  const out: KanbanTask[] = [];
  for (const row of rows) {
    const key = (row.cardId ?? row.id).trim();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(row);
  }
  return out;
}

/** Board ids the fleet projection reads: the shared board plus one per active company. */
async function fleetBoardIds(): Promise<string[]> {
  const { listCompanies } = await import("./company");
  const companies = (await listCompanies()).filter((company) => company.state === "active");
  return ["default", ...companies.map((company) => `company:${company.company_id}`)];
}

/**
 * The canonical fleet projection: every card on the shared board and on each
 * active company's board, read from the one Kanban card store.
 *
 * Every row keeps the card's durable id, version and full metadata, so the
 * Team, Project, Company, Bot and Board views render the same card. Fails when
 * any board read fails - the caller falls back to the aggregate rather than
 * showing a partial fleet as complete.
 */
export async function listCanonicalKanbanTasks(): Promise<KanbanTask[]> {
  const boards = await fleetBoardIds();
  const rows = await Promise.all(boards.map((boardId) => listPluginKanbanCards(boardId)));
  return oneRowPerCard(rows.flat());
}

/**
 * The transitional aggregate: company work links plus the parity board.
 *
 * Kept as a read-only fallback for when the Kanban card store cannot be read.
 * Rows carry `source: "legacy"`; the synthetic company namespace stays on `id`
 * (with the durable id on `cardId`) so existing consumers keep resolving.
 */
export async function listLegacyKanbanTasks(): Promise<KanbanTask[]> {
  const { listCompanies, getCompanyWork } = await import("./company");
  const companies = (await listCompanies()).filter((company) => company.state === "active");
  if (companies.length) {
    const boards = await Promise.all(companies.map(async (company) => ({
      companyId: company.company_id,
      items: await getCompanyWork(company.company_id),
    })));
    const companyTasks: KanbanTask[] = boards.flatMap(({ companyId, items }) => items.map((item) => ({
      id: `${companyId}::${item.task_id}`,
      cardId: item.task_id,
      boardId: item.board_id || `company:${companyId}`,
      version: null,
      source: "legacy" as const,
      title: item.title,
      status: item.column === "in_review" ? "review" : item.column,
      assignee: item.assignee_agent_handle ?? "",
      description: item.definition_of_done.join("\n"),
      createdAt: null,
      updatedAt: null,
      priority: item.priority ?? null,
      result: null,
      companyId,
      estimateHours: null,
      timeSpentSeconds: 0,
      openSessionFor: null,
      dependencies: [],
      history: [],
    })));
    try {
      return oneRowPerCard([
        ...companyTasks,
        ...legacyTaskRows(await get<unknown>("/company/kanban/tasks?limit=100")),
      ]);
    } catch (error) {
      const status = error && typeof error === "object" && "status" in error
        ? (error as { status?: unknown }).status
        : null;
      if (status === 404 && error instanceof Error && /No active organizations found/i.test(error.message)) {
        return companyTasks;
      }
      throw error;
    }
  }
  const d = await get<unknown>("/company/kanban/tasks?limit=100");
  return legacyTaskRows(d);
}

/**
 * The fleet board every view renders.
 *
 * The canonical card store is the owner. The transitional aggregate is only
 * consulted when that read fails, and its rows say so (`source: "legacy"`).
 * If both fail, the aggregate's error is the one thrown: it is the error the
 * existing setup-state handling (a documented no-organization 404) reads.
 */
export async function listKanbanTasks(): Promise<KanbanTask[]> {
  try {
    return await listCanonicalKanbanTasks();
  } catch {
    return listLegacyKanbanTasks();
  }
}

function legacyTaskRows(data: unknown): KanbanTask[] {
  return asList(data, ["tasks", "data"]).map((t) => ({
    id: String(pick(t, ["id", "task_id"], "")),
    cardId: String(pick(t, ["id", "task_id"], "")),
    boardId: null,
    version: null,
    source: "legacy" as const,
    status: String(pick(t, ["status", "state"], "")),
    title: String(pick(t, ["title", "name", "summary"], "")),
    assignee: String(pick(t, ["assignee", "bot_name", "owner"], "")),
    description: String(pick(t, ["description", "body", "notes"], "")),
    createdAt: asEpoch(t.created_at),
    updatedAt: asEpoch(t.updated_at),
    priority: typeof t.priority === "string" && t.priority !== "" ? t.priority : null,
    result: typeof t.result === "string" && t.result !== "" ? t.result : null,
    estimateHours: null,
    timeSpentSeconds: 0,
    openSessionFor: null,
    dependencies: [],
    history: [],
  }));
}

export interface CardScopePatch {
  /** Project id, or null to clear the project link. */
  project_id?: string | null;
  project_name?: string | null;
  /** Company id, or null to clear the company link. */
  company_id?: string | null;
}

export async function createPluginCard(
  boardId: string,
  card: {
    title: string;
    description?: string;
    status?: string;
    assignee?: string | null;
    priority?: string | null;
  } & CardScopePatch,
): Promise<KanbanTask> {
  const data = await send<Record<string, unknown>>(`${KANBAN_PLUGIN_BASE}/cards`, "POST", {
    title: card.title,
    description: card.description ?? "",
    status: card.status ?? "backlog",
    assignee: card.assignee ?? null,
    priority: card.priority ?? "medium",
    board_id: boardId || "default",
    project_id: card.project_id ?? null,
    project_name: card.project_name ?? null,
    company_id: card.company_id ?? null,
  });
  return pluginCardToTask((data.card as Record<string, unknown>) ?? data, boardId);
}

export async function updatePluginCard(
  cardId: string,
  patch: {
    title?: string;
    description?: string;
    assignee?: string | null;
    priority?: string | null;
    estimate_hours?: number | null;
    evidence?: string;
    /** Appended to the card's server-side history trail. */
    comment?: string;
  } & CardScopePatch,
): Promise<void> {
  await send(`${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(cardId)}`, "PATCH", patch);
}

export async function deletePluginCard(cardId: string): Promise<void> {
  await send(`${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(cardId)}`, "DELETE");
}

/** A recurring card definition returned by the Kanban plugin. */
export interface RecurringCardDef {
  id: string;
  board_id: string;
  title: string;
  description?: string | null;
  status: string;
  priority?: string | null;
  assignee?: string | null;
  trigger: Record<string, unknown>;
  last_instantiated?: string | null;
  created_by: string;
}

export async function listRecurringCards(boardId = "default"): Promise<RecurringCardDef[]> {
  const data = await get<unknown>(
    `${KANBAN_PLUGIN_BASE}/recurring?board_id=${encodeURIComponent(boardId)}`,
  );
  if (data && typeof data === "object" && Array.isArray((data as { recurring?: unknown }).recurring)) {
    return (data as { recurring: RecurringCardDef[] }).recurring;
  }
  return [];
}

export async function createRecurringCard(
  boardId: string,
  input: {
    title: string;
    description?: string;
    status?: string;
    priority?: string;
    assignee?: string | null;
    everySeconds: number;
  },
): Promise<RecurringCardDef> {
  const data = await send<Record<string, unknown>>(
    `${KANBAN_PLUGIN_BASE}/recurring?board_id=${encodeURIComponent(boardId)}`,
    "POST",
    {
      board_id: boardId,
      title: input.title,
      description: input.description ?? "",
      status: input.status ?? "backlog",
      priority: input.priority ?? "medium",
      assignee: input.assignee ?? null,
      created_by: "operator",
      trigger: { schedule_type: "interval", every_seconds: Math.max(60, input.everySeconds) },
    },
  );
  return data as unknown as RecurringCardDef;
}

export async function deleteRecurringCard(defId: string, boardId = "default"): Promise<void> {
  await send(
    `${KANBAN_PLUGIN_BASE}/recurring/${encodeURIComponent(defId)}?board_id=${encodeURIComponent(boardId)}`,
    "DELETE",
  );
}

export async function instantiateRecurringCard(defId: string, boardId = "default"): Promise<void> {
  await send(
    `${KANBAN_PLUGIN_BASE}/recurring/${encodeURIComponent(defId)}/instantiate?board_id=${encodeURIComponent(boardId)}`,
    "POST",
  );
}

/**
 * Tasks whose status no board column can hold.
 *
 * The board renders these in `UNMAPPED_COLUMN_ID` instead of dropping them, so
 * a `backlog`/`blocked` card — or a status a newer Gateway introduced — is
 * visible and named rather than silently absent.
 */
export function unmappedKanbanTasks(tasks: KanbanTask[]): KanbanTask[] {
  return tasks.filter((t) => !(KANBAN_COLUMNS as Array<{ id: string }>).some((c) => c.id === t.status));
}

/**
 * The status one column-move away from `from`, or `null` when there is none.
 *
 * Returns `null` for a status the board does not model rather than clamping to
 * an end column: the old `order[indexOf(s) + dir]` with `indexOf === -1`
 * resolved BOTH directions to `order[0]`, so a `blocked` card un-blocked itself
 * on a left-click and on a right-click, silently discarding the blocked
 * reason. A move the board cannot express must be refused, not faked.
 */
export function nextKanbanStatus(from: string, dir: 1 | -1): KanbanStatus | null {
  const i = KANBAN_COLUMNS.findIndex((c) => c.id === from);
  if (i < 0) return null;
  const j = Math.min(KANBAN_COLUMNS.length - 1, Math.max(0, i + dir));
  const nextColumn = KANBAN_COLUMNS[j];
  if (!nextColumn) return null;
  const next = nextColumn.id;
  return next === from ? null : next;
}

/**
 * The server status to post for a board move.
 *
 * `UpdateKanbanTaskRequest.new_status` is validated by
 * `CompanyKanbanEngine.update_task_status`, which does
 * `TaskStatus(new_status.lower())` (kanban.py:156). `TaskStatus` has no
 * `ready`, so the board's own spelling is translated to the server's here
 * rather than 500-ing on a stage the enum never declared.
 */
export function serverStatusFor(status: KanbanStatus): ServerKanbanStatus {
  return status;
}

export async function movePluginKanbanCard(
  taskId: string,
  status: KanbanStatus | string,
  note = "",
  boardId = "default",
  expectedVersion: string | null = null,
): Promise<void> {
  const version = expectedVersion?.trim();
  await send(`${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(taskId)}/move`, "POST", {
    new_status: status,
    bot_name: "ui",
    log_message: note,
    board_id: boardId || "default",
    // Only a version the caller actually read enables the compare-and-set.
    // Omitting it keeps the historical last-write-wins move for callers that
    // have no version (the aggregate fallback, older rows).
    ...(version ? { expected_updated_at: version } : {}),
  });
}

/** How a board row reaches its owning write command. */
export interface KanbanMoveOptions {
  /** The board the row was read from. Absent means the parity board owns it. */
  boardId?: string | null;
  /** The durable card id behind a namespaced id. */
  cardId?: string | null;
  /** The card version the caller read; enables the compare-and-set. */
  expectedVersion?: string | null;
}

/**
 * Move one row through its owner.
 *
 * A row read from the Kanban store (canonical or company-work fallback) is
 * moved by the Kanban command with its own board and version. A parity-board
 * row has no card in that store, so it keeps using the parity board's own
 * route until the aggregate is retired.
 */
export async function moveKanbanTask(
  taskId: string,
  status: KanbanStatus,
  note = "",
  options: KanbanMoveOptions = {},
): Promise<void> {
  const cardId = options.cardId?.trim() || taskId;
  const boardId = options.boardId?.trim();
  if (boardId) {
    await movePluginKanbanCard(
      cardId,
      status,
      note,
      boardId,
      options.expectedVersion ?? null,
    );
    return;
  }
  await send(`/company/kanban/tasks/${encodeURIComponent(cardId)}/update`, "POST", {
    new_status: serverStatusFor(status),
    bot_name: "ui",
    log_message: note,
  });
}

/**
 * Activity-log reads. Failure propagates: an empty event feed must mean "the
 * server said nothing happened", not "the read failed". This used to
 * `catch { return [] }`, which made a renamed or unreachable route
 * indistinguishable from a quiet board.
 */
export async function kanbanEvents(): Promise<Array<Record<string, unknown>>> {
  const d = await get<unknown>("/company/kanban/events");
  return asList(d, ["events", "data"]);
}


// ---------------------------------------------------------------------------
// Advanced board surface: work sessions, WIP limits, dependencies, estimates,
// flow history, and the live event stream.
// ---------------------------------------------------------------------------

/** One logged stretch of work on a card. */
export interface KanbanWorkSession {
  id: string;
  who: string;
  startedAt: number | null;
  endedAt: number | null;
  seconds: number;
  note: string | null;
}

/** One point-in-time reading of a board's column counts. */
export interface KanbanMetricsSnapshot {
  id: string;
  board_id: string;
  taken_at: string;
  counts: Record<string, number>;
}

const boardQuery = (boardId: string) =>
  boardId && boardId !== "default" ? `?board_id=${encodeURIComponent(boardId)}` : "?board_id=default";

/** Open a work timer on a card. A second start closes the first timer. */
export async function startCardWork(cardId: string, who = "human", boardId = "default"): Promise<Record<string, unknown>> {
  return send(
    `${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(cardId)}/work/start${boardQuery(boardId)}`,
    "POST",
    { who },
  );
}

/** Stop the running timer and bank its measured duration. */
export async function stopCardWork(cardId: string, boardId = "default"): Promise<Record<string, unknown>> {
  return send(
    `${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(cardId)}/work/stop${boardQuery(boardId)}`,
    "POST",
    {},
  );
}

/** Bank one manually logged stretch of work (seconds). */
export async function logCardTime(
  cardId: string,
  seconds: number,
  who = "human",
  note?: string,
  boardId = "default",
): Promise<Record<string, unknown>> {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    throw new Error("Logged time must be more than zero.");
  }
  return send(
    `${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(cardId)}/time${boardQuery(boardId)}`,
    "POST",
    { seconds: Math.round(seconds), who, ...(note ? { note } : {}) },
  );
}

/** Replace a card's dependency list (card ids on the same board). */
export async function setCardDependencies(
  cardId: string,
  dependencies: string[],
  boardId = "default",
): Promise<void> {
  await send(
    `${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(cardId)}/dependencies${boardQuery(boardId)}`,
    "POST",
    { dependencies },
  );
}

/** Set or clear a card's effort estimate (hours). */
export async function setCardEstimate(
  cardId: string,
  estimateHours: number | null,
  boardId = "default",
): Promise<void> {
  await send(
    `${KANBAN_PLUGIN_BASE}/cards/${encodeURIComponent(cardId)}/estimate${boardQuery(boardId)}`,
    "POST",
    { estimate_hours: estimateHours },
  );
}

/** The board's column WIP limits, when any are set. */
export async function getBoardWip(boardId = "default"): Promise<Record<string, number>> {
  const data = await get<unknown>(`${KANBAN_PLUGIN_BASE}/wip${boardQuery(boardId)}`);
  const limits = (data as { limits?: unknown })?.limits;
  if (!limits || typeof limits !== "object") return {};
  return Object.fromEntries(
    Object.entries(limits as Record<string, unknown>)
      .filter(([, value]) => typeof value === "number" && value > 0)
      .map(([column, value]) => [column, Number(value)]),
  );
}

/** Replace the board's column WIP limits. */
export async function setBoardWip(boardId: string, limits: Record<string, number>): Promise<void> {
  await send(`${KANBAN_PLUGIN_BASE}/wip${boardQuery(boardId)}`, "PUT", { limits });
}

/** The board's flow history, oldest first. */
export async function boardMetricsHistory(
  boardId = "default",
  limit = 200,
): Promise<KanbanMetricsSnapshot[]> {
  const data = await get<unknown>(
    `${KANBAN_PLUGIN_BASE}/metrics/history?board_id=${encodeURIComponent(boardId)}&limit=${limit}`,
  );
  return asList(data, ["history"]) as unknown as KanbanMetricsSnapshot[];
}

/**
 * Subscribe to live board events (same-origin SSE).
 *
 * Every move, edit, and time entry reaches an open board the moment it
 * happens. A `resync` event means the stream dropped frames: the caller
 * should refetch the whole board. Returns the close function.
 */
export function subscribeBoardEvents(
  boardId: string,
  onEvent: () => void,
  onStatus?: (status: SseChannelStatus) => void,
  onReopen?: () => void,
): () => void {
  return subscribeSseChannel({
    url: `${KANBAN_SSE_BASE}${KANBAN_PLUGIN_BASE}/events/stream?board_id=${encodeURIComponent(boardId)}`,
    events: ["board_event", "resync"],
    onEvent: () => onEvent(),
    ...(onStatus ? { onStatus } : {}),
    // The stream does not replay frames emitted while it was disconnected.
    onReopen: onReopen ?? onEvent,
  });
}
