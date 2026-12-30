import type {
  AIModel,
  AutonomousDetection,
  ChatMessage,
  SlashCommandInfo,
  SlashCommandResult,
  Thread,
  TodoItem,
} from "@/types/chat";

/** Mirrors `sse-reducer.TODO_STATUSES` and the backend projection. */
const TODO_STATUSES: ReadonlySet<string> = new Set([
  "pending",
  "in_progress",
  "completed",
  "cancelled",
]);

import type { ToolCallStatus } from "@/types/chat";
import { ApiClientError, apiFetch, configuredFetchWithTimeout } from "./api-client";
import { text } from "./api-envelope";
import { FALLBACK_LADDER } from "./reasoning-effort";
import { honestToolStatus } from "./sse-reducer";

/**
 * Distinguishable fetch outcome: a FAILED load is never an empty success.
 * Callers must branch on `ok`; an empty `value` on the ok path means the
 * server really returned nothing.
 */
export type FetchResult<T> =
  | { ok: true; value: T; incomplete?: string; resumeCursor?: number | string }
  /**
   * `status` is the HTTP status when the server answered one (a 404 thread is
   * a different fact from a transport failure), and absent otherwise.
   */
  | { ok: false; error: string; status?: number };

function failed(err: unknown): { ok: false; error: string } {
  return { ok: false, error: err instanceof Error ? err.message : "Request failed" };
}

/** Read a JSON value as an object view, or `{}` when it is not an object. */
function asRecord(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === "object" ? (value as Record<string, unknown>) : {};
}

/** Read a JSON value as a string, or `""` when it is not one. */
function asString(value: unknown): string {
  return typeof value === "string" ? value : "";
}

const PAGE_REQUEST_TIMEOUT_MS = 30_000;
const THREAD_LIST_TIMEOUT_RETRY_MS = 2_000;

class ApiRequestTimeoutError extends Error {
  constructor(timeoutMs: number) {
    super(`Request timed out after ${timeoutMs / 1000} seconds.`);
    this.name = "ApiRequestTimeoutError";
  }
}

/**
 * The 30s primary + 2s retry policy now lives in the configured transport.
 * `createApiClient` still resolves `globalThis.__phoenixFetch__` per request,
 * so a test/QA hook installed after this module loads keeps working.
 */
const pageFetch = configuredFetchWithTimeout({
  timeoutMs: PAGE_REQUEST_TIMEOUT_MS,
  retryTimeoutMs: THREAD_LIST_TIMEOUT_RETRY_MS,
});

/** Explicit overrides get one attempt — no hidden second timeout window. */
const singleAttemptFetches = new Map<number, ReturnType<typeof configuredFetchWithTimeout>>();

function singleAttemptFetch(timeoutMs: number): ReturnType<typeof configuredFetchWithTimeout> {
  let fetcher = singleAttemptFetches.get(timeoutMs);
  if (!fetcher) {
    fetcher = configuredFetchWithTimeout({ timeoutMs, retryTimeoutMs: 0 });
    singleAttemptFetches.set(timeoutMs, fetcher);
  }
  return fetcher;
}

const RETRY_SENTENCE = `Request timed out after ${(PAGE_REQUEST_TIMEOUT_MS + THREAD_LIST_TIMEOUT_RETRY_MS) / 1000} seconds.`;

async function fetchWithTimeout(
  path: string,
  init: RequestInit = {},
  timeoutMs = PAGE_REQUEST_TIMEOUT_MS,
): Promise<Response> {
  try {
    return await (timeoutMs === PAGE_REQUEST_TIMEOUT_MS
      ? pageFetch
      : singleAttemptFetch(timeoutMs))(path, init);
  } catch (error) {
    if (error instanceof ApiClientError && error.kind === "timeout") {
      // The configured retry reports the combined ceiling verbatim; keep the
      // public ApiRequestTimeoutError sentence exactly as it was before.
      throw new ApiRequestTimeoutError(
        error.message === RETRY_SENTENCE
          ? PAGE_REQUEST_TIMEOUT_MS + THREAD_LIST_TIMEOUT_RETRY_MS
          : timeoutMs,
      );
    }
    throw error;
  }
}

/** One bounded retry for an idempotent read after a transport failure only. */
async function fetchThreadPage(path: string, init: RequestInit): Promise<Response> {
  try {
    return await fetchWithTimeout(path, init);
  } catch (error) {
    if (error instanceof ApiRequestTimeoutError) {
      // The configured transport already spent both timeout windows (30s+2s).
      // A second call here would double the ceiling, so the final verdict is
      // propagated verbatim.
      throw error;
    }
    if (error instanceof ApiClientError && error.kind === "network") {
      // A transport failure gets one clean retry; a timeout on that retry is
      // reported for the single attempt, not re-labelled as the 32s ceiling.
      try {
        return await singleAttemptFetch(PAGE_REQUEST_TIMEOUT_MS)(path, init);
      } catch (retryError) {
        if (retryError instanceof ApiClientError && retryError.kind === "timeout") {
          throw new ApiRequestTimeoutError(PAGE_REQUEST_TIMEOUT_MS);
        }
        throw retryError;
      }
    }
    throw error;
  }
}

/**
 * Honest thread list: failure comes back as `{ ok: false }`, never as `[]`.
 * Use this from every surface that can show "you have no sessions".
 */
