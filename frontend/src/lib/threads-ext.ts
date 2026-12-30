import { asRecord } from "./api-envelope";
import { asList, get, pick, send } from "./http";

export interface ThreadGoal {
  goal: string | null;
  status: string | null;
  created_at: string | null;
  updated_at: string | null;
  continuation_count: number | null;
  max_continuations: number | null;
  no_progress_count: number | null;
  max_no_progress_continuations: number | null;
  last_evaluation: ThreadGoalEvaluation | null;
}

interface ThreadGoalEvaluation {
  satisfied: boolean | null;
  blocker: string | null;
  reason: string | null;
  evidence_summary: string | null;
  run_id: string | null;
  evaluated_at: string | null;
  stand_down_reason: string | null;
}

/** Title from a ThreadResponse record: metadata.title, then values.title, else fallback. */
/**
 * The title a thread actually has, per the Gateway.
 *
 * `GET/POST /threads` omits `title` entirely for a thread that has never been
 * titled — measured live: all 31 rows from `/api/threads/search` came back with
 * keys `created_at, interrupts, metadata, status, thread_id, updated_at, values`
 * and **no** `title`. The title can live on the row, in `metadata`, or in
 * `values`, so every reader must go through here instead of touching
 * `thread.title` directly: a bare `thread.title.toLowerCase()` threw
 * `TypeError: Cannot read properties of undefined (reading 'toLowerCase')` and
 * took down the whole app on load.
 */
export function threadTitle(thread: unknown): string {
  const t = asRecord(thread) ?? {};
  const meta = asRecord(t["metadata"]) ?? {};
  const values = asRecord(t["values"]) ?? {};
  const title = t["title"] ?? meta["title"] ?? values["title"];
  return typeof title === "string" && title ? title : "Untitled";
}

export async function searchThreads(
  query: string,
  limit = 20,
): Promise<Array<Record<string, unknown>>> {
  // The API pages owner-scoped rows in the active database (SurrealDB in the
  // local alpha setup). Walk every bounded page before applying the UI query.
  const pageSize = 200;
  const all: Array<Record<string, unknown>> = [];
  let offset = 0;
  let previousBoundary = "";
  while (true) {
    const data = await send<unknown>("/threads/search", "POST", { limit: pageSize, offset });
    const page = asList(data, ["threads", "results", "data"]);
    // A server that ignores `offset` would return the same page forever.
    const boundary =
      page.length > 0
        ? `${String(pick(page[0], ["thread_id", "id"], ""))}:${String(pick(page[page.length - 1], ["thread_id", "id"], ""))}`
        : "";
    if (page.length === pageSize && boundary && boundary === previousBoundary) {
      throw new Error(
        "Conversation search pagination did not advance; stopped to avoid an endless loop.",
      );
    }
    previousBoundary = boundary;
    all.push(...page);
    if (page.length < pageSize) break;
    offset += page.length;
  }
  const q = query.trim().toLowerCase();
  return all
    .map((thread) => ({
      thread_id: String(pick(thread, ["thread_id", "id"], "")),
      title: threadTitle(thread),
    }))
    .filter(
      (thread) =>
        !q || thread.thread_id.toLowerCase().includes(q) || thread.title.toLowerCase().includes(q),
    )
    .slice(0, limit);
}

export async function renameThread(threadId: string, title: string): Promise<void> {
  // PATCH /threads/{id} reads a top-level {title} (threads.rs `patch_thread`);
  // {metadata: {title}} is ignored and answers 200 without renaming.
  await send(`/threads/${encodeURIComponent(threadId)}`, "PATCH", { title });
}

export async function deleteThread(threadId: string): Promise<void> {
  await send(`/threads/${encodeURIComponent(threadId)}`, "DELETE");
}

export async function branchThread(
  threadId: string,
  opts?: { messageId?: string; title?: string },
): Promise<{ thread_id: string }> {
  // The copy route is POST /threads/{id}/fork (threads.rs `fork_thread`), whose
  // body is {name?, at_message_id?}. POST /branches creates a named branch row,
  // not a conversation, and rejects this body with 422.
  const d = await send<Record<string, unknown>>(
    `/threads/${encodeURIComponent(threadId)}/fork`,
    "POST",
    {
      ...(opts?.title ? { name: opts.title } : {}),
      ...(opts?.messageId ? { at_message_id: opts.messageId } : {}),
    },
  );
  return { thread_id: String(pick(d, ["thread_id", "new_thread_id", "id"], "")) };
}

export async function moveThread(threadId: string, projectId: string | null): Promise<void> {
  await send(`/threads/${encodeURIComponent(threadId)}/move`, "POST", { project_id: projectId });
}

