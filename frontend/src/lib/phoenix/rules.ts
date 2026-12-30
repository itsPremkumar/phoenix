/**
 * The wiring table: which of the routes this UI reads are connected to the
 * Phoenix runtime, and how each one differs from the contract the UI expects.
 *
 * The table is deliberately small. Most of the runtime's routes answer with
 * the same envelope the UI's clients already read (`{"data": [...]}`), so
 * those need no rule at all: the relay forwards them unchanged, and a route
 * the runtime does not have answers `404`, which the relay reports as
 * "this surface is not available here" rather than as an empty success.
 *
 * A rule exists only where the two contracts actually differ:
 *
 *  - a different path for the same thing (the runtime's automations are the
 *    UI's scheduled tasks);
 *  - a different envelope or identifier (see `transform.ts`);
 *  - a different streaming protocol (see `sse.ts`);
 *  - a route whose page order differs (the runtime pages a conversation
 *    history forwards, the UI pages it backwards).
 */

import {
  agentList,
  createScheduledTaskRequest,
  createThreadRequest,
  createThreadResponse,
  messageList,
  modelCatalog,
  partsText,
  record,
  rows,
  scheduledTask,
  scheduledTaskList,
  searchThreadsRequest,
  searchThreadsResponse,
  threadList,
  threadTokenUsage,
  toMessageRow,
  toolList,
} from "./transform";

/** The request the relay is serving. */
export interface RelayContext {
  method: string;
  /** The path the browser asked for, below `/api`. */
  path: string;
  /** The values captured by the rule's `{name}` placeholders. */
  params: Record<string, string>;
  query: URLSearchParams;
  /** The parsed request body, or `undefined` when there was none. */
  body: unknown;
}

/** The Phoenix runtime, as the relay sees it. */
export interface RelayBackend {
  /** Forward a request to the runtime and get its answer back verbatim. */
  send(path: string, init: RelayRequest): Promise<Response>;
}

/** One forwarded request. */
export interface RelayRequest {
  method: string;
  query?: URLSearchParams;
  body?: unknown;
  /** The body verbatim, when it is not JSON. */
  raw?: BodyInit;
  headers?: Headers;
  signal?: AbortSignal;
}

/** A body in, a body out. */
type BodyTransform = (body: unknown, context: RelayContext) => unknown;

/** One rule: a path, the methods it answers, and the differences to apply. */
export interface RouteRule {
  /** The path this rule answers, with `{name}` placeholders. */
  alpha: string;
  /** The methods this rule answers. */
  methods: string[];
  /** The runtime path, when it differs from the UI's path. */
  phoenix?: string;
  /** Rewrite the request body before it is forwarded. */
  request?: BodyTransform;
  /** Rewrite the response body before it is returned. */
  response?: BodyTransform;
  /** The response is a run stream that the SSE bridge has to translate. */
  stream?: "chat";
  /** The rule owns the whole exchange. */
  handle?: (context: RelayContext, backend: RelayBackend) => Promise<Response>;
}

/** A rule that matched, with the values its placeholders captured. */
export interface MatchedRule {
  rule: RouteRule;
  params: Record<string, string>;
}

/** Split a path into its segments, ignoring empty ones. */
function segments(path: string): string[] {
  return path.split("/").filter((part) => part.length > 0);
}

/** True when a rule's segment is a placeholder. */
function isPlaceholder(segment: string): boolean {
  return segment.startsWith("{") && segment.endsWith("}");
}

/**
 * Match a request path against a rule's pattern.
 *
 * The placeholders capture one path segment each. A rule never matches a
 * path with a different number of segments, so `/threads` cannot answer
 * `/threads/{id}/messages`.
 */
function matchPattern(pattern: string, path: string): Record<string, string> | null {
  const patternSegments = segments(pattern);
  const pathSegments = segments(path);
  if (patternSegments.length !== pathSegments.length) return null;
  const params: Record<string, string> = {};
  for (let index = 0; index < patternSegments.length; index += 1) {
    const expected = patternSegments[index];
    const actual = pathSegments[index];
    if (expected === undefined) return null;
    if (isPlaceholder(expected)) {
      if (!actual) return null;
      params[expected.slice(1, -1)] = decodeURIComponent(actual);
      continue;
    }
    if (expected !== actual) return null;
  }
  return params;
}