const THREAD_PAGE_SIZE = 200;

function threadFromResponse(thread: unknown): Thread {
  const row = asRecord(thread);
  // The Gateway names a thread's identifier `id`; `thread_id` is the older
  // spelling. Both are accepted so a mixed-runtime list still reads.
  const threadId = asString(row["thread_id"]) || asString(row["id"]);
  if (!threadId) {
    throw new Error("The server returned an invalid thread record.");
  }
  const metadata = asRecord(row["metadata"]);
  const values = asRecord(row["values"]);
  const mapped: Thread = {
    thread_id: threadId,
    // Empty optional strings let mergeThreads preserve a known local value
    // when an older Gateway omits the field entirely.
    title: asString(metadata["title"]) || asString(values["title"]) || asString(row["title"]),
    created_at: asString(row["created_at"]),
    updated_at: asString(row["updated_at"]),
  };
  if (Object.hasOwn(metadata, "bot_name") || Object.hasOwn(row, "bot_name")) {
    const botName = metadata["bot_name"] ?? row["bot_name"];
    mapped.botName = typeof botName === "string" && botName ? botName : null;
  }
  if (Object.hasOwn(row, "assistant_id")) {
    mapped.assistantId = asString(row["assistant_id"]) || null;
  }
  if (Object.hasOwn(metadata, "alpha_project_id") || Object.hasOwn(row, "project_id")) {
    const projectId = metadata["alpha_project_id"] ?? row["project_id"];
    mapped.projectId = typeof projectId === "string" && projectId ? projectId : null;
  }
  return mapped;
}

export async function fetchThreadsResult(limit?: number): Promise<FetchResult<Thread[]>> {
  // The list endpoint is offset-paginated. With no explicit cap, walk every
  // page instead of silently stopping at the old 100-thread ceiling.
  const cap = typeof limit === "number" ? Math.max(1, Math.min(1000, Math.floor(limit))) : null;
  const pageSize = cap === null ? THREAD_PAGE_SIZE : Math.min(THREAD_PAGE_SIZE, cap);
  const byId = new Map<string, Thread>();
  let offset = 0;
  let previousBoundary = "";

  while (true) {
    try {
      const res = await fetchThreadPage(`/threads/search`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        // The search contract takes a query; an empty needle lists every
        // thread, which is what this surface wants. Omitting it is a 422.
        body: JSON.stringify({ q: "", limit: pageSize, offset }),
      });
      if (!res.ok) throw new Error(`Thread list failed (HTTP ${res.status}).`);
      const data = await res.json();
      let list: unknown[];
      if (Array.isArray(data)) list = data;
      else if (data && typeof data === "object" && Array.isArray(data.data)) list = data.data;
      else if (data && typeof data === "object" && Array.isArray(data.threads)) list = data.threads;
      else throw new Error("The server returned an unreadable thread list.");
      const mapped = list.map(threadFromResponse);
      const firstThread = mapped[0];
      const lastThread = mapped[mapped.length - 1];
      const boundary =
        firstThread && lastThread ? `${firstThread.thread_id}:${lastThread.thread_id}` : "";
      if (mapped.length === pageSize && boundary && boundary === previousBoundary) {
        throw new Error(
          "Thread pagination did not advance; sync stopped to avoid an endless loop.",
        );
      }
      previousBoundary = boundary;
      for (const thread of mapped) byId.set(thread.thread_id, thread);
      // The server states whether another page exists; fall back to the
      // short-page rule only when it does not say.
      const hasMore =
        data && typeof data === "object" && typeof data.has_more === "boolean"
          ? data.has_more
          : list.length >= pageSize;
      if (!hasMore || (cap !== null && byId.size >= cap)) break;
      offset += list.length;
    } catch (error) {
      const value = Array.from(byId.values());
      if (value.length > 0) {
        return {
          ok: true,
          value: cap === null ? value : value.slice(0, cap),
          incomplete: failed(error).error,
          resumeCursor: offset,
        };
      }
      console.error("Failed to fetch threads:", error);
      return failed(error);
    }
  }

  const value = Array.from(byId.values());
  return { ok: true, value: cap === null ? value : value.slice(0, cap) };
}

/**
 * LEGACY-COMPAT thread list: returns `[]` on failure for older external
 * callers. The workspace UI uses `fetchThreadsResult()` so a failed read keeps
 * the local archive visible and surfaces the server reason. New code MUST use
 * the `FetchResult` entry point.
 */
export async function fetchThreads(limit?: number): Promise<Thread[]> {
  const result = await fetchThreadsResult(limit);
  return result.ok ? result.value : [];
}

export interface CreateThreadOptions {
  /** Specialist bot owning this conversation — stored on the server thread. */
  botName?: string | null;
  projectId?: string | null;
  /**
   * Filesystem workspace recorded on the thread row.
   *
   * This is how a project owns a conversation durably: the project's folder is
   * written here, and both the project conversation list and the chat list
   * resolve the project from it. It is also the agent's filesystem jail, so it
   * must be a real directory. `project_id` alone is advisory metadata.
   */
  workspace?: string | null;
}

