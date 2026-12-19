import { moveKanbanTask, durableCardId, type KanbanTask as ServerTask } from "./kanban";

const KANBAN_PREF_NS = "ui.kanban_cards";

/**
 * Full project kanban: 8-stage board stored locally (instant + offline),
 * merged with the server company board when reachable. Server-owned cards
 * push status moves back to the server; everything else lives in the card.
 */

export type CardStatus =
  | "backlog"
  | "todo"
  | "ready"
  | "in_progress"
  | "blocked"
  | "review"
  | "testing"
  | "approval"
  | "done";

/** The four stages the server's `TaskStatus` enum can represent on this board. */
export const SYNCABLE_STAGES: CardStatus[] = ["todo", "in_progress", "review", "done"];

export const COLUMNS: Array<{ id: CardStatus; label: string; hint: string }> = [
  { id: "backlog", label: "Backlog", hint: "Ideas, not started" },
  { id: "todo", label: "Ready", hint: "Defined, can start" },
  { id: "in_progress", label: "Doing", hint: "Someone is on it" },
  { id: "blocked", label: "Blocked", hint: "Needs unblocking" },
  { id: "review", label: "Review", hint: "Needs a check" },
  { id: "testing", label: "Testing", hint: "Being verified" },
  { id: "approval", label: "Approval", hint: "Needs sign-off" },
  { id: "done", label: "Done", hint: "Finished + evidenced" },
];

export type Priority = "low" | "medium" | "high" | "urgent";

export interface HistoryEntry {
  at: string;
  text: string;
}

export interface Card {
  id: string;
  title: string;
  description: string;
  status: CardStatus;
  priority: Priority;
  /** Owning bot name, or null = unassigned / Lead. */
  agent: string | null;
  /** Project id (server) or null = no project. */
  projectId: string | null;
  projectName: string;
  /** Owning company id stored on the card, or null = no company. */
  companyId: string | null;
  dependencies: string[];
  files: string[];
  /**
   * Operator-entered progress, 0-100 — or `null` for "not recorded".
   *
   * This was `number` and defaulted to 0, which meant a card with no recorded
   * progress rendered a measured "0%" bar. `null` means nobody recorded one; a
   * number always means somebody did (the server card model stores it too).
   */
  progress: number | null;
  deadline: string;
  blockedReason: string;
  evidence: string;
  tests: string;
  /** The card's acceptance criteria (Definition of Done), or "". */
  acceptance: string;
  history: HistoryEntry[];
  /** The effort the card is expected to take, in hours, or null. */
  estimateHours: number | null;
  /** Total logged work, in seconds. */
  timeSpentSeconds: number;
  /** Who holds the card's open work timer, or null when none runs. */
  openSessionFor: string | null;
  createdAt: string;
  updatedAt: string;
  /** Server company-board card mirror (status moves sync back). */
  serverId: string | null;
  /** Company OS owner for server cards backed by /companies/{id}/work. */
  serverCompanyId?: string | null;
  /** Kanban board the mirror was read from, so a move writes it back to the same board. */
  serverBoardId?: string | null;
  /** The mirror's server version (RFC3339 `updated_at`) for compare-and-set moves. */
  serverVersion?: string | null;
}

const MAX_CARDS = 300;

