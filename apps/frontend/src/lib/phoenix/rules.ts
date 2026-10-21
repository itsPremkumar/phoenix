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
  createThreadRequest,
  createThreadResponse,
  messageList,
  modelCatalog,
  rows,
  scheduledTask,
  scheduledTaskList,
  searchThreadsRequest,
  searchThreadsResponse,
  threadList,
  toMessageRow,
  toThreadRow,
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
  raw?: string;
  headers?: Headers;
}

/** A body in, a body out. */
export type BodyTransform = (body: unknown, context: RelayContext) => unknown;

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
    alpha: "/threads/{id}/messages/page",
    methods: ["GET"],
    handle: messagePage,
  },
  {
    alpha: "/threads/{id}/messages",
    methods: ["POST"],
    request: (body) => {
      const source = body && typeof body === "object" ? (body as Record<string, unknown>) : {};
      return { content: typeof source.content === "string" ? source.content : "" };
    },
  },
  {
    alpha: "/threads/{id}/runs/stream",
    methods: ["POST"],
    request: (body) => {
      const source = body && typeof body === "object" ? (body as Record<string, unknown>) : {};
      return { content: extractPrompt(source) };
    },
    stream: "chat",
  },
  {
    alpha: "/threads/{id}/runs/{run}/join",
    methods: ["GET"],
    handle: runJoin,
  },

  /* ── Schedules ──────────────────────────────────────────────────────── */
  {
    alpha: "/scheduled-tasks",
    methods: ["GET"],
    phoenix: "/automations",
    response: scheduledTaskList,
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
  {
    alpha: "/features",
    methods: ["GET"],
    handle: features,
  },
];

/** Find the rule that answers a request, if there is one. */
export function matchRule(method: string, path: string): MatchedRule | null {
  const upper = method.toUpperCase();
  for (const rule of RULES) {
    if (!rule.methods.includes(upper)) continue;
    const params = matchPattern(rule.alpha, path);
    if (params) return { rule, params };
  }
  return null;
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
  const direct = body.content;
  if (typeof direct === "string" && direct.trim()) return direct;
  const input = body.input;
  if (input && typeof input === "object") {
    const messages = (input as Record<string, unknown>).messages;
    if (Array.isArray(messages)) {
      for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (!message || typeof message !== "object") continue;
        const candidate = message as Record<string, unknown>;
        if (candidate.role !== "user") continue;
        if (typeof candidate.content === "string" && candidate.content.trim()) {
          return candidate.content;
        }
      }
    }
  }
  return typeof direct === "string" ? direct : "";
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
  const limit = clamp(Number(context.query.get("limit") ?? 50), 1, 500);
  const cursor = readCursor(context.query.get("before_seq"));

  let offset: number;
  let count: number;
  if (cursor === null) {
    // The first page is the newest one, and the runtime only pages forwards,
    // so the total is read first to find where the newest page starts.
    const probe = await backend.send(`/threads/${encodeURIComponent(context.params.id)}/messages/page`, {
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

  const page = await backend.send(`/threads/${encodeURIComponent(context.params.id)}/messages/page`, {
    method: "GET",
    query: new URLSearchParams({ limit: String(count), offset: String(offset) }),
  });
  if (!page.ok) return page;
  const body = await page.json();
  const data = rows(body, "data", "messages").map((row, index) => toMessageRow(row, offset + index + 1));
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
  const total = (body as Record<string, unknown>).total;
  return typeof total === "number" && Number.isFinite(total) && total >= 0 ? Math.floor(total) : 0;
}

/**
 * Rejoin a run that is already finished.
 *
 * The UI re-joins a run when its connection dropped mid-answer, and it
 * expects an event stream. The runtime answers a re-join with the run's
 * recorded state, so the relay turns that state into the frames the UI's
 * reducer reads: the run's identity, the answer it produced, and the end of
 * the stream.
 */
async function runJoin(context: RelayContext, backend: RelayBackend): Promise<Response> {
  const run = await backend.send(`/runs/${encodeURIComponent(context.params.run)}`, { method: "GET" });
  if (!run.ok) return run;
  const body = await run.json();
  const state = body && typeof body === "object" ? (body as Record<string, unknown>) : {};
  const runId = typeof state.id === "string" ? state.id : context.params.run;
  const output = typeof state.output === "string" ? state.output : "";
  const frames: string[] = [];
  let eventId = 0;
  const push = (event: string, data: unknown) => {
    eventId += 1;
    frames.push(`id: ${eventId}\nevent: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
  };
  push("metadata", { run_id: runId, thread_id: context.params.id });
  if (output) {
    push("messages/partial", {
      id: `phx-stream-${runId}`,
      type: "ai",
      content: output,
      additional_kwargs: {},
    });
  }
  push("end", { run_id: runId, message_id: null });
  return new Response(frames.join(""), {
    status: 200,
    headers: {
      "Content-Type": "text/event-stream",
      "Cache-Control": "no-cache",
      "X-Accel-Buffering": "no",
    },
  });
}

/**
 * The capability report the UI's probes read.
 *
 * The runtime reports its capabilities as a list of named features; the UI
 * asks about four specific switches. Each answer here is derived from what
 * the runtime actually reported, and a capability the runtime did not report
 * is answered "off" rather than "on".
 */
async function features(context: RelayContext, backend: RelayBackend): Promise<Response> {
  const report = await backend.send("/features", { method: "GET" });
  if (!report.ok) return report;
  const body = await report.json();
  const source = body && typeof body === "object" ? (body as Record<string, unknown>) : {};
  const list = rows(source, "features");
  const named = new Map(list.map((entry) => {
    const feature = entry as Record<string, unknown>;
    return [String(feature.name ?? ""), feature] as const;
  }));

  const tools = await backend.send("/tools", { method: "GET" });
  const toolListBody = tools.ok ? await tools.json() : {};
  const hasMcp = rows(toolListBody, "data", "tools").some((entry) => {
    const tool = entry as Record<string, unknown>;
    return String(tool.name ?? "").startsWith("mcp.");
  });

  const roles = await backend.send("/agents", { method: "GET" });
  const roleBody = roles.ok ? await roles.json() : {};
  const subagents = rows(roleBody, "data", "agents").some((entry) => {
    const role = entry as Record<string, unknown>;
    return role.execution_enabled === true;
  });

  return jsonResponse({
    ...source,
    agents_api: { enabled: named.has("threads") || named.has("runs") },
    browser_control: { enabled: false },
    mcp_tasks: { enabled: hasMcp },
    subagent_batches: { worker_running: subagents },
  });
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