export async function createThread(title?: string, opts?: CreateThreadOptions): Promise<string> {
  const metadata: Record<string, string> = { title: title || "New Conversation" };
  if (opts?.botName) metadata["bot_name"] = opts.botName;
  const body: Record<string, unknown> = {
    metadata,
    ...(opts?.botName ? { assistant_id: opts.botName } : {}),
    ...(opts?.projectId ? { project_id: opts.projectId } : {}),
    ...(opts?.workspace ? { workspace: opts.workspace } : {}),
  };
  const res = await apiFetch(`/threads`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!res.ok) {
    let detail: string | null = null;
    try {
      const body = await res.clone().json();
      const candidate = body && typeof body === "object" ? (body.detail ?? body.error) : null;
      detail = typeof candidate === "string" && candidate ? candidate : null;
    } catch {
      /* Keep the status-only reason. */
    }
    throw new ApiClientError("http", res.status, detail);
  }
  const data = await res.json();
  if (!data || typeof data.thread_id !== "string" || !data.thread_id) {
    throw new Error("The server created an unreadable thread record.");
  }
  return data.thread_id;
}

/** Extract readable text from LangChain-style message content (string or block list). */
function textOf(content: unknown): string {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) {
    return content
      .map((b) => {
        if (typeof b === "string") return b;
        if (b && typeof b === "object") {
          const blk = b as Record<string, unknown>;
          if (typeof blk["text"] === "string") return blk["text"];
          if (blk["type"] === "tool_use") return `[tool: ${text(blk["name"], "unknown")}]`;
          if (blk["type"] === "image" || blk["type"] === "image_url") return "[image]";
          return JSON.stringify(blk);
        }
        return "";
      })
      .filter(Boolean)
      .join("\n");
  }
  if (content && typeof content === "object") return JSON.stringify(content);
  return "";
}

/**
 * Honest thread history: failure comes back as `{ ok: false }`, never as an
 * empty conversation. Use this from every surface that can show "this chat
 * has no messages".
 */
const HISTORY_PAGE_SIZE = 200;
const MAX_HISTORY_TOOL_OUTPUT_CHARS = 4000;
type ToolHistoryResult = {
  callId: string;
  runId: string;
  name: string;
  status: ToolCallStatus;
  output: string;
  ambiguous?: boolean;
};
const TOOL_RESULT_TYPES = new Set(["tool", "ToolMessage", "tool_message"]);

function historyRunId(row: Record<string, unknown>, inner: Record<string, unknown> = row): string {
  return typeof row["run_id"] === "string"
    ? row["run_id"]
    : typeof inner["run_id"] === "string"
      ? inner["run_id"]
      : "";
}

function toolHistoryKey(runId: string, callId: string): string {
  return JSON.stringify([runId, callId]);
}

/**
 * Index every tool result in a feed by the call it answers.
 *
 * A persisted `tool_calls` entry carries only `{id, name, args, type}` - the
 * backend journals the *call*, not its outcome, on the assistant message. The
 * outcome lives on the separate `llm.tool.result` row, matched by
 * `tool_call_id`. Without this index every call restored from history is
 * statusless, and a statusless call renders as still-running with "no result
 * reported" - so a run that completed successfully is displayed as unfinished
 * work, on every reload, for every turn.
 *
 * The result row's own `status` is the authority, and the journal now writes an
 * honest one (an `Error: ...` tool return is recorded as an error rather than a
 * success). An unreported or unknown verdict settles as `unknown`, never as a
 * successful operation. Use the live reducer's precedence for persisted rows too.
 */
export function indexToolResultStatuses(rows: unknown[]): Map<string, ToolCallStatus> {
  // Legacy callers index by call ID alone. If multiple runs reuse it, that
  // unscoped lookup cannot honestly choose one of their outcomes.
  const statuses = new Map<string, ToolCallStatus>();
  const scopes = new Map<string, string>();
  for (const result of indexToolResults(rows).values()) {
    const collision = scopes.has(result.callId) && scopes.get(result.callId) !== result.runId;
    statuses.set(result.callId, collision || result.ambiguous ? "unknown" : result.status);
    if (!scopes.has(result.callId)) scopes.set(result.callId, result.runId);
  }
  return statuses;
}

/** Matching result text and verdict travel together, never as an assistant bubble. */
function indexToolResults(rows: unknown[]): Map<string, ToolHistoryResult> {
  const results = new Map<string, ToolHistoryResult>();
  const owners = new Map<string, Set<string>>();
  for (const [index, value] of rows.entries()) {
    if (value === null || typeof value !== "object") continue;
    const row = value as Record<string, unknown>;
    const content = row["content"];
    const inner =
      content !== null && typeof content === "object" ? (content as Record<string, unknown>) : row;
    const runId = historyRunId(row, inner);
    const toolCalls = inner["tool_calls"];
    for (const callValue of Array.isArray(toolCalls) ? toolCalls : []) {
      const call = asRecord(callValue);
      if (typeof call["id"] !== "string" || !call["id"]) continue;
      const key = toolHistoryKey(runId, call["id"]);
      const owner = text(
        inner["id"] ||
          row["id"] ||
          (row["seq"] !== undefined ? `seq-${text(row["seq"])}` : `row-${index}`),
      );
      const seen = owners.get(key) ?? new Set<string>();
      seen.add(owner);
      owners.set(key, seen);
    }
    if (!TOOL_RESULT_TYPES.has(text(inner["type"] || inner["role"]))) continue;
    const callId = typeof inner["tool_call_id"] === "string" ? inner["tool_call_id"] : "";
    if (!callId) continue;
    // A later result wins only within this exact run/call identity.
    const output = textOf(inner["content"]);
    results.set(toolHistoryKey(runId, callId), {
      callId,
      runId,
      name: typeof inner["name"] === "string" ? inner["name"] : "",
      status: honestToolStatus(inner),
      output:
        output.length > MAX_HISTORY_TOOL_OUTPUT_CHARS
          ? `${output.slice(0, MAX_HISTORY_TOOL_OUTPUT_CHARS)}\n[+${output.length - MAX_HISTORY_TOOL_OUTPUT_CHARS} chars truncated]`
          : output,
    });
  }
  for (const [key, result] of results) {
    if ((owners.get(key)?.size ?? 0) > 1) result.ambiguous = true;
  }
  return results;
}

