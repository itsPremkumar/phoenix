import { get, send, asList, pick, ApiError } from "./http";

/** Per-model token split persisted on a run (absent when never reported). */
interface RunModelUsage {
  input_tokens: number | null;
  output_tokens: number | null;
  total_tokens: number | null;
  cache_read_tokens: number | null;
}

export interface RunInfo {
  run_id: string;
  thread_id: string;
  status: string;
  assistant_id: string;
  model: string;
  created_at: string;
  updated_at: string;
  error: string | null;
  stop_reason: string | null;
  total_input_tokens: number | null;
  total_output_tokens: number | null;
  total_tokens: number | null;
  llm_call_count: number | null;
  lead_agent_tokens: number | null;
  subagent_tokens: number | null;
  middleware_tokens: number | null;
  message_count: number | null;
  token_usage_by_model: Record<string, RunModelUsage> | null;
}

/** A count is a real number or the honest unknown — never a coerced 0. */
function count(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function text(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

function toModelUsage(raw: unknown): RunModelUsage {
  const rec = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  return {
    input_tokens: count(rec["input_tokens"]),
    output_tokens: count(rec["output_tokens"]),
    total_tokens: count(rec["total_tokens"]),
    cache_read_tokens: count(rec["cache_read_tokens"]),
  };
}

function toRun(r: Record<string, unknown>): RunInfo {
  const rawSplit = r["token_usage_by_model"];
  const split =
    rawSplit && typeof rawSplit === "object" && !Array.isArray(rawSplit)
      ? Object.fromEntries(
          Object.entries(rawSplit as Record<string, unknown>).map(([model, usage]) => [model, toModelUsage(usage)])
        )
      : null;
  // The Rust API's run rows carry `tokens_in`/`tokens_out` instead of a total
  // (phoenix-api lib.rs `list_thread_runs`); the total is their sum only when
  // both were reported, matching the record route's own definition.
  const totalIn = count(pick(r, ["total_input_tokens", "tokens_in"], null));
  const totalOut = count(pick(r, ["total_output_tokens", "tokens_out"], null));
  return {
    run_id: String(pick(r, ["run_id", "id"], "")),
    thread_id: String(pick(r, ["thread_id"], "")),
    status: String(pick(r, ["status", "state"], "unknown")),
    assistant_id: String(pick(r, ["assistant_id", "assistant"], "")),
    model: String(pick(r, ["model", "model_name"], "—")),
    created_at: String(pick(r, ["created_at"], "")),
    // A run row has no `updated_at`; its end time is the closest thing the
    // server did report, and it is never invented when absent.
    updated_at: String(pick(r, ["updated_at", "ended_at"], "")),
    error: (r["error"] as string | null) ?? null,
    stop_reason: (r["stop_reason"] as string | null) ?? null,
    total_input_tokens: totalIn,
    total_output_tokens: totalOut,
    total_tokens: count(r["total_tokens"]) ?? (totalIn !== null && totalOut !== null ? totalIn + totalOut : null),
    llm_call_count: count(r["llm_call_count"]),
    lead_agent_tokens: count(r["lead_agent_tokens"]),
    subagent_tokens: count(r["subagent_tokens"]),
    middleware_tokens: count(r["middleware_tokens"]),
    message_count: count(r["message_count"]),
    token_usage_by_model: split && Object.keys(split).length > 0 ? split : null,
  };
}

export async function listThreadRuns(threadId: string): Promise<RunInfo[]> {
  const d = await get<unknown>(`/threads/${encodeURIComponent(threadId)}/runs`);
  return asList(d, ["runs", "data"]).map((r) => toRun(r));
}

export async function fetchRun(_threadId: string, runId: string): Promise<RunInfo> {
  const d = await get<Record<string, unknown>>(`/runs/${encodeURIComponent(runId)}`);
  return toRun(d);
}

export async function cancelRun(_threadId: string, runId: string): Promise<void> {
  await send(`/runs/${encodeURIComponent(runId)}/cancel`, "POST", {});
}

export async function fetchRunMessages(
  _threadId: string,
  runId: string
): Promise<Array<Record<string, unknown>>> {
  const d = await get<unknown>(
    `/runs/${encodeURIComponent(runId)}/messages`
  );
  return asList(d, ["messages", "data"]);
}

// ---------------------------------------------------------------------------
// Run event stream (the REST cursor surface behind run replay)
// ---------------------------------------------------------------------------

export interface RunEvent {
  /** Store-assigned, thread-global and strictly increasing. */
  seq: number | null;
  event_type: string;
  category: string;
  content: unknown;
  metadata: Record<string, unknown>;
  created_at: string | null;
  task_id: string | null;
}

/** Page size for one run-events request. The server accepts 1..1000. */
const RUN_EVENT_PAGE_LIMIT = 500;
/** Hard cap on one cursor walk, so a huge run cannot pull an unbounded stream. */
const RUN_EVENT_MAX_EVENTS = 4000;
/** Page cap for the same walk; exceeding either reports `complete: false`. */
const RUN_EVENT_MAX_PAGES = 8;

export interface RunEventsQuery {
  /** Forward cursor: the store returns the first page with `seq > afterSeq`. */
  afterSeq?: number | null;
  /** `event_types` filter — one CSV query param, the server's own filter. */
  eventTypes?: readonly string[] | null;
  taskId?: string | null;
  limit?: number;
  maxEvents?: number;
}

export interface RunEventsPage {
  events: RunEvent[];
  /** False when the bounded walk stopped before the end of the run's stream. */
  complete: boolean;
}

function toRunEvent(raw: Record<string, unknown>): RunEvent {
  const rawMetadata = raw["metadata"] ?? raw["payload"];
  const metadata =
    rawMetadata && typeof rawMetadata === "object" && !Array.isArray(rawMetadata)
      ? (rawMetadata as Record<string, unknown>)
      : {};
  return {
    seq: count(raw["seq"]),
    event_type: text(raw["event_type"], text(raw["kind"], "unknown")),
    category: text(raw["category"], text(raw["severity"], "unknown")),
    // Preserve a reported null payload as null. Falling through on null made
    // JSON.stringify(undefined) return undefined, which the timeline rendered
    // as if it were a string and then crashed while reading `.length`.
    content: raw["content"] !== undefined ? raw["content"] : raw["message"] ?? null,
    metadata,
    created_at: typeof raw["created_at"] === "string" ? raw["created_at"] : null,
    task_id:
      typeof metadata["task_id"] === "string" && metadata["task_id"]
        ? metadata["task_id"]
        : typeof raw["task_id"] === "string" && raw["task_id"]
          ? raw["task_id"]
          : null,
  };
}

/** One page of a run's events. Kept for callers that only need a flat list. */
export async function fetchRunEvents(threadId: string, runId: string, query: RunEventsQuery = {}): Promise<RunEvent[]> {
  const page = await fetchRunEventsPage(threadId, runId, query);
  return page.events;
}

/**
 * Walk a run's event stream with the server's `after_seq` cursor.
 *
 * New API responses carry an explicit completion flag and a cursor that advances
 * over scanned events, including events removed by server-side filters. Older
 * array responses remain supported by ending on a short page.
 */
export async function fetchRunEventsPage(threadId: string, runId: string, query: RunEventsQuery = {}): Promise<RunEventsPage> {
  const limit = Math.min(Math.max(Math.trunc(count(query.limit) ?? RUN_EVENT_PAGE_LIMIT), 1), 1000);
  const maxEvents = Math.max(limit, Math.trunc(count(query.maxEvents) ?? RUN_EVENT_MAX_EVENTS));
  const types = query.eventTypes && query.eventTypes.length > 0 ? [...query.eventTypes] : null;
  const taskId = query.taskId ? String(query.taskId) : null;
  const base = `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/events`;

  const events: RunEvent[] = [];
  let afterSeq: number | null = count(query.afterSeq);

  for (let page = 0; page < RUN_EVENT_MAX_PAGES; page++) {
    const params: string[] = [`limit=${limit}`];
    if (types) params.push(`event_types=${types.map((t) => encodeURIComponent(t)).join(",")}`);
    if (taskId) params.push(`task_id=${encodeURIComponent(taskId)}`);
    if (afterSeq !== null) params.push(`after_seq=${afterSeq}`);
    const d = await get<unknown>(`${base}?${params.join("&")}`);
    const pageData = d && typeof d === "object" && !Array.isArray(d)
      ? (d as Record<string, unknown>)
      : null;
    const rows = asList(d, ["events", "data"]).map((r) => toRunEvent(r));
    events.push(...rows);
    if (pageData?.["complete"] === true) return { events, complete: true };
    if (pageData?.["complete"] !== false && rows.length < limit) return { events, complete: true };
    const serverCursor = count(pageData?.["next_after_seq"]);
    if (serverCursor !== null) {
      if (afterSeq !== null && serverCursor <= afterSeq) return { events, complete: false };
      if (events.length >= maxEvents) return { events, complete: false };
      afterSeq = serverCursor;
      continue;
    }
    const lastSeq = rows[rows.length - 1]?.seq ?? null;
    if (lastSeq === null || (afterSeq !== null && lastSeq <= afterSeq)) return { events, complete: false };
    if (events.length >= maxEvents) return { events, complete: false };
    afterSeq = lastSeq;
  }
  return { events, complete: false };
}

// ---------------------------------------------------------------------------
// Severity — the "errors only" filter
// ---------------------------------------------------------------------------

/**
 * Event types the server can narrow to for an errors-only read. These are the
 * only persisted types that carry failure evidence (see the run event stream
 * contract): a root-chain error, an LLM callback error, a terminal subagent
 * status, and the two middleware audits that record a stop.
 */
export const RUN_ISSUE_EVENT_TYPES: readonly string[] = [
  "run.error",
  "llm.error",
  "subagent.end",
  "middleware:safety_termination",
  "middleware:loop_detection",
];

/** Terminal subagent statuses that are failures rather than clean finishes. */
const RUN_FAILED_SUBAGENT_STATUSES: readonly string[] = ["failed", "timed_out"];

export type RunEventSeverity = "error" | "warn" | "info";

function eventField(event: RunEvent, field: string): unknown {
  const content = event.content;
  if (!content || typeof content !== "object" || Array.isArray(content)) return undefined;
  return (content as Record<string, unknown>)[field];
}

/**
 * Classify one run event for the filter.
 *
 * `error` — root or LLM failure, a failed/timed-out subagent, a hard stop.
 * `warn` — a recorded intervention (safety suppression, loop warning, a
 * cancelled subagent) that is not a failure.
 * `info` — everything else, including a completed subagent.
 */
export function runEventSeverity(event: RunEvent): RunEventSeverity {
  switch (event.event_type) {
    case "run.error":
    case "llm.error":
      return "error";
    case "subagent.end": {
      const status = eventField(event, "status");
      if (typeof status === "string" && RUN_FAILED_SUBAGENT_STATUSES.includes(status)) return "error";
      if (status === "cancelled") return "warn";
      return "info";
    }
    case "middleware:safety_termination":
      return "warn";
    case "middleware:loop_detection":
      return eventField(event, "action") === "hard_stop" ? "error" : "warn";
    default:
      return "info";
  }
}

/** True when the event is failure evidence (the "errors only" predicate). */
export function isRunIssueEvent(event: RunEvent): boolean {
  return runEventSeverity(event) === "error";
}

/** A bounded, human-readable one-liner for one event row. */
export function summarizeRunEvent(event: RunEvent, maxChars = 240): string {
  const raw = event.content;
  let content = "";
  if (typeof raw === "string") {
    content = raw;
  } else if (raw && typeof raw === "object" && !Array.isArray(raw)) {
    const rec = raw as Record<string, unknown>;
    if (typeof rec["text"] === "string") content = rec["text"];
    else if (typeof rec["content"] === "string") content = rec["content"];
    else if (typeof rec["error"] === "string") content = rec["error"];
    else if (typeof rec["action"] === "string") content = rec["action"];
    else if (Array.isArray(rec["tool_calls"]) && rec["tool_calls"].length > 0) {
      const names = rec["tool_calls"]
        .map((c) => (c && typeof c === "object" ? text((c as Record<string, unknown>)["name"]) : ""))
        .filter(Boolean);
      content = names.length > 0 ? `tool call: ${names.join(", ")}` : "tool call";
    } else {
      content = JSON.stringify(rec);
    }
  }
  const oneLine = content.replace(/\s+/g, " ").trim();
  return oneLine.length > maxChars ? `${oneLine.slice(0, maxChars)}…` : oneLine;
}

// ---------------------------------------------------------------------------
// Per-run token usage / cost
// ---------------------------------------------------------------------------

interface RunUsageModelRow {
  model: string | null;
  input_tokens: number | null;
  output_tokens: number | null;
  total_tokens: number | null;
  cache_read_tokens: number | null;
  cost: number | null;
}

/**
 * One row of per-call usage. `llm_response` is a single model call; `subagent`
 * is a delegated execution's cumulative usage snapshot (subagents run outside
 * the parent journal's callback boundary, so they are reported per execution).
 */
interface RunUsageCallRow {
  seq: number | null;
  call_index: number | null;
  source: "llm_response" | "subagent";
  caller: string | null;
  task_id: string | null;
  model: string | null;
  status: string | null;
  input_tokens: number | null;
  output_tokens: number | null;
  total_tokens: number | null;
  cache_read_tokens: number | null;
  latency_ms: number | null;
  cost: number | null;
  created_at: string | null;
}

type RunUsageModelSource = "per_model" | "run_totals" | "unavailable";

export interface RunUsage {
  run_id: string;
  /** The usage route is run-scoped and reports no thread id; `null` when absent. */
  thread_id: string | null;
  model: string | null;
  status: string;
  total_input_tokens: number | null;
  total_output_tokens: number | null;
  total_tokens: number | null;
  llm_call_count: number | null;
  lead_agent_tokens: number | null;
  subagent_tokens: number | null;
  middleware_tokens: number | null;
  by_model: RunUsageModelRow[];
  by_model_source: RunUsageModelSource;
  calls: RunUsageCallRow[];
  /** False when the bounded server-side walk stopped before the run's end. */
  calls_complete: boolean;
  total_cost: number | null;
  currency: string | null;
  pricing_configured: boolean;
}

function toUsageModelRow(raw: unknown): RunUsageModelRow {
  const rec = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  return {
    model: typeof rec["model"] === "string" && rec["model"] ? rec["model"] : null,
    input_tokens: count(rec["input_tokens"]),
    output_tokens: count(rec["output_tokens"]),
    total_tokens: count(rec["total_tokens"]),
    cache_read_tokens: count(rec["cache_read_tokens"]),
    cost: count(rec["cost"]),
  };
}

function toUsageCallRow(raw: unknown): RunUsageCallRow {
  const rec = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  return {
    seq: count(rec["seq"]),
    call_index: count(rec["call_index"]),
    source: rec["source"] === "subagent" ? "subagent" : "llm_response",
    caller: typeof rec["caller"] === "string" && rec["caller"] ? rec["caller"] : null,
    task_id: typeof rec["task_id"] === "string" && rec["task_id"] ? rec["task_id"] : null,
    model: typeof rec["model"] === "string" && rec["model"] ? rec["model"] : null,
    status: typeof rec["status"] === "string" && rec["status"] ? rec["status"] : null,
    input_tokens: count(rec["input_tokens"]),
    output_tokens: count(rec["output_tokens"]),
    total_tokens: count(rec["total_tokens"]),
    cache_read_tokens: count(rec["cache_read_tokens"]),
    latency_ms: count(rec["latency_ms"]),
    cost: count(rec["cost"]),
    created_at: typeof rec["created_at"] === "string" && rec["created_at"] ? rec["created_at"] : null,
  };
}

/**
 * Per-run usage.
 *
 * The Rust API answers `{run_id, tokens_in, tokens_out, cost_micros, steps}`
 * (threads.rs `run_usage`): no model, no per-model split and no per-call rows.
 * Those fields are therefore `null`/empty with an explicit source, never
 * filled from a different measurement: `steps` counts graph steps, not model
 * calls, so it is not `llm_call_count`.
 *
 * `cost_micros` is the recorded cost in millionths of the currency unit and is
 * converted to the unit `formatCost` renders; the server reports no currency,
 * so none is invented. A cost the server did record means a price was
 * available for it, which is what `pricing_configured` tells the panel.
 */
export async function fetchRunUsage(threadId: string, runId: string): Promise<RunUsage> {
  const d = await get<Record<string, unknown>>(
    `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/usage`
  );
  const rec = (d && typeof d === "object" ? d : {}) as Record<string, unknown>;
  const source = rec["by_model_source"];
  const input = count(rec["total_input_tokens"]) ?? count(rec["tokens_in"]);
  const output = count(rec["total_output_tokens"]) ?? count(rec["tokens_out"]);
  const total = count(rec["total_tokens"]) ?? (input !== null && output !== null ? input + output : null);
  const costMicros = count(rec["cost_micros"]);
  const totalCost = count(rec["total_cost"]) ?? (costMicros !== null ? costMicros / 1_000_000 : null);
  return {
    run_id: text(rec["run_id"]),
    thread_id: typeof rec["thread_id"] === "string" && rec["thread_id"] ? rec["thread_id"] : null,
    model: typeof rec["model"] === "string" && rec["model"] ? rec["model"] : null,
    status: text(rec["status"], "unknown"),
    total_input_tokens: input,
    total_output_tokens: output,
    total_tokens: total,
    llm_call_count: count(rec["llm_call_count"]),
    lead_agent_tokens: count(rec["lead_agent_tokens"]),
    subagent_tokens: count(rec["subagent_tokens"]),
    middleware_tokens: count(rec["middleware_tokens"]),
    by_model: (Array.isArray(rec["by_model"]) ? rec["by_model"] : []).map(toUsageModelRow),
    by_model_source:
      source === "per_model" || source === "run_totals" ? source : total !== null ? "run_totals" : "unavailable",
    calls: (Array.isArray(rec["calls"]) ? rec["calls"] : []).map(toUsageCallRow),
    calls_complete: rec["calls_complete"] === true,
    total_cost: totalCost,
    currency: typeof rec["currency"] === "string" && rec["currency"] ? rec["currency"] : null,
    pricing_configured: rec["pricing_configured"] === true || (costMicros !== null && costMicros > 0),
  };
}

/** `null` means the number is unknown — never rendered as `0`. */
export function formatTokenCount(value: number | null): string {
  if (value === null) return "—";
  if (Math.abs(value) >= 1_000_000) return `${(value / 1_000_000).toFixed(2)}M`;
  if (Math.abs(value) >= 1_000) return `${(value / 1_000).toFixed(1)}k`;
  return String(value);
}

/**
 * A cost string, or `null` when the server reported no cost. `pricingConfigured`
 * lets the caller say *why* (no pricing configured vs. no price for this model).
 */
export function formatCost(cost: number | null, currency: string | null): string | null {
  if (cost === null) return null;
  if (cost === 0) return currency ? `${currency} 0.00` : "0.00";
  if (cost < 0.01) return `${currency ? `${currency} ` : ""}${cost.toFixed(6)}`;
  return `${currency ? `${currency} ` : ""}${cost.toFixed(2)}`;
}

interface WorkspaceChange {
  path: string;
  kind: string;
  diff?: string | null;
}

interface WorkspaceChangeReport {
  /**
   * The Gateway's own change count (`{run_id, changes: <number>}`), or `null`
   * when it sent no number. It is a count of recorded change events, not the
   * length of `files`, so an empty list beside a non-null count is not "no
   * changes".
   */
  changeCount: number | null;
  files: WorkspaceChange[];
}

export async function fetchWorkspaceChanges(threadId: string, runId: string): Promise<WorkspaceChangeReport> {
  const d = await get<unknown>(
    `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/workspace-changes`
  );
  const body = d && typeof d === "object" && !Array.isArray(d) ? (d as Record<string, unknown>) : null;
  // An older shape put the file rows under `changes` as a list; the current one
  // puts a number there. A list is read as files, a number as the count.
  const rawFiles = Array.isArray(body?.["changes"]) ? body["changes"] : asList(d, ["files", "data"]);
  return {
    changeCount: count(body?.["changes"]),
    files: rawFiles.map((c) => ({
      path: String(pick(c, ["path", "file"], "")),
      kind: String(pick(c, ["kind", "change", "status"], "modified")),
      diff: (c.diff as string | null) ?? null,
    })),
  };
}

/**
 * The server-prepared replay payload. The named keys are the ones the chat
 * sender forwards; the index signature keeps any other prepared key readable.
 */
export interface PreparedReplay {
  input?: unknown;
  checkpoint?: unknown;
  metadata?: unknown;
  [key: string]: unknown;
}

/**
 * Ask the backend for clean regenerate input for an assistant answer.
 *
 * Returns `null` only when the Gateway has no such route (its 404 carries
 * Starlette's bare `Not Found` detail); every other failure — "only the latest
 * assistant message can be regenerated", "could not find source run", a dead
 * Gateway — is re-raised so the caller can show the reason instead of
 * mistaking a refusal for an unsupported feature and quietly sending a second,
 * duplicate turn.
 */
export async function prepareRegenerate(threadId: string, messageId: string): Promise<PreparedReplay | null> {
  try {
    // Backend requires {message_id} — the target assistant message id.
    return await send<PreparedReplay>(
      `/threads/${encodeURIComponent(threadId)}/runs/regenerate/prepare`,
      "POST",
      { message_id: messageId }
    );
  } catch (error) {
    if (isMissingRoute(error)) return null;
    throw error;
  }
}

/** Ask the backend for edit-replay input. Same failure contract as {@link prepareRegenerate}. */
export async function prepareEditRegenerate(
  threadId: string,
  humanMessageId: string,
  replacementText: string
): Promise<PreparedReplay | null> {
  try {
    // Backend requires {human_message_id, replacement_text}.
    return await send<PreparedReplay>(
      `/threads/${encodeURIComponent(threadId)}/runs/edit-regenerate/prepare`,
      "POST",
      { human_message_id: humanMessageId, replacement_text: replacementText }
    );
  } catch (error) {
    if (isMissingRoute(error)) return null;
    throw error;
  }
}

/** A route-level 404 (`{"detail": "Not Found"}`) means the endpoint is absent; a
 *  404 that names the message or thread is the server answering, not missing. */
function isMissingRoute(error: unknown): boolean {
  return (
    error instanceof ApiError &&
    error.status === 404 &&
    // Starlette's own 404 detail is exactly `Not Found` (the gateway's routes
    // that name a resource instead say e.g. `Message <id> not found`).
    /(?:^|\. )Not Found\s*$/.test(error.message)
  );
}