/** The rules, in the order they are tried. The first match wins. */
export const RULES: RouteRule[] = [
  /* ── Conversations ───────────────────────────────────────────────────── */
  {
    alpha: "/threads",
    methods: ["GET"],
    response: threadList,
  },
  {
    alpha: "/threads",
    methods: ["POST"],
    request: createThreadRequest,
    response: createThreadResponse,
  },
  {
    alpha: "/threads/search",
    methods: ["POST"],
    request: searchThreadsRequest,
    response: searchThreadsResponse,
  },
  {
    alpha: "/threads/{id}/messages",
    methods: ["GET"],
    response: (body) => messageList(body),
  },
  {
    alpha: "/threads/{id}/token-usage",
    methods: ["GET"],
    response: threadTokenUsage,
  },
  {
    alpha: "/threads/{id}/messages/page",
    methods: ["GET"],
    handle: messagePage,
  },
  {
    alpha: "/threads/{id}/messages",
    methods: ["POST"],
    request: (body) => {
      const source = body && typeof body === "object" ? (body as Record<string, unknown>) : {};
      return { content: typeof source["content"] === "string" ? source["content"] : "" };
    },
  },
  {
    alpha: "/threads/{id}/runs/stream",
    methods: ["POST"],
    request: threadRunRequest,
    stream: "chat",
  },
  {
    alpha: "/threads/{id}/runs/{run}/join",
    methods: ["GET"],
    handle: runJoin,
  },

  /* ── Schedules ──────────────────────────────────────────────────────── */
  // Static paths under a placeholder prefix must be declared before the
  // `{id}` rule: matching is by specificity (see `matchRule`), and without an
  // entry here the only match for `/scheduled-tasks/blueprints` would be
  // `/scheduled-tasks/{id}`, which rewrites it to `/automations/blueprints` and
  // answers 404 for a route the runtime serves.
  {
    alpha: "/scheduled-tasks/blueprints",
    methods: ["GET"],
  },
  {
    alpha: "/scheduled-tasks",
    methods: ["GET"],
    phoenix: "/automations",
    response: scheduledTaskList,
  },
  {
    alpha: "/scheduled-tasks",
    methods: ["POST"],
    phoenix: "/automations",
    request: createScheduledTaskRequest,
    response: scheduledTask,
  },
  {
    alpha: "/scheduled-tasks/{id}",
    methods: ["GET"],
    phoenix: "/automations/{id}",
    response: scheduledTask,
  },
  {
    alpha: "/scheduled-tasks/{id}",
    methods: ["DELETE"],
    phoenix: "/automations/{id}",
  },
  {
    alpha: "/scheduled-tasks/{id}/runs",
    methods: ["GET"],
    phoenix: "/automations/{id}/runs",
  },
  {
    // The contract pauses a job; the runtime disables it. Both stop the job
    // from firing, and both can be undone.
    alpha: "/scheduled-tasks/{id}/pause",
    methods: ["POST"],
    phoenix: "/automations/{id}/disable",
  },
  {
    alpha: "/scheduled-tasks/{id}/resume",
    methods: ["POST"],
    phoenix: "/automations/{id}/enable",
  },
  {
    alpha: "/scheduled-tasks/{id}/trigger",
    methods: ["POST"],
    phoenix: "/automations/{id}/run",
  },

  /* ── Models, tools and roles ────────────────────────────────────────── */
  {
    alpha: "/models",
    methods: ["GET"],
    response: modelCatalog,
  },
  {
    alpha: "/tools",
    methods: ["GET"],
    response: toolList,
  },
  {
    alpha: "/agents",
    methods: ["GET"],
    response: agentList,
  },
];