function resultForHistoryCall(
  results: Map<string, ToolHistoryResult> | undefined,
  runId: string,
  call: Record<string, unknown>,
) {
  if (typeof call["id"] !== "string" || !call["id"]) return {};
  const result = results?.get(toolHistoryKey(runId, call["id"]));
  if (!result || result.ambiguous || (result.name && result.name !== call["name"])) return {};
  return { status: result.status, output: result.output };
}

function historyToolCall(
  value: unknown,
  results: Map<string, ToolHistoryResult> | undefined,
  runId: string,
  defaults?: { id: string; name: string; failed: true },
) {
  const call = asRecord(value);
  const mapped = {
    id: asString(call["id"]) || defaults?.id || "",
    name: asString(call["name"]) || defaults?.name || "",
    args: asRecord(call["args"]),
  };
  if (defaults) return { ...mapped, status: "failed" as const };
  return { ...mapped, ...resultForHistoryCall(results, runId, call) };
}

function messageFromRow(
  message: unknown,
  index: number,
  toolResults?: Map<string, ToolHistoryResult>,
): ChatMessage[] {
  if (message === null || typeof message !== "object") return [];
  const row = message as Record<string, unknown>;
  // Event-store row shape (current backend).
  if ("event_type" in row || "seq" in row) {
    const content = row["content"];
    const inner =
      content !== null && typeof content === "object" ? (content as Record<string, unknown>) : {};
    const messageType = text(inner["type"]);
    const eventType = text(row["event_type"]);
    let role: ChatMessage["role"] = "assistant";
    if (messageType === "human" || eventType === "human_message") role = "user";
    else if (messageType === "system") role = "system";
    else if (TOOL_RESULT_TYPES.has(messageType)) return [];
    const messageText = textOf(inner["content"] ?? row["content"] ?? "");
    const feedback = row["feedback"] as { rating?: unknown } | null | undefined;
    const rating = feedback?.rating === 1 || feedback?.rating === -1 ? feedback.rating : undefined;
    // The plan is read back off the stored message so a reloaded thread still
    // shows the steps that produced its answer. Absent simply means the run
    // never published one -- never an empty list, which would render as an
    // agent that planned nothing rather than one that never said.
    const storedTodos = todosFromStored(
      asRecord(inner["additional_kwargs"])["todos"] ?? row["todos"],
    );
    const toolCalls = Array.isArray(inner["tool_calls"]) ? inner["tool_calls"] : [];
    const invalidToolCalls = Array.isArray(inner["invalid_tool_calls"])
      ? inner["invalid_tool_calls"]
      : [];
    const runId = historyRunId(row, inner);
    return [
      {
        id: text(
          inner["id"] || (row["seq"] !== undefined ? `seq-${text(row["seq"])}` : `msg-${index}`),
        ),
        role,
        content: messageText,
        thinking: asString(asRecord(inner["additional_kwargs"])["thinking"]),
        ...(storedTodos?.length ? { todos: storedTodos } : {}),
        toolCalls: [
          ...toolCalls.map((toolCallValue) => historyToolCall(toolCallValue, toolResults, runId)),
          ...invalidToolCalls.map((toolCallValue, toolIndex) => {
            return historyToolCall(toolCallValue, undefined, runId, {
              id: `invalid-${index}-${toolIndex}`,
              name: "invalid_tool",
              failed: true,
            });
          }),
        ],
        // `null` when the Gateway stamped no time — never "now". Painting the
        // page-load instant onto an unstamped history row makes a fabricated
        // time indistinguishable from a measured one (see lib/time.ts).
        createdAt: asString(row["created_at"]) || asString(inner["created_at"]) || null,
        sequence: typeof row["seq"] === "number" ? row["seq"] : undefined,
        raw: message,
        runId: asString(row["run_id"]) || undefined,
        rating,
      } as ChatMessage,
    ];
  }

  // Legacy LangChain message shape (kept for cached/offline data).
  if (TOOL_RESULT_TYPES.has(String(row["type"] || row["role"]))) return [];
  const legacyTodos = todosFromStored(asRecord(row["additional_kwargs"])["todos"]);
  const legacyToolCalls = Array.isArray(row["tool_calls"]) ? row["tool_calls"] : [];
  return [
    {
      id: asString(row["id"]) || `msg-${index}`,
      role: row["type"] === "human" || row["role"] === "user" ? "user" : "assistant",
      content: typeof row["content"] === "string" ? row["content"] : JSON.stringify(row["content"]),
      thinking: asString(asRecord(row["additional_kwargs"])["thinking"]),
      ...(legacyTodos?.length ? { todos: legacyTodos } : {}),
      toolCalls: legacyToolCalls.map((toolCallValue) =>
        historyToolCall(toolCallValue, toolResults, historyRunId(row)),
      ),
      createdAt: asString(row["created_at"]) || null,
      raw: message,
    } as ChatMessage,
  ];
}

