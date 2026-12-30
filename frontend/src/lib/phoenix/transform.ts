/**
 * Shape bridges between the Phoenix runtime and the contracts this UI reads.
 *
 * The UI was written against a FastAPI gateway whose payloads differ from the
 * Rust runtime's in three ways, and every difference here is a translation
 * rather than a guess:
 *
 *  - the envelope: Phoenix answers `{"data": [...]}` where the UI reads a
 *    named list, and answers `{"models": [...]}` where Phoenix says
 *    `{"data": [...]}`;
 *  - the identifier: a conversation is `id` in Phoenix and `thread_id` in the
 *    contract the UI's client parses;
 *  - the message row: Phoenix stores content parts and tool calls; the UI
 *    reads a LangGraph-style row with a sequence number, a role and a
 *    tool-call list.
 *
 * Nothing here invents a value. A field Phoenix did not report stays absent,
 * and a field the UI needs but Phoenix does not publish is left out rather
 * than filled in with a plausible default.
 */

import { toolStatus } from "./sse";

/**
 * A JSON object, or an empty record for anything else.
 *
 * Intentionally the `{}` default (like `objectOr` in `../api-envelope`),
 * NOT `api-envelope`'s `record`, which returns `null`: relay callers index
 * the result directly, so the null default must not leak in here.
 */