/** Find the rule that answers a request, if there is one. */
export function matchRule(method: string, path: string): MatchedRule | null {
  const upper = method.toUpperCase();
  // The most specific pattern wins: a literal route beats a placeholder one
  // regardless of declaration order. Declaration order alone let
  // `/scheduled-tasks/{id}` swallow `/scheduled-tasks/blueprints`, forwarding it
  // to `/automations/blueprints` and answering 404 for a route the runtime serves.
  let best: MatchedRule | null = null;
  let bestCost = Number.POSITIVE_INFINITY;
  for (const rule of RULES) {
    if (!rule.methods.includes(upper)) continue;
    const params = matchPattern(rule.alpha, path);
    if (!params) continue;
    const cost = segments(rule.alpha).filter(isPlaceholder).length;
    if (cost < bestCost) {
      best = { rule, params };
      bestCost = cost;
      if (cost === 0) break;
    }
  }
  return best;
}

/** The runtime path a rule forwards to, with its placeholders filled in. */
export function phoenixPath(rule: RouteRule, params: Record<string, string>): string {
  const pattern = rule.phoenix ?? rule.alpha;
  const filled = segments(pattern).map((segment) =>
    isPlaceholder(segment) ? encodeURIComponent(params[segment.slice(1, -1)] ?? "") : segment,
  );
  return `/${filled.join("/")}`;
}

/**
 * The prompt a chat admission carries.
 *
 * The UI sends a graph input (`{"messages": [{"role": "user", "content": ...}]}`)
 * with the run's configuration beside it. The runtime's admission reads a
 * flat `content`, so the last user message is taken out of the input and
 * carried across. A body that carries no text at all produces an empty
 * prompt, which the runtime refuses — a refusal is a better answer than a
 * turn with an invented question.
 */
export function extractPrompt(body: Record<string, unknown>): string {
  const direct = body["content"];
  if (typeof direct === "string" && direct.trim()) return direct;
  const input = body["input"];
  if (input && typeof input === "object") {
    const messages = (input as Record<string, unknown>)["messages"];
    if (Array.isArray(messages)) {
      for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (!message || typeof message !== "object") continue;
        const candidate = message as Record<string, unknown>;
        if (candidate["role"] !== "user") continue;
        if (typeof candidate["content"] === "string" && candidate["content"].trim()) {
          return candidate["content"];
        }
      }
    }
  }
  return typeof direct === "string" ? direct : "";
}

/** Carry the chat controls Phoenix actually supports across the relay. */
export function threadRunRequest(body: unknown): Record<string, unknown> {
  const source = body && typeof body === "object" ? (body as Record<string, unknown>) : {};
  const payload: Record<string, unknown> = { content: extractPrompt(source) };
  if ("assistant_id" in source) {
    payload["assistant_id"] =
      typeof source["assistant_id"] === "string"
        ? source["assistant_id"].trim()
        : source["assistant_id"];
  }
  const config =
    source["config"] && typeof source["config"] === "object"
      ? (source["config"] as Record<string, unknown>)
      : {};
  const configurable =
    config["configurable"] && typeof config["configurable"] === "object"
      ? (config["configurable"] as Record<string, unknown>)
      : {};
  const selectedModel = "model" in source ? source["model"] : configurable["model_name"];
  // Nested "default" is the composer's auto-route sentinel. An explicit
  // top-level model ID still reaches the runtime's authoritative validation.
  const autoRouted =
    !("model" in source) && typeof selectedModel === "string" && selectedModel.trim() === "default";
  if (selectedModel !== undefined && !autoRouted) {
    payload["model"] = typeof selectedModel === "string" ? selectedModel.trim() : selectedModel;
  }
  // The two per-run options Phoenix applies today. Everything else the composer
  // puts in `configurable` is still dropped here rather than forwarded into a
  // refusal: per-run plan mode, replay forks and the subagent ceilings are not
  // implemented in the runtime yet, and the relay is the documented boundary for
  // that difference (`lib/phoenix/rules.ts`).
  const effort = configurable["reasoning_effort"];
  if (typeof effort === "string" && effort.trim()) {
    payload["reasoning_effort"] = effort.trim().toLowerCase();
  }
  if (source["autonomous"] === true) {
    payload["autonomous"] = true;
  }
  return payload;
}