/**
 * Read a stored plan back off a message row.
 *
 * Accepts both the wire shape (`{content, status}`) and the older `title`
 * spelling, and rejects anything without usable text so a malformed row
 * degrades to "no plan" instead of rendering empty checkboxes.
 */
function todosFromStored(value: unknown): TodoItem[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const items: TodoItem[] = [];
  for (const entry of value.slice(0, 200)) {
    if (!entry || typeof entry !== "object") continue;
    const raw = entry as Record<string, unknown>;
    const content =
      typeof raw["content"] === "string"
        ? raw["content"]
        : typeof raw["title"] === "string"
          ? raw["title"]
          : "";
    const trimmed = content.trim();
    if (!trimmed) continue;
    const status =
      typeof raw["status"] === "string" && TODO_STATUSES.has(raw["status"])
        ? (raw["status"] as TodoItem["status"])
        : "pending";
    items.push({
      id: typeof raw["id"] === "string" && raw["id"] ? raw["id"] : `todo-${items.length}`,
      content: trimmed.length > 500 ? `${trimmed.slice(0, 499).trimEnd()}…` : trimmed,
      status,
      index: items.length,
    });
  }
  return items;
}

/**
 * Collapse feed rows that resolve to the same message id.
 *
 * The render list keys messages by `msg.id`, so two rows carrying the same id
 * — a re-journaled turn, or a legacy row whose message id equals the run id —
 * crash the chat view with a React duplicate-key error. The local archive merge
 * (`mergeMessages`) already treats same-id rows as one message; the direct
 * server-history path applies the same rule so both paths agree. First
 * occurrence wins: the feed is chronological, so the earliest row is the
 * canonical write of the message.
 */
function uniqueMessages(messages: ChatMessage[]): ChatMessage[] {
  const seen = new Set<string>();
  return messages.filter((message) => {
    if (seen.has(message.id)) return false;
    seen.add(message.id);
    return true;
  });
}

export async function fetchThreadHistoryResult(
  threadId: string,
): Promise<FetchResult<ChatMessage[]>> {
  // The message feed is backward-paginated with a sequence cursor. Walk all
  // pages so reopening a long chat never silently drops its oldest turns.
  // `pages` is newest-first; `beforeSeq` always holds the cursor of the most
  // recent ACCEPTED page, which is exactly where a truncated walk resumes.
  const pages: unknown[][] = [];
  let beforeSeq: number | undefined;
  const seenCursors = new Set<number>();

  while (true) {
    try {
      const query = new URLSearchParams({ limit: String(HISTORY_PAGE_SIZE) });
      if (beforeSeq !== undefined) query.set("before_seq", String(beforeSeq));
      const res = await fetchWithTimeout(
        `/threads/${encodeURIComponent(threadId)}/messages/page?${query.toString()}`,
      );
      if (!res.ok) throw new Error(`Thread history failed (HTTP ${res.status}).`);
      const data = await res.json();
      const isPage = Boolean(
        data && typeof data === "object" && !Array.isArray(data) && Array.isArray(data.data),
      );
      let page: unknown[];
      if (isPage) page = data.data;
      else if (Array.isArray(data)) page = data;
      else if (data && typeof data === "object" && Array.isArray(data.messages))
        page = data.messages;
      else throw new Error("The server returned an unreadable message page.");

      // A bare array is the legacy endpoint shape and has no cursor contract.
      if (!isPage) {
        pages.push(page);
        break;
      }
      if (data.has_more !== true) {
        // The server says this is the oldest page; the walk is complete.
        pages.push(page);
        break;
      }
      const nextCursor = Number(data.next_before_seq);
      if (
        !Number.isSafeInteger(nextCursor) ||
        nextCursor < 1 ||
        seenCursors.has(nextCursor) ||
        (beforeSeq !== undefined && nextCursor >= beforeSeq)
      ) {
        // The cursor is validated BEFORE the page is accepted: a page we cannot
        // place in the sequence would otherwise re-deliver rows the caller
        // already has, rendering a duplicated turn.
        throw new Error("Thread history pagination returned a non-decreasing or invalid cursor.");
      }
      seenCursors.add(nextCursor);
      pages.push(page);
      beforeSeq = nextCursor;
    } catch (error) {
      const rows = pages.slice().reverse().flat();
      const toolResults = indexToolResults(rows);
      const partial = rows.flatMap((message, index) => messageFromRow(message, index, toolResults));
      if (partial.length > 0) {
        return {
          ok: true,
          value: uniqueMessages(partial),
          incomplete: failed(error).error,
          // The last accepted cursor, not the newest page's: a later page's
          // cursor would skip everything already fetched.
          ...(beforeSeq !== undefined ? { resumeCursor: beforeSeq } : {}),
        };
      }
      console.error("Failed to fetch thread history:", error);
      // A server answer keeps its status: "this thread is gone" (404) is a
      // fact the caller must be able to act on, not a generic failure.
      const status =
        error instanceof ApiClientError && error.kind === "http" ? error.status : undefined;
      return status === undefined ? failed(error) : { ...failed(error), status };
    }
  }

  const rows = pages.slice().reverse().flat();
  // Built from every page fetched, so a call on page 1 still resolves against
  // its result even when the result lands on page 2.
  const toolResults = indexToolResults(rows);
  return {
    ok: true,
    value: uniqueMessages(
      rows.flatMap((message, index) => messageFromRow(message, index, toolResults)),
    ),
  };
}