function uid(): string {
  return `card-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

export function emptyCard(): Card {
  const now = new Date().toISOString();
  return {
    id: uid(),
    title: "",
    description: "",
    status: "backlog",
    priority: "medium",
    agent: null,
    projectId: null,
    projectName: "",
    companyId: null,
    files: [],
    // Absent, not 0. A new card has had no progress reported; saying "0%"
    // would be a measurement nobody took. The editor's slider shows 0 as its
    // starting position, but nothing is stored until the operator moves it.
    progress: null,
    deadline: "",
    blockedReason: "",
    evidence: "",
    tests: "",
    acceptance: "",
    history: [{ at: now, text: "Card created." }],
    estimateHours: null,
    timeSpentSeconds: 0,
    openSessionFor: null,
    dependencies: [],
    createdAt: now,
    updatedAt: now,
    serverId: null,
    serverCompanyId: null,
    serverBoardId: null,
    serverVersion: null,
  };
}

/**
 * Map a stage onto one of this board's eight columns.
 *
 * `todo` and `ready` are the same stage spelled two ways — the backend's
 * `TaskStatus` enum says `todo`, this board's own vocabulary and the older UI
 * said `ready` — so they share one column rather than two.
 */
function normalizeStatus(s: string): CardStatus {
  const v = (s || "").toLowerCase().replace(/[\s-]+/g, "_");
  if (v === "ready") return "todo";
  if (v === "in_review") return "review";
  const ids = COLUMNS.map((c) => c.id);
  if ((ids as string[]).includes(v)) return v as CardStatus;
  if (v.includes("progress") || v === "doing") return "in_progress";
  if (v.includes("test")) return "testing";
  if (v.includes("approv")) return "approval";
  if (v.includes("block")) return "blocked";
  if (v.includes("done") || v.includes("complete")) return "done";
  return "backlog";
}

/** Map only the server's documented priorities; absent or novel values stay local. */
function serverPriority(value: string | null): Priority | null {
  switch (value?.toLowerCase()) {
    case "low": return "low";
    case "normal":
    case "medium": return "medium";
    case "high": return "high";
    case "critical":
    case "urgent": return "urgent";
    default: return null;
  }
}

let inMemoryCards: Card[] = [];

export function loadCards(): Card[] {
  return inMemoryCards.slice(0, MAX_CARDS);
}

/**
 * Hydrate the Kanban card store from SurrealDB `operator_pref` (`ui.kanban_cards`).
 *
 * A failed read keeps the existing board - it is not an empty board - and its
 * reason is handed to `onError` so the board can say the read failed instead of
 * rendering the empty in-memory default as "you have no cards". Stored stages
 * are normalized to the columns the board renders: a card persisted as
 * `ready` (the old spelling of `todo`) was counted in the totals but matched
 * no column, so it was invisible.
 */
export async function hydrateKanbanCards(
  onError?: (reason: string) => void,
): Promise<Card[]> {
  try {
    const { readServerPreference } = await import("./preferences");
    const result = await readServerPreference<{ cards?: Card[] }>(KANBAN_PREF_NS);
    if (!result.ok) {
      onError?.(result.reason);
      return loadCards();
    }
    if (result.value && Array.isArray(result.value.cards)) {
      inMemoryCards = result.value.cards
        .slice(0, MAX_CARDS)
        .map((card) => ({
          ...card,
          status: normalizeStatus(card.status),
          // A field added after this store first shipped is absent on older
          // saved rows; the card contract says "" means none.
          acceptance: card.acceptance ?? "",
        }));
    }
  } catch (error) {
    // Keep existing in-memory state when server is unreachable.
    onError?.(error instanceof Error ? error.message : String(error));
  }
  return loadCards();
}

/**
 * Persist the board, reporting a failed write instead of swallowing it.
 *
 * The write is asynchronous and the board has already painted the new card, so
 * a failure must reach the caller: `writeServerPreference` restores the
 * previous board through the rollback, and `onError` lets the board undo its
 * optimistic row and say why. The old `.catch(() => {})` left the card on
 * screen as if it had been saved.
 */
function write(cards: Card[], onError?: (reason: string) => void): void {
  const previous = inMemoryCards;
  inMemoryCards = cards.slice(0, MAX_CARDS);
  void import("./preferences")
    .then(({ writeServerPreference }) =>
      writeServerPreference(KANBAN_PREF_NS, { cards: inMemoryCards }, () => {
        inMemoryCards = previous;
      }))
    .catch((error: unknown) => {
      onError?.(error instanceof Error ? error.message : String(error));
    });
}

export function saveCard(card: Card, note?: string, onError?: (reason: string) => void): Card[] {
  const cards = [...loadCards()];
  const now = new Date().toISOString();
  const next: Card = {
    ...card,
    updatedAt: now,
    history: note ? [...card.history, { at: now, text: note }].slice(-50) : card.history,
  };
  const i = cards.findIndex((c) => c.id === card.id);
  if (i >= 0) cards[i] = next;
  else cards.unshift(next);
  write(cards, onError);
  return cards;
}

export function deleteCard(id: string, onError?: (reason: string) => void): Card[] {
  const cards = loadCards().filter((c) => c.id !== id);
  write(cards, onError);
  return cards;
}

export function clearBoard(onError?: (reason: string) => void): void {
  const previous = inMemoryCards;
  inMemoryCards = [];
  void import("./preferences")
    .then(({ writeServerPreference }) =>
      writeServerPreference(KANBAN_PREF_NS, { cards: [] }, () => {
        inMemoryCards = previous;
      }))
    .catch((error: unknown) => {
      onError?.(error instanceof Error ? error.message : String(error));
    });
}

/**
 * Mirror a server row into a card, carrying the server's OWN facts.
 *
 * This used to spread `emptyCard()` and then overwrite a few fields, which left
 * the card asserting things the server never said:
 *
 *  * `progress: 0` — `emptyCard()`'s default, painted as a measured "0%" bar on
 *    a card with no recorded progress. The card model does carry progress, so
 *    the server's value is mirrored when it has one and stays absent (null)
 *    when it does not; a number here always means somebody recorded it.
 *  * `createdAt: <now>` — the card editor printed "Created <the moment the page
 *    loaded>" for a card the server created months ago. `ServerTask.createdAt`
 *    is the server's own `created_at` (epoch seconds), so it is used when
 *    present and left empty (not invented) when absent.
 *  * `history: [{at: now, text: "Mirrored…"}]` — same fabrication, now
 *    timestamped with the server's `updated_at` when it sent one.
 */
function serverToCard(t: ServerTask): Card {
  const base = emptyCard();
  const createdAt =
    t.createdAt != null ? new Date(t.createdAt * 1000).toISOString() : base.createdAt;
  const updatedAt =
    t.updatedAt != null ? new Date(t.updatedAt * 1000).toISOString() : createdAt;
  return {
    ...base,
    id: `srv-${t.id}`,
    title: t.title || t.id,
    description: t.description || "",
    status: normalizeStatus(t.status),
    priority: serverPriority(t.priority) ?? base.priority,
    agent: t.assignee || null,
    // The card model carries these; dropping them made a mirrored card lose
    // facts the server had sent (and the editor claim there were none).
    progress: t.progress ?? null,
    deadline: t.deadline ?? "",
    evidence: t.evidence ?? "",
    tests: t.tests ?? "",
    files: Array.isArray(t.files) ? t.files : [],
    acceptance: t.acceptance ?? "",
    createdAt,
    updatedAt,
    history: Array.isArray(t.history) && t.history.length
      ? t.history.map((entry) => ({
          at: entry.at != null ? new Date(entry.at * 1000).toISOString() : updatedAt,
          text: entry.text,
        }))
      : [{ at: updatedAt, text: "Mirrored from the server board." }],
    estimateHours: t.estimateHours ?? null,
    timeSpentSeconds: t.timeSpentSeconds ?? 0,
    openSessionFor: t.openSessionFor ?? null,
    dependencies: Array.isArray(t.dependencies) ? t.dependencies : [],
    projectId: t.projectId ?? null,
    projectName: t.projectName ?? "",
    companyId: t.companyId ?? null,
    serverId: t.id,
    serverCompanyId: t.companyId ?? null,
    serverBoardId: t.boardId ?? null,
    serverVersion: t.version ?? null,
  };
}

/**
 * Merge server company-board cards with local ones (matched by serverId).
 *
 * **The server's status wins for a mirrored card.** The old comment here
 * claimed "server status wins unless locally moved after the last sync —
 * tracked implicitly by updatedAt ordering", but no comparison was ever
 * performed: the merge kept `existing.status` and adopted only the server's
 * `assignee`. Measured, a server row reading `status: "done"` merged into a
 * local card still reading `in_progress`, on the first sync and on every one
 * after. So if an agent moved the card on the server, the operator never saw
 * it, and the operator's next move wrote their stale stage straight back over
 * the agent's — the exact "one agent's action silently overwrites another's"
 * failure, on a surface whose whole purpose is several agents on one board.
 *
 * The server is the authority for a card it owns. A local edit that is still
 * waiting to be pushed is applied to the *card* and then pushed by
 * `pushStatus`; it does not need to win the merge to take effect. Local-only
 * cards (no `serverId`) are untouched, and a local-only field the user typed
 * — title, description, deadline — still wins, because the server row has no
 * value for it.
 */
export function mergeServerCards(local: Card[], server: ServerTask[]): Card[] {
  // Local-only cards carry no serverId. Bucketing them all under one "" Map
  // key makes the Map retain only the last of them, so every sync silently
  // drops the rest of the user's own board. They are not mirrors, so they are
  // kept in their own list instead of competing for a server-id key.
  //
  // Mirrors are keyed by the durable card id, the same identity `cardIdentity`
  // gives the board: the plugin store spells a card `<task>`, the transitional
  // company aggregate `<company>::<task>`, and a mirror keeps whichever
  // spelling it was written with. Keying on the raw string paired only exact
  // spellings; any other mirror was silently discarded in the leftover sweep
  // below and replaced by a fresh row, losing the operator's fields and the
  // version the move path sends back. The caller has already deduped the local
  // board by this identity, so one mirror per durable id reaches the Map.
  const byServer = new Map<string, Card>();
  const localOnly: Card[] = [];
  for (const c of local) {
    const durable = c.serverId ? durableCardId(c.serverId) : "";
    if (durable) byServer.set(durable, c);
    else localOnly.push(c);
  }
  const out: Card[] = [];
  for (const t of server) {
    const durable = durableCardId(t.id);
    const existing = byServer.get(durable);
    if (existing) {
      const serverStatus = normalizeStatus(t.status);
      const canonical = t.source === "kanban";
      // The card contract spells "none" as "" for text fields. A canonical
      // row that sent null cleared the field; that is a value, not a miss.
      const textField = (server: string | null | undefined, local: string): string =>
        canonical && server !== undefined ? (server ?? "") : (server ?? local);
      out.push({
        ...existing,
        // The row read from the store is the card's canonical spelling, and
        // it is what every write path addresses. A mirror may still carry a
        // transitional one; adopt the row's instead of sending the old one.
        serverId: t.id || existing.serverId,
        // The server owns the stage of a card it owns.
        status: serverStatus,
        priority: serverPriority(t.priority) ?? existing.priority,
        // A local assignee the user chose wins; otherwise adopt the server's.
        agent: existing.agent ?? (t.assignee || null),
        serverCompanyId: t.companyId ?? existing.serverCompanyId ?? null,
        serverBoardId: t.boardId ?? existing.serverBoardId ?? null,
        serverVersion: t.version ?? existing.serverVersion ?? null,
        // Scope is stored on the card. A server value (including an explicit
        // null meaning "cleared") wins; older mirrors fall back to local state.
        companyId: t.companyId !== undefined ? t.companyId : (existing.companyId ?? null),
        projectId: t.projectId !== undefined ? t.projectId : (existing.projectId ?? null),
        projectName:
          t.projectName !== undefined ? (t.projectName ?? "") : existing.projectName,
        // The server owns a card's logged time, timer, estimate, and
        // dependencies the same way it owns the stage. For a canonical row an
        // empty list or a null timer is a VALUE the server holds ("cleared" /
        // "stopped"), not a missing one: the length check and `??` fallback
        // here resurrected a cleared dependency list and a stopped timer on
        // every sync. Aggregate rows do not model these fields at all, so
        // they keep the fallback rather than clearing what they never read.
        timeSpentSeconds: t.timeSpentSeconds ?? existing.timeSpentSeconds,
        openSessionFor:
          t.source === "kanban"
            ? t.openSessionFor
            : (t.openSessionFor ?? existing.openSessionFor),
        estimateHours:
          canonical && t.estimateHours !== undefined
            ? t.estimateHours
            : (t.estimateHours ?? existing.estimateHours),
        dependencies:
          t.source === "kanban"
            ? t.dependencies
            : Array.isArray(t.dependencies) && t.dependencies.length
              ? t.dependencies
              : existing.dependencies,
        // Content fields the row carries. For a canonical row an explicit
        // ""/[]/null is the server's "cleared" and wins, like dependencies
        // and the timer above; the aggregate does not model them, so its
        // absent values keep the operator's edit.
        progress:
          canonical && t.progress !== undefined
            ? t.progress
            : (t.progress ?? existing.progress ?? null),
        deadline: textField(t.deadline, existing.deadline),
        evidence: textField(t.evidence, existing.evidence),
        tests: textField(t.tests, existing.tests),
        files: canonical
          ? (t.files ?? existing.files)
          : Array.isArray(t.files) && t.files.length
            ? t.files
            : existing.files,
        acceptance: textField(t.acceptance, existing.acceptance),
        // The server's own clock, when it sent one. Never `new Date()`.
        updatedAt:
          t.updatedAt != null ? new Date(t.updatedAt * 1000).toISOString() : existing.updatedAt,
      });
      byServer.delete(durable);
    } else {
      out.push(serverToCard(t));
    }
  }
  for (const c of byServer.values()) {
    if (c.serverId) continue; // server card deleted remotely — drop mirror
    out.push(c);
  }
  out.push(...localOnly);
  return out;
}

/**
 * Push a status move to the server board for mirrored cards. Throws on failure.
 *
 * This cast `status as "ready" | "in_progress" | "review" | "done"` and then
 * posted whatever the local board held. Measured, the local board's `testing`,
 * `approval` and `backlog` stages went on the wire verbatim — and the backend
 * does `TaskStatus(new_status.lower())` (alpha/company/kanban.py:156) against a
 * six-value enum that contains none of them, raising a `ValueError` that
 * `update_kanban_task` (company.py:456) does not catch. The operator got a 500
 * and a "server board rejected …" message about a stage the server had never
 * heard of.
 *
 * So the mapping is now explicit and refusable: `ready` is translated to the
 * enum's `todo`, and a local-only stage throws a message that says the stage is
 * this browser's, so the caller can report that instead of blaming the server.
 */
export async function pushStatus(card: Card, status: CardStatus): Promise<void> {
  if (!card.serverId) return;
  if (card.serverCompanyId) {
    const column = status === "review" ? "in_review" : status;
    if (!("backlog todo in_progress in_review done blocked".split(" ").includes(column))) {
      throw new Error(`The company board has no "${status}" stage.`);
    }
    // A canonical id is already the task id. Only the transitional aggregate
    // namespaces it as `<company>::<task>`; strip that prefix when present.
    const marker = card.serverId.indexOf("::");
    const taskId = marker >= 0 ? card.serverId.slice(marker + 2) : card.serverId;
    const { moveWorkItem } = await import("./company");
    await moveWorkItem(card.serverCompanyId, taskId, column, card.serverVersion ?? null);
    return;
  }
  if (!SYNCABLE_STAGES.includes(status)) {
    throw new Error(
      `The server board has no "${status}" stage, so it was not sent. This stage is only in your browser.`,
    );
  }
  await moveKanbanTask(
    card.serverId,
    status as "todo" | "in_progress" | "review" | "done",
    `Moved to ${status} from board UI`,
    { boardId: card.serverBoardId ?? null, expectedVersion: card.serverVersion ?? null },
  );
}

export function boardStats(cards: Card[]): { total: number; done: number; blocked: number; overdue: number } {
  const now = Date.now();
  return {
    total: cards.length,
    done: cards.filter((c) => c.status === "done").length,
    blocked: cards.filter((c) => c.status === "blocked").length,
    overdue: cards.filter((c) => c.status !== "done" && c.deadline && new Date(c.deadline).getTime() < now).length,
  };
}