/**
 * One page of a conversation history, oldest page last.
 *
 * The UI walks the history backwards: the first page it asks for is the
 * newest, and each page names the cursor of the page before it. The runtime
 * pages forwards, so the relay translates the cursor into an offset and
 * reports the cursor of the next (older) page.
 *
 * The cursor is the number of messages that are still older than the page
 * that was just served. It therefore decreases as the walk continues, which
 * is exactly the contract the UI's walker validates.
 */
async function messagePage(context: RelayContext, backend: RelayBackend): Promise<Response> {
  const threadId = context.params["id"];
  if (!threadId) return jsonResponse({ detail: "thread id is required" }, 400);
  const limit = clamp(Number(context.query.get("limit") ?? 50), 1, 500);
  const cursor = readCursor(context.query.get("before_seq"));

  let offset: number;
  let count: number;
  if (cursor === null) {
    // The first page is the newest one, and the runtime only pages forwards,
    // so the total is read first to find where the newest page starts.
    const probe = await backend.send(`/threads/${encodeURIComponent(threadId)}/messages/page`, {
      method: "GET",
      query: new URLSearchParams({ limit: String(limit), offset: "0" }),
    });
    if (!probe.ok) return probe;
    const total = readTotal(await probe.json());
    if (total <= limit) {
      offset = 0;
      count = total;
    } else {
      offset = total - limit;
      count = limit;
    }
  } else {
    offset = Math.max(0, cursor - limit);
    count = cursor - offset;
  }

  const page = await backend.send(`/threads/${encodeURIComponent(threadId)}/messages/page`, {
    method: "GET",
    query: new URLSearchParams({ limit: String(count), offset: String(offset) }),
  });
  if (!page.ok) return page;
  const body = await page.json();
  const data = rows(body, "data", "messages").map((row, index) =>
    toMessageRow(row, offset + index + 1),
  );
  const next = Math.max(0, offset);
  return jsonResponse({
    data,
    has_more: next > 0,
    ...(next > 0 ? { next_before_seq: next } : {}),
  });
}

/** The cursor the UI's walker sends, or `null` for the first page. */
function readCursor(raw: string | null): number | null {
  if (raw === null) return null;
  const value = Number(raw);
  if (!Number.isSafeInteger(value) || value < 1) return null;
  return value;
}

/** The number of messages the runtime reports for the conversation. */
function readTotal(body: unknown): number {
  if (!body || typeof body !== "object") return 0;
  const total = (body as Record<string, unknown>)["total"];
  return typeof total === "number" && Number.isFinite(total) && total >= 0 ? Math.floor(total) : 0;
}

/** Run states in which a run can no longer produce anything new. */
const TERMINAL_RUN_STATES: ReadonlySet<string> = new Set(["completed", "failed", "cancelled"]);

/** The run state a record reports, or "" when it reports none. */
function runState(record: Record<string, unknown>): string {
  return typeof record["state"] === "string" ? record["state"] : "";
}

/**
 * The next event id for a synthesized re-join frame.
 *
 * The reducer identifies an event by (run, event id) and drops anything it has
 * already seen. A re-join that restarts its ids at 1 is therefore
 * indistinguishable from a replay of the stream it continues: the answer
 * snapshot is discarded, and the `end` frame may be accepted for a run that is
 * still going. The live bridge counts its frames from 1, so these ids are
 * drawn from a range it cannot reach (epoch milliseconds, scaled) and only
 * ever increase: unique across re-joins, and ordered after every earlier part,
 * so a replayed snapshot sorts last and replaces the partial text.
 */
let lastJoinEventId = 0;
function nextJoinEventId(): number {
  lastJoinEventId = Math.max(Date.now() * 1000, lastJoinEventId + 1);
  return lastJoinEventId;
}