/**
 * LEGACY-COMPAT thread history: returns `[]` on failure for older external
 * callers. The workspace UI and thread utilities use
 * `fetchThreadHistoryResult()` so a server failure can fall back to the
 * complete local archive without looking like a confirmed empty conversation.
 */
export async function fetchThreadHistory(threadId: string): Promise<ChatMessage[]> {
  const result = await fetchThreadHistoryResult(threadId);
  return result.ok ? result.value : [];
}

// Free-model catalog is served by the runtime/DB, never embedded in the bundle.
export const BUILTIN_FREE_MODELS: AIModel[] = [];

export interface ProviderModelItem {
  id: string;
  name: string;
  model_id: string;
  supports_thinking?: boolean;
  description?: string;
}

export interface LLMProviderCatalogItem {
  id: string;
  name: string;
  category:
    | "keyless_free"
    | "recurring_free"
    | "free_gateway"
    | "trial_credits"
    | "paid"
    | "custom";
  key_env: string | null;
  configured: boolean;
  masked_key: string | null;
  portal_url: string;
  free_tier_note: string;
  base_url: string | null;
  default_models: ProviderModelItem[];
}

/**
 * One `/api/models` row, carrying the Gateway's default verdict.
 *
 * `default` is a boolean because the server computes it from its own
 * configured default id: a row is either that model or it is not. A row that
 * did not report the flag falls back to the top-level id match, and with no id
 * declared every row is `false` (the Gateway has no default to be).
 */
export interface CatalogModel extends AIModel {
  default: boolean;
}

/**
 * One `GET /api/models` read: the configured models plus the server-declared
 * reasoning-effort vocabulary.
 *
 * The ladder and labels travel with the models on purpose. A client that
 * hardcodes its own copy of the rung order/labels drifts the moment a provider
 * adds a level, and the drift is invisible — the picker just shows a name the
 * server has never heard of. An absent field means an older Gateway, so the
 * caller's fallback vocabulary applies; it is never invented as an empty list.
 */
export interface ModelCatalog {
  models: CatalogModel[];
  /**
   * The Gateway's configured default model id, or `null` when it declares
   * none (or the read failed). A view preselects from this instead of
   * guessing the first row.
   */
  defaultModel: string | null;
  /** Canonical effort rungs, weakest → strongest. */
  reasoningEffortLevels: string[];
  /** Display label per rung, keyed by the names above. */
  reasoningEffortLabels: Record<string, string>;
}

/**
 * The vocabulary a read that carried none must fall back to.
 *
 * Aliased from `reasoning-effort.ts` so the ladder has exactly one definition;
 * the two modules must never disagree about rung order.
 */
export const FALLBACK_EFFORT_LEVELS: readonly string[] = FALLBACK_LADDER;