function threadGoalFromResponse(value: unknown): ThreadGoal {
  if (!value || typeof value !== "object" || !("goal" in value)) {
    throw new Error("Gateway returned a malformed goal response.");
  }
  const raw = (value as Record<string, unknown>)["goal"];
  if (raw === null) {
    return {
      goal: null,
      status: null,
      created_at: null,
      updated_at: null,
      continuation_count: null,
      max_continuations: null,
      no_progress_count: null,
      max_no_progress_continuations: null,
      last_evaluation: null,
    };
  }
  // Older Gateway builds returned the objective directly as a string.
  if (typeof raw === "string") {
    return {
      goal: raw || null,
      status: null,
      created_at: null,
      updated_at: null,
      continuation_count: null,
      max_continuations: null,
      no_progress_count: null,
      max_no_progress_continuations: null,
      last_evaluation: null,
    };
  }
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("Gateway returned a malformed goal response.");
  }
  const record = raw as Record<string, unknown>;
  const objective = record["objective"] ?? record["text"] ?? record["goal"];
  const evaluation = record["last_evaluation"];
  const lastEvaluation =
    evaluation && typeof evaluation === "object" && !Array.isArray(evaluation)
      ? (evaluation as Record<string, unknown>)
      : null;
  const finiteNumber = (field: unknown): number | null =>
    typeof field === "number" && Number.isFinite(field) ? field : null;
  const text = (field: unknown): string | null => (typeof field === "string" ? field : null);
  return {
    goal: typeof objective === "string" && objective ? objective : null,
    status: text(record["status"]),
    created_at: text(record["created_at"]),
    updated_at: text(record["updated_at"]),
    continuation_count: finiteNumber(record["continuation_count"]),
    max_continuations: finiteNumber(record["max_continuations"]),
    no_progress_count: finiteNumber(record["no_progress_count"]),
    max_no_progress_continuations: finiteNumber(record["max_no_progress_continuations"]),
    last_evaluation: lastEvaluation
      ? {
          satisfied:
            typeof lastEvaluation["satisfied"] === "boolean" ? lastEvaluation["satisfied"] : null,
          blocker: text(lastEvaluation["blocker"]),
          reason: text(lastEvaluation["reason"]),
          evidence_summary: text(lastEvaluation["evidence_summary"]),
          run_id: text(lastEvaluation["run_id"]),
          evaluated_at: text(lastEvaluation["evaluated_at"]),
          stand_down_reason: text(lastEvaluation["stand_down_reason"]),
        }
      : null,
  };
}

export async function fetchGoal(threadId: string): Promise<ThreadGoal> {
  // A failed read must remain a failure. Returning {goal:null} made an
  // unavailable Gateway indistinguishable from a server-confirmed cleared goal.
  const d = await get<unknown>(`/threads/${encodeURIComponent(threadId)}/goal`);
  return threadGoalFromResponse(d);
}

export async function setGoal(threadId: string, goal: string): Promise<ThreadGoal> {
  // PUT /goal requires {objective} — {goal} is rejected with 422.
  const response = await send<unknown>(`/threads/${encodeURIComponent(threadId)}/goal`, "PUT", {
    objective: goal,
  });
  return threadGoalFromResponse(response);
}

export async function clearGoal(threadId: string): Promise<void> {
  await send(`/threads/${encodeURIComponent(threadId)}/goal`, "DELETE");
}

export async function compactThread(threadId: string): Promise<string> {
  // POST /compact returns {thread_id, compacted, summary} (threads.rs
  // `compact_thread`), where `compacted` is the NUMBER of messages folded, not
  // a boolean. An older shape sent {compacted: bool, removed_message_count,
  // preserved_message_count}.
  const d = await send<Record<string, unknown>>(
    `/threads/${encodeURIComponent(threadId)}/compact`,
    "POST",
    {},
  );
  const compacted =
    typeof d["compacted"] === "number" && Number.isFinite(d["compacted"])
      ? d["compacted"]
      : d["compacted"] === true
        ? 1
        : null;
  if (compacted !== null && compacted > 0) {
    const removed = compacted;
    const kept =
      typeof d["preserved_message_count"] === "number" &&
      Number.isFinite(d["preserved_message_count"])
        ? d["preserved_message_count"]
        : null;
    return `Context compacted: summarized ${removed} older message${removed === 1 ? "" : "s"}${kept === null ? "" : `, kept ${kept} recent`}.`;
  }
  if (compacted === 0) return "Nothing to compact — this conversation has no messages yet.";
  return String(
    pick(d, ["reason", "message", "summary"], "Nothing to compact — context is already fresh."),
  );
}

export interface TokenUsage {
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  contextPercent: number | null;
}

export async function fetchTokenUsage(threadId: string): Promise<TokenUsage | null> {
  try {
    // Backend: {thread_id, runs, tokens_in, tokens_out, cost_micros, steps}
    // (threads.rs `token_usage`) — there are no input_tokens/prompt_tokens keys
    // and no context measurement. The older record names are still accepted.
    const d = await get<Record<string, unknown>>(
      `/threads/${encodeURIComponent(threadId)}/token-usage`,
    );
    const input = pick(
      d,
      ["total_input_tokens", "tokens_in", "input_tokens", "prompt_tokens"],
      undefined,
    );
    const output = pick(
      d,
      ["total_output_tokens", "tokens_out", "output_tokens", "completion_tokens"],
      undefined,
    );
    if (
      typeof input !== "number" ||
      typeof output !== "number" ||
      !Number.isSafeInteger(input) ||
      !Number.isSafeInteger(output) ||
      input < 0 ||
      output < 0
    )
      return null;
    const total = pick(d, ["total_tokens"], input + output);
    if (typeof total !== "number" || !Number.isSafeInteger(total) || total < 0) return null;
    const ctx = d["context_usage"];
    const pct =
      ctx && typeof ctx === "object"
        ? ((ctx as Record<string, unknown>)["percent"] ??
          (ctx as Record<string, unknown>)["percentage"])
        : d["context_percent"];
    return {
      inputTokens: input,
      outputTokens: output,
      totalTokens: total,
      contextPercent:
        typeof pct === "number" && Number.isFinite(pct) && pct >= 0 ? Math.round(pct) : null,
    };
  } catch {
    return null;
  }
}