export function record(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

/** A string field, or `fallback` when the value is absent or not a string. */
export function str(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

/** A finite number field, or `null` when the value is absent or not numeric. */
export function num(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** The rows of a list payload, whichever envelope carried them. */
export function rows(body: unknown, ...keys: string[]): unknown[] {
  if (Array.isArray(body)) return body;
  const rec = record(body);
  for (const key of keys) {
    if (Array.isArray(rec[key])) return rec[key] as unknown[];
  }
  return [];
}

/* ── Conversations ──────────────────────────────────────────────────────── */

/**
 * A Phoenix thread row as the conversation list contract.
 *
 * The UI's client requires `thread_id` to be a non-empty string and reads the
 * title from `metadata.title`, `values.title` or `title`. Phoenix reports the
 * title on the row itself, so it is copied there rather than invented in a
 * metadata wrapper.
 */
export function toThreadRow(row: unknown): Record<string, unknown> {
  const source = record(row);
  const id = str(source["id"]);
  return {
    thread_id: id,
    title: str(source["title"]),
    created_at: str(source["created_at"]),
    updated_at: str(source["updated_at"]),
    ...(source["workspace"] ? { workspace: source["workspace"] } : {}),
  };
}

/** The conversation list envelope the UI's client reads. */
export function threadList(body: unknown): Record<string, unknown> {
  return { threads: rows(body, "data", "threads").map(toThreadRow) };
}

/** Map native persisted usage names without inventing missing measurements. */
export function threadTokenUsage(body: unknown): Record<string, unknown> {
  const source = record(body);
  const usage = { ...source };
  if (!("total_input_tokens" in source) && "tokens_in" in source)
    usage["total_input_tokens"] = source["tokens_in"];
  if (!("total_output_tokens" in source) && "tokens_out" in source)
    usage["total_output_tokens"] = source["tokens_out"];
  const input = usage["total_input_tokens"];
  const output = usage["total_output_tokens"];
  if (
    !("total_tokens" in source) &&
    typeof input === "number" &&
    typeof output === "number" &&
    Number.isSafeInteger(input) &&
    Number.isSafeInteger(output) &&
    input >= 0 &&
    output >= 0 &&
    Number.isSafeInteger(input + output)
  )
    usage["total_tokens"] = input + output;
  return usage;
}

/**
 * The body the runtime's create-thread route reads.
 *
 * The UI sends `metadata.title` (plus a bot and a project it owns); Phoenix
 * reads a flat `title`. The title is carried across, and the workspace is
 * only sent when the caller actually named one.
 */
export function createThreadRequest(body: unknown): Record<string, unknown> {
  const source = record(body);
  const metadata = record(source["metadata"]);
  const title = str(metadata["title"]) || str(source["title"]);
  const workspace = str(metadata["workspace"]) || str(source["workspace"]);
  return {
    ...(title ? { title } : {}),
    ...(workspace ? { workspace } : {}),
  };
}

/** The created conversation as the UI's client reads it. */
export function createThreadResponse(body: unknown): Record<string, unknown> {
  const source = record(body);
  const id = str(source["id"]) || str(source["thread_id"]);
  return {
    thread_id: id,
    title: str(source["title"]),
    created_at: str(source["created_at"]),
    updated_at: str(source["updated_at"]),
  };
}

/**
 * The body the runtime's thread search reads.
 *
 * The search route requires a query string, and the UI's paging walk sends
 * only a limit and an offset. An absent query is an empty query, which the
 * runtime treats as "everything".
 *
 * Forward the requested page. The Rust API applies the owner-scoped offset
 * in its selected conversation repository.
 */
export function searchThreadsRequest(body: unknown): Record<string, unknown> {
  const source = record(body);
  return {
    q: str(source["q"]),
    limit: Math.max(1, Math.min(200, Math.floor(num(source["limit"]) ?? 200))),
    offset: Math.max(0, Math.floor(num(source["offset"]) ?? 0)),
  };
}

/**
 * The searched conversations, as the UI's client reads them.
 *
 * The API returns an already paged list with metadata. Older runtimes that
 * return an unpaged data array retain the relay-side offset fallback.
 */
export function searchThreadsResponse(
  body: unknown,
  context?: { body?: unknown },
): Record<string, unknown> {
  const request = record(context?.body);
  const offset = num(request["offset"]) ?? 0;
  const limit = num(request["limit"]) ?? 200;
  const all = rows(body, "data", "threads").map(toThreadRow);
  const response = record(body);
  // The Phoenix API now pages in the database. Do not apply the requested
  // offset a second time at the gateway boundary.
  if (typeof response["offset"] === "number" && typeof response["has_more"] === "boolean") {
    return {
      threads: all,
      offset: response["offset"],
      limit: typeof response["limit"] === "number" ? response["limit"] : limit,
      has_more: response["has_more"],
    };
  }
  const start = Math.max(0, Math.floor(offset));
  const size = Math.max(0, Math.floor(limit));
  return { threads: all.slice(start, start + size) };
}

/* ── Messages ───────────────────────────────────────────────────────────── */

/**
 * The text of a Phoenix content-part list.
 *
 * The parts are stored as a JSON document. The runtime publishes them
 * parsed, but a value that arrives as the document's own text is read as
 * one — otherwise a reader would see the whole document as the message.
 */
export function partsText(parts: unknown): string {
  if (typeof parts === "string") {
    try {
      const parsed: unknown = JSON.parse(parts);
      if (parsed !== parts) return partsText(parsed);
    } catch {
      // Not a JSON document: it is the text.
    }
    return parts;
  }
  if (!Array.isArray(parts)) return "";
  return parts
    .map((part) => {
      if (typeof part === "string") return part;
      const block = record(part);
      return typeof block["text"] === "string" ? block["text"] : "";
    })
    .join("");
}

/** The tool calls a Phoenix message row carries. */
export function toolCallsOf(row: Record<string, unknown>): Array<Record<string, unknown>> {
  const calls = row["tool_calls"];
  if (!Array.isArray(calls)) return [];
  const mapped: Array<Record<string, unknown>> = [];
  for (const call of calls) {
    const source = record(call);
    const id = str(source["id"]);
    const name = str(source["name"]);
    if (!id && !name) continue;
    mapped.push({
      ...(id ? { id } : {}),
      ...(name ? { name } : {}),
      args: source["arguments"] ?? source["args"] ?? {},
    });
  }
  return mapped;
}

/** The Phoenix role as the role names the contract uses. */
function roleOf(row: Record<string, unknown>): "human" | "ai" | "tool" {
  const role = str(row["role"]).toLowerCase();
  if (role === "user" || role === "human") return "human";
  if (role === "tool" || role === "tool_result") return "tool";
  if (role === "system") return "ai";
  return "ai";
}

/**
 * One Phoenix message row as a contract row.
 *
 * The contract's "current backend" shape is the event-store row: a sequence
 * number, a content object carrying the role, the text and the tool calls.
 * The sequence number is the row's absolute position in the thread, so it is
 * stable across the pages the relay serves.
 *
 * A tool-result row carries the result of a call, not an answer, so it is
 * emitted in the tool shape: the contract's client files it against the call
 * it answers and keeps it out of the transcript.
 */
export function toMessageRow(row: unknown, seq: number): Record<string, unknown> {
  const source = record(row);
  const kind = roleOf(source);
  const id = str(source["id"]);
  const runId = str(source["run_id"]);
  const text = partsText(source["parts"]);
  const toolCalls = toolCallsOf(source);
  const content: Record<string, unknown> = {
    id,
    type: kind === "human" ? "human" : kind === "tool" ? "tool" : "ai",
    content: text,
    additional_kwargs: record(source["additional_kwargs"]),
  };
  if (kind !== "tool" && toolCalls.length) content["tool_calls"] = toolCalls;
  if (kind === "tool") {
    content["tool_call_id"] = str(source["tool_call_id"]);
    if (str(source["name"])) content["name"] = str(source["name"]);
    content["status"] = toolStatus(source["status"], source["is_error"] === true);
    // The history client joins this result to the exact call, without turning
    // the output into an assistant answer. Preserve its text and unknown verdict.
  }
  return {
    seq,
    event_type:
      kind === "human" ? "human_message" : kind === "tool" ? "tool_message" : "ai_message",
    content,
    created_at: str(source["created_at"]),
    ...(runId ? { run_id: runId } : {}),
  };
}

/** A message list as the contract's client reads it. */
export function messageList(body: unknown, offset = 0): Record<string, unknown> {
  return {
    messages: rows(body, "data", "messages").map((row, index) =>
      toMessageRow(row, offset + index + 1),
    ),
  };
}

/* ── Models ─────────────────────────────────────────────────────────────── */

/**
 * The model catalog as the UI's picker reads it.
 *
 * Phoenix reports the configured models with their provider, the context
 * window and the pricing; the picker wants a `models` list plus the
 * reasoning-effort vocabulary the server publishes. Phoenix publishes no
 * vocabulary, so the list is omitted and the picker falls back to its own
 * documented ladder rather than being told the server has none.
 */
export function modelCatalog(body: unknown): Record<string, unknown> {
  const source = record(body);
  const models = rows(source, "data", "models").map((entry) => {
    const model = record(entry);
    const id = str(model["id"]);
    const contextWindow = num(model["context_window"]);
    const pricing = record(model["pricing"]);
    const inputPrice = num(pricing["input_per_million"]);
    const outputPrice = num(pricing["output_per_million"]);
    return {
      id,
      name: str(model["display_name"]) || str(model["name"]) || id,
      provider: str(model["provider"]),
      model: str(model["model"]),
      description: str(model["description"]),
      ...(contextWindow === null ? {} : { context_window: contextWindow }),
      ...(inputPrice === null ? {} : { input_price_per_million: inputPrice }),
      ...(outputPrice === null ? {} : { output_price_per_million: outputPrice }),
    };
  });
  return {
    models,
    ...(source["default_model"] ? { default_model: source["default_model"] } : {}),
  };
}

/* ── Tools, agents and capabilities ─────────────────────────────────────── */

/** The tool registry as the UI's tool list reads it. */
export function toolList(body: unknown): Record<string, unknown> {
  return { tools: rows(body, "data", "tools") };
}

/** The specialist roles as the UI's role picker reads them. */
export function agentList(body: unknown): Record<string, unknown> {
  const source = record(body);
  return {
    agents: rows(source, "data", "agents"),
    ...(num(source["max_concurrency"]) === null
      ? {}
      : { max_concurrency: source["max_concurrency"] }),
  };
}

/* ── Automations ────────────────────────────────────────────────────────── */

/**
 * A Phoenix automation as the scheduled-task contract.
 *
 * Phoenix names the job, the schedule and the payload; the contract names
 * the job, the prompt and the schedule kind. The prompt is read out of the
 * payload when the payload carries one, and left absent when it does not —
 * an automation that sends no text has no prompt, and saying otherwise
 * would be a fabrication.
 *
 * The status is the job's own: whether it is enabled, whether the scheduler
 * disabled it, and how its last run went. A job that has never run has no
 * status to report, and says "unknown" rather than claiming one.
 */
export function toScheduledTask(row: unknown): Record<string, unknown> {
  const source = record(row);
  const payload = record(source["payload"]);
  const schedule = record(source["schedule"]);
  const state = record(source["state"]);
  const prompt = str(payload["message"]) || str(payload["text"]);
  const status =
    source["enabled"] === false
      ? "disabled"
      : state["auto_disabled"]
        ? "auto-disabled"
        : str(state["last_status"]) || "unknown";
  const nextRun = str(state["next_run_at"]) || str(source["next_run_at"]);
  // The zone the runtime stored with the job, wherever it reports it. An
  // absent zone stays absent: this bridge does not claim the job runs in UTC
  // when the row never said so.
  const timezone = str(source["timezone"]) || str(schedule["timezone"]);
  return {
    id: str(source["id"]),
    title: str(source["name"]),
    ...(prompt ? { prompt } : {}),
    schedule_type: str(schedule["kind"]) || "cron",
    schedule_spec: schedule,
    ...(timezone ? { timezone } : {}),
    status,
    ...(nextRun ? { next_run_at: nextRun } : {}),
  };
}

/** The automations as the scheduled-task list. */
export function scheduledTaskList(body: unknown): Record<string, unknown> {
  return { tasks: rows(body, "data", "automations", "tasks").map(toScheduledTask) };
}

/** One automation as the scheduled-task contract. */
export function scheduledTask(body: unknown): Record<string, unknown> {
  const source = record(body);
  const data = record(source["data"]);
  return toScheduledTask(Object.keys(data).length ? data : source);
}

/**
 * The body the runtime's automation creation reads.
 *
 * The contract's draft names a title, a prompt, a schedule kind and a
 * timezone; the runtime names a job, a schedule and a payload. The prompt
 * becomes the payload of an agent message, and the schedule becomes the
 * runtime's own schedule document. The timezone is carried beside the
 * schedule: dropping it here made every cron job run in UTC no matter what
 * the operator picked.
 */
export function createScheduledTaskRequest(body: unknown): Record<string, unknown> {
  const source = record(body);
  const spec = record(source["schedule_spec"]);
  const prompt = str(source["prompt"]);
  const cron = str(spec["cron"]);
  const every = typeof spec["every_seconds"] === "number" ? spec["every_seconds"] : null;
  const timezone = (str(source["timezone"]) || str(spec["timezone"])).trim();
  // The draft contract spells the interval mode "interval" (the runtime calls
  // the resulting schedule kind "every"). Matching only the runtime spelling
  // silently turned every interval draft into the default cron below. When the
  // draft names neither a cadence nor a cron expression, it is forwarded as an
  // empty cron so the runtime's validation answers with its reason; this
  // bridge never invents a schedule the operator did not choose.
  const interval =
    (source["schedule_type"] === "interval" || source["schedule_type"] === "every") &&
    every !== null;
  const schedule = interval
    ? { kind: "every", every_seconds: every }
    : { kind: "cron", expr: cron };
  return {
    name: str(source["title"]) || "Scheduled task",
    schedule,
    ...(timezone ? { timezone } : {}),
    payload: prompt
      ? { kind: "agent_message", message: prompt }
      : { kind: "system_event", text: prompt },
    session_target: "isolated",
  };
}