export async function fetchModelCatalog(): Promise<ModelCatalog> {
  try {
    const res = await apiFetch(`/models`);
    if (!res.ok) throw new Error("Models endpoint error");
    const data = await res.json();
    // The Gateway's configured default travels twice: as this id and as a
    // per-row flag. Keep both facts mapped so a view can mark or preselect.
    const defaultModelId =
      typeof data.default_model === "string" && data.default_model ? data.default_model : null;
    const serverModels: CatalogModel[] = (data.models || []).map((m: unknown) => {
      const row = asRecord(m);
      const id = asString(row["id"]) || asString(row["name"]);
      const isFree = Boolean(row["is_free"] || id.startsWith("free:") || id === "alpha-free");
      // A reported row flag wins; an absent one is resolved from the id.
      const rowDefault = typeof row["default"] === "boolean" ? row["default"] : null;
      const freeStatus = asString(row["free_status"]) || (isFree ? "no_key_free" : null);
      return {
        id,
        name: asString(row["display_name"]) || asString(row["name"]) || id,
        provider:
          asString(row["provider"]) ||
          (id.startsWith("free:") ? (id.split(":")[1] ?? "Standard") : "Standard"),
        description: asString(row["description"]),
        is_free: isFree,
        ...(freeStatus !== null ? { free_status: freeStatus } : {}),
        quota_type: asString(row["quota_type"]) || (isFree ? "keyless_free" : "paid"),
        // Read the capability fields the server actually sends. The previous
        // mapping read `supports_tools`/`supports_reasoning`, which
        // `ModelResponse` has never contained, so both stayed permanently
        // `undefined` and every capability badge read as unknown.
        supports_vision:
          typeof row["supports_vision"] === "boolean" ? row["supports_vision"] : null,
        supports_tools: typeof row["supports_tools"] === "boolean" ? row["supports_tools"] : null,
        supports_reasoning:
          typeof row["supports_reasoning"] === "boolean"
            ? row["supports_reasoning"]
            : typeof row["supports_thinking"] === "boolean"
              ? row["supports_thinking"]
              : null,
        supports_reasoning_effort:
          typeof row["supports_reasoning_effort"] === "boolean"
            ? row["supports_reasoning_effort"]
            : null,
        // Absent stays absent: an entry that declared no ladder must keep
        // reading as "no effort control" rather than "declares zero levels".
        ...(Array.isArray(row["reasoning_efforts"])
          ? { reasoning_efforts: row["reasoning_efforts"] as string[] }
          : {}),
        ...(typeof row["default_reasoning_effort"] === "string" && row["default_reasoning_effort"]
          ? { default_reasoning_effort: row["default_reasoning_effort"] }
          : {}),
        // `null` (not 0, not "") because these are "not reported" facts.
        context_window: typeof row["context_window"] === "number" ? row["context_window"] : null,
        default: rowDefault ?? (defaultModelId !== null && id === defaultModelId),
        ...(typeof row["input_price_per_million"] === "number" ||
        typeof row["output_price_per_million"] === "number"
          ? {
              pricing: {
                currency: "USD",
                input_per_million:
                  typeof row["input_price_per_million"] === "number"
                    ? row["input_price_per_million"]
                    : null,
                output_per_million:
                  typeof row["output_price_per_million"] === "number"
                    ? row["output_price_per_million"]
                    : null,
              },
            }
          : {}),
      };
    });
    const seen = new Set(serverModels.map((m) => m.id));
    for (const fm of BUILTIN_FREE_MODELS) {
      if (!seen.has(fm.id)) {
        serverModels.push({ ...fm, default: defaultModelId !== null && fm.id === defaultModelId });
        seen.add(fm.id);
      }
    }
    const levels =
      Array.isArray(data.reasoning_effort_levels) && data.reasoning_effort_levels.length > 0
        ? data.reasoning_effort_levels
        : FALLBACK_EFFORT_LEVELS;
    const labels =
      data.reasoning_effort_labels && typeof data.reasoning_effort_labels === "object"
        ? data.reasoning_effort_labels
        : {};
    return {
      models: serverModels,
      defaultModel: defaultModelId,
      reasoningEffortLevels: levels,
      reasoningEffortLabels: labels,
    };
  } catch {
    // A failed read measured nothing: no default is claimed for the fallback.
    return {
      models: BUILTIN_FREE_MODELS.map((model) => ({ ...model, default: false })),
      defaultModel: null,
      reasoningEffortLevels: [...FALLBACK_EFFORT_LEVELS],
      reasoningEffortLabels: {},
    };
  }
}

export async function fetchAvailableModels(): Promise<AIModel[]> {
  return (await fetchModelCatalog()).models;
}

export async function fetchProvidersCatalog(): Promise<LLMProviderCatalogItem[]> {
  // Rejects on failure, with the server's own reason.
  //
  // This used to end in `catch { return [] }`, which made a broken gateway
  // indistinguishable from a Gateway that genuinely has no bring-your-own
  // providers. That matters because the only caller, SettingsSection, already
  // does the honest thing: it pairs this read with `.catch(...)` and drives a
  // `providersCatalogUnavailable` state off the rejection, with a comment
  // stating that an empty list must mean "the call failed" rather than "no
  // providers". The swallow made that branch unreachable - `ok` was always
  // `true`, the unavailable state never rendered, and the settings page
  // confidently listed zero providers.
  //
  // The catalog is the server's authority on which providers exist; a
  // hand-copied browser fallback is exactly the second source of truth that
  // drifts (it is how `union-alpha` came to advertise thinking support the
  // backend rejects). So there is nothing to fall back *to* - only something
  // to report.
  const res = await apiFetch(`/models/providers`);
  return await res.json();
}