/**
 * Rejoin a run.
 *
 * The UI re-joins a run when its connection dropped mid-answer, and it
 * expects an event stream. The runtime answers a re-join with the run's
 * recorded state, so the relay turns that state into the frames the UI's
 * reducer reads: the run's identity, the answer the run produced, and - only
 * when the run reports itself finished - the end of the stream.
 *
 * The answer is not on the run record — it is the run's message in the
 * conversation, so that is where it is read from. A run that has not
 * finished yet is waited for, because a re-join that returned an empty
 * answer would read as "the agent said nothing". A run still going when the
 * wait runs out is replayed without `end`: the client cannot know it ended,
 * so it must keep its bounded retry ladder rather than declare a partial
 * answer complete.
 */
async function runJoin(context: RelayContext, backend: RelayBackend): Promise<Response> {
  const runId = context.params["run"];
  if (!runId) return jsonResponse({ detail: "run id is required" }, 400);
  const run = await waitForRun(runId, backend);
  if (!run) {
    return jsonResponse({ detail: `run ${runId} was not found` }, 404);
  }
  const threadId = typeof run["thread_id"] === "string" ? run["thread_id"] : context.params["id"];
  if (!threadId) return jsonResponse({ detail: "thread id is required" }, 400);
  const answer = await answerOfRun(threadId, runId, backend);

  const frames: string[] = [];
  const push = (event: string, data: unknown) => {
    frames.push(`id: ${nextJoinEventId()}\nevent: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
  };
  push("metadata", { run_id: runId, thread_id: threadId });
  if (answer) {
    push("messages/partial", {
      id: `phx-stream-${runId}`,
      type: "ai",
      content: answer,
      additional_kwargs: {},
    });
  }
  // Only a finished run is closed. `end` is the client's proof that the answer
  // is whole; synthesizing it for a run that is still going marks a truncated
  // answer complete while more is still being written.
  if (TERMINAL_RUN_STATES.has(runState(run))) {
    push("end", { run_id: runId, message_id: null });
  }
  return new Response(frames.join(""), {
    status: 200,
    headers: {
      "Content-Type": "text/event-stream",
      "Cache-Control": "no-cache",
      "X-Accel-Buffering": "no",
    },
  });
}

/** How long a re-join waits for a run that is still going, and how often it looks. */
const REJOIN_POLL_ATTEMPTS = 20;
const REJOIN_POLL_INTERVAL_MS = 500;

/** Read a run, waiting for it to finish when it has not. */
async function waitForRun(
  runId: string,
  backend: RelayBackend,
): Promise<Record<string, unknown> | null> {
  let last: Record<string, unknown> | null = null;
  for (let attempt = 0; attempt < REJOIN_POLL_ATTEMPTS; attempt += 1) {
    const response = await backend.send(`/runs/${encodeURIComponent(runId)}`, { method: "GET" });
    if (response.status === 404) return null;
    if (!response.ok) return last;
    const body = await response.json();
    const record = body && typeof body === "object" ? (body as Record<string, unknown>) : {};
    last = record;
    if (TERMINAL_RUN_STATES.has(runState(record))) return record;
    await new Promise((resolve) => setTimeout(resolve, REJOIN_POLL_INTERVAL_MS));
  }
  return last;
}

/** The answer a run produced, read from the conversation it belongs to. */
async function answerOfRun(
  threadId: string,
  runId: string,
  backend: RelayBackend,
): Promise<string> {
  const response = await backend.send(`/threads/${encodeURIComponent(threadId)}/messages`, {
    method: "GET",
  });
  if (!response.ok) return "";
  const body = await response.json();
  const rows = Array.isArray(body) ? body : ((record(body)["data"] as unknown[]) ?? []);
  let text = "";
  for (const row of rows) {
    const message = record(row);
    if (typeof message["run_id"] !== "string" || message["run_id"] !== runId) continue;
    text = partsText(message["parts"]);
  }
  return text;
}

/** A JSON answer the relay produced itself. */
export function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

/** Clamp a number into a range, falling back to the low bound. */
function clamp(value: number, low: number, high: number): number {
  if (!Number.isFinite(value)) return low;
  return Math.max(low, Math.min(high, Math.floor(value)));
}