export async function configureProviderCredentials(payload: {
  provider: string;
  api_key?: string;
  base_url?: string;
  model_id?: string;
  display_name?: string;
  remove?: boolean;
}): Promise<{
  success: boolean;
  provider: string;
  configured: boolean;
  masked_key?: string | null;
  message: string;
}> {
  const res = await apiFetch(`/models/providers/configure`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  if (!res.ok) {
    const errText = await res.text();
    throw new Error(errText || `Failed to configure provider (${res.status})`);
  }
  return res.json();
}

export async function probeFreeModels(): Promise<{
  probes: Record<string, unknown>;
  synced_models_count: number;
  available_models: unknown[];
}> {
  const res = await apiFetch(`/models/free/probe`, {
    method: "POST",
  });
  if (!res.ok) {
    throw new Error(`Probe failed (${res.status})`);
  }
  return res.json();
}

/**
 * One `/api/commands` row: the shared palette shape plus the registry's own
 * executable verdict.
 *
 * `has_handler` answers "is a handler bound?", `executable` answers "may it run
 * right now?" (the catalog switch is on, a handler exists, and no review gate
 * blocks it). They are different facts: a handled row can still be
 * non-executable while the catalog is disabled or a command is gated.
 */
export interface CommandCatalogEntry extends SlashCommandInfo {
  /** The server's executable verdict; `null` when the row did not report one. */
  executable: boolean | null;
}

/**
 * The whole `/api/commands` answer.
 *
 * The catalog-level switch and executable count are part of the contract: a
 * client that reads only the rows cannot tell a disabled catalog from an
 * enabled one whose rows all happen to be gated.
 */
export interface CommandCatalog {
  /** The server's command subsystem switch; `null` when not reported. */
  enabled: boolean | null;
  /** How many rows the server counts as executable; `null` when not reported. */
  executable: number | null;
  commands: CommandCatalogEntry[];
}

/**
 * Normalize one backend registry row into the composer's `SlashCommandInfo`.
 *
 * The backend serves rows under `name` (plus `action`, `has_handler`,
 * `executable`, `review_gate`, `aliases`); the palette expects a `command`
 * spelling with the leading slash. Rows without a usable name are dropped
 * rather than passed through, because `command.toLowerCase()` in the palette
 * merge would crash the whole conversation view on one malformed row.
 */
function toSlashCommandInfo(row: Record<string, unknown>): CommandCatalogEntry | null {
  const rawName = row["command"] ?? row["name"];
  const name = typeof rawName === "string" ? rawName.trim().replace(/^\/+/, "") : "";
  if (!name) return null;
  return {
    command: `/${name}`,
    category: typeof row["category"] === "string" ? row["category"] : "general",
    description: typeof row["description"] === "string" ? row["description"] : "",
    usage: typeof row["usage"] === "string" ? row["usage"] : `/${name}`,
    is_core: row["is_core"] === true || row["built_in"] === true,
    is_autonomous_trigger: row["is_autonomous_trigger"] === true,
    requires_approval: row["requires_approval"] === true || row["review_gate"] === true,
    // Tri-state on purpose: only a boolean is the registry's measurement.
    // Omitted stays null so the palette renders "unreported" instead of
    // claiming runnable (or not) on the server's behalf.
    has_handler: typeof row["has_handler"] === "boolean" ? row["has_handler"] : null,
    executable: typeof row["executable"] === "boolean" ? row["executable"] : null,
  };
}

/**
 * The full command catalog read.
 *
 * A failed registry read is NOT "the server has no commands". `apiFetch`
 * already rejects on every non-2xx and on a transport failure, carrying the
 * gateway's own `detail`; resolving `[]` here collapsed a down backend and a
 * 500 into the same value as a genuinely empty registry, so the composer
 * silently kept its built-in list and disclosed nothing. Propagate instead.
 */
export async function fetchCommandCatalog(
  category?: string,
  coreOnly?: boolean,
): Promise<CommandCatalog> {
  try {
    const params = new URLSearchParams();
    if (category) params.append("category", category);
    if (coreOnly) params.append("core_only", "true");
    const res = await apiFetch(`/api/commands?${params.toString()}`);
    const data = await res.json();
    const rows: unknown[] = Array.isArray(data.commands) ? data.commands : [];
    return {
      // Only a boolean is the server's answer; an absent switch is
      // "not reported" and must never read as enabled.
      enabled: typeof data.enabled === "boolean" ? data.enabled : null,
      executable: typeof data.executable === "number" ? data.executable : null,
      commands: rows
        .map((row: unknown) => toSlashCommandInfo((row ?? {}) as Record<string, unknown>))
        .filter((row): row is CommandCatalogEntry => row !== null),
    };
  } catch (err) {
    throw err instanceof Error ? err : new ApiClientError("response");
  }
}

/** Rows-only view of the same read, kept for callers that do not need the switch. */
export async function fetchCommands(
  category?: string,
  coreOnly?: boolean,
): Promise<SlashCommandInfo[]> {
  return (await fetchCommandCatalog(category, coreOnly)).commands;
}

export async function searchCommands(q: string): Promise<CommandCatalogEntry[]> {
  try {
    const res = await apiFetch(`/api/commands/search?q=${encodeURIComponent(q)}`);
    const data = await res.json();
    const rows: unknown[] = Array.isArray(data.commands) ? data.commands : [];
    return rows
      .map((row: unknown) => toSlashCommandInfo((row ?? {}) as Record<string, unknown>))
      .filter((row): row is CommandCatalogEntry => row !== null);
  } catch (err) {
    // Same contract as fetchCommands: a failed search must not render as
    // "no command matches" — that is how a broken search looks like a real
    // "there is no such command".
    throw err instanceof Error ? err : new ApiClientError("response");
  }
}

export async function executeSlashCommand(
  command: string,
  context?: Record<string, unknown>,
): Promise<SlashCommandResult> {
  const res = await apiFetch(`/api/commands/execute`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ command, context }),
  });
  if (!res.ok) {
    throw new Error(`Command execution failed with status: ${res.status}`);
  }
  return res.json();
}

export async function autoTriggerCommand(
  prompt: string,
  phase?: string,
  autoExecute: boolean = true,
  context?: Record<string, unknown>,
): Promise<AutonomousDetection> {
  const res = await apiFetch(`/api/commands/auto-trigger`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ prompt, phase, auto_execute: autoExecute, context }),
  });
  if (!res.ok) {
    throw new Error(`Auto trigger failed: ${res.status}`);
  }
  return res.json();
}
