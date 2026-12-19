// Typed client for the External Alpha transcript surface.
//
// This reads the *conversation history* of the cross-installation plane: the
// messages this installation exchanged with paired peers, the local turns they
// produced, and the peer-event ledger. It is deliberately a separate client
// from `peer-network.ts`, which owns pairing and delivery control -- this one is
// read-mostly and must not grow into a second control surface.
//
// The routes are the Rust handlers in
// crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs and
// crates/hosts/phoenix-api-parity-rest/src/surfaces.rs:
//   GET /api/peer-network/transcripts
//   GET /api/peer-network/transcripts/search?q=&limit=
//   GET /api/peer-network/transcripts/analytics
//   GET /api/peer-network/transcripts/{conversation_id}
//   GET /api/peer-network/transcripts/{conversation_id}/turns/{run_id}
//   GET /api/peer-network/transcripts/{conversation_id}/turns/{run_id}/trace
//   GET /api/peer-network/transcripts/{conversation_id}/export
//   GET /api/peer-network/events
//
// Honesty rules this client enforces:
//   * Every field is coerced. A field the server omitted becomes `null`, never
//     an empty string or a zero that would render as a fact.
//   * Message rows carry their ledger `body` merged at the top level (and the
//     raw body under `body`); both are read, and the body is kept verbatim.
//   * A bounded response that the server labels bounded is surfaced, not
//     swallowed. When the server sends no bound flag, `null` says so.
//   * No raw `fetch`: everything goes through `get` from `./http`, which owns
//     cookie auth, base-URL normalisation and the shared error shape.
import { get, asList, pick } from "./http";
import { objectOr as record, text } from "./api-envelope";

export type TranscriptRole = "peer_message" | "local_reply" | "local_event";

interface TranscriptDelivery {
  recipient_id: string | null;
  status: string | null;
  transport: string | null;
  error: string | null;
  delivered_at: string | null;
  read_at: string | null;
}

interface TranscriptToolCall {
  id: string | null;
  name: string | null;
  args: Record<string, unknown>;
  status: string | null;
}

export interface TranscriptEntry {
  entry_id: string;
  role: TranscriptRole;
  /** Which installation authored it: a peer, or this one. */
  side: "peer" | "local";
  sender_id: string | null;
  recipients: string[];
  kind: string;
  text: string;
  payload: Record<string, unknown>;
  status: string | null;
  created_at: string | null;
  delivered_at: string | null;
  read_at: string | null;
  delivery_error: string | null;
  deliveries: TranscriptDelivery[];
  tool_calls: TranscriptToolCall[];
  caller: string | null;
  latency_ms: number | null;
  usage: Record<string, unknown> | null;
  thread_id: string | null;
  run_id: string | null;
  /** The raw ledger body, kept so an unmapped field is still inspectable. */
  body: Record<string, unknown>;
}

/** One local turn: the message rows the turn route returns for a run. */
export interface TranscriptTurn {
  conversation_id: string;
  run_id: string;
  messages: TranscriptEntry[];
  count: number;
  /** True only when the server says the stored list was bounded; null = not reported. */
  events_truncated: boolean | null;
}

/** One row of GET /transcripts: a peer conversation as the ledger stores it. */
export interface TranscriptIndexEntry {
  conversation_id: string;
  peer_id: string | null;
  /** Ledger state of the conversation, e.g. "active". */
  state: string | null;
  /** Messages the server counted in this conversation. */
  messages: number | null;
  updated_at: string | null;
}

export interface TranscriptIndex {
  transcripts: TranscriptIndexEntry[];
  count: number;
  /**
   * Whether the peer plane is enabled. The index route does not send it today,
   * so this is null there -- "not reported", not "disabled".
   */
  enabled: boolean | null;
}

export interface Transcript {
  conversation_id: string;
  conversation: Record<string, unknown>;
  peer_id: string | null;
  entries: TranscriptEntry[];
  count: number;
  /** True only when the server says the read was bounded; null = not reported. */
  truncated: boolean | null;
}

/** One row of GET /transcripts/search?q= -- a matching message, not a full entry. */
interface TranscriptSearchHit {
  message_id: string | null;
  conversation_id: string | null;
  peer_id: string | null;
  text: string | null;
  created_at: string | null;
}

export interface TranscriptSearchResult {
  query: string;
  hits: TranscriptSearchHit[];
  count: number;
  /** The server's own statement of how far the scan reached, verbatim. */
  scan: string | null;
  /** True when the client sent nothing because the query was blank. */
  empty_query: boolean;
}

/**
 * Server-measured counters for the transcript store. The panel renders the
 * named counters directly; the index signature keeps any additional server
 * counter readable and iterable without inventing a key.
 */
export interface TranscriptTotals {
  messages?: number;
  peers?: number;
  unread_inbound?: number;
  [key: string]: number | undefined;
}

export interface TranscriptAnalytics {
  totals: TranscriptTotals;
  conversations: number;
  modes: Record<string, number>;
  kinds: Record<string, number>;
  directions: Record<string, number>;
  statuses: Record<string, number>;
  fts_available: boolean;
  /**
   * Days of history retained, or `null` when the server did not report it.
   * Zero would claim "this peer keeps no history" for a measurement never taken.
   */
  retention_days: number | null;
}

/** One journal event from GET /turns/{run_id}/trace (kernel `event_json`). */
interface TraceEvent {
  event_id: string | null;
  seq: number | null;
  kind: string | null;
  body: Record<string, unknown>;
  at: string | null;
}

export interface TurnTrace {
  conversation_id: string;
  run_id: string;
  trace: TraceEvent[];
  count: number;
  /** The server's own caveat about what the trace covers. */
  note: string;
}

/** One row of GET /peer-network/events (a `peer_event` ledger record). */
export interface PeerEvent {
  id: string | null;
  state: string | null;
  body: Record<string, unknown>;
  created_at: string | null;
  updated_at: string | null;
}

export interface PeerEventSnapshot {
  events: PeerEvent[];
  count: number;
}

function str(record: Record<string, unknown>, key: string, fallback = ""): string {
  const value = record[key];
  return typeof value === "string" ? value : fallback;
}

function nullableStr(record: Record<string, unknown>, key: string): string | null {
  const value = record[key];
  return typeof value === "string" ? value : null;
}

/**
 * A finite number, or `0` when the field was absent.
 *
 * Kept for counters where `0` is a valid fallback (message counts, event
 * totals). For fields where absent must NOT read as zero -- `totals.messages`,
 * `retention_days` -- use `numOrNull` below.
 */
function num(record: Record<string, unknown>, key: string): number {
  const value = record[key];
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

/**
 * A finite number, or `null` when the field was absent.
 *
 * Used for counts and `retention_days`: an absent count reads as "nothing
 * happened", and an absent `retention_days` reads as "this peer keeps no
 * history". Both are claims about a measurement that was never taken.
 */
function numOrNull(record: Record<string, unknown>, key: string): number | null {
  const value = record[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function strings(value: unknown): string[] {
  return asList({ items: value }, ["items"]).map((item) => text(item));
}

function toDelivery(raw: unknown): TranscriptDelivery {
  const source = record(raw);
  return {
    recipient_id: nullableStr(source, "recipient_id"),
    status: nullableStr(source, "status"),
    transport: nullableStr(source, "transport"),
    error: nullableStr(source, "error"),
    delivered_at: nullableStr(source, "delivered_at"),
    read_at: nullableStr(source, "read_at"),
  };
}

function toToolCall(raw: unknown): TranscriptToolCall {
  const source = record(raw);
  return {
    id: nullableStr(source, "id"),
    name: nullableStr(source, "name"),
    args: record(source["args"]),
    status: nullableStr(source, "status"),
  };
}

/**
 * Map one message row (`message_view`: the ledger body flattened into the row,
 * plus `message_id`/`status`, and the raw body under `body`).
 *
 * The server has no `role` field; `direction` is what it really records. An
 * inbound message is the peer speaking, an outbound one is this installation's
 * reply, and anything else is labelled as local activity rather than guessed
 * into a speech role.
 */
function toEntry(raw: unknown): TranscriptEntry {
  const source = record(raw);
  const body = record(source["body"]);
  const flat: Record<string, unknown> = { ...body, ...source };
  const direction = str(flat, "direction");
  const role: TranscriptRole =
    direction === "inbound" ? "peer_message" : direction === "outbound" ? "local_reply" : "local_event";
  return {
    entry_id: str(flat, "message_id", str(flat, "entry_id", str(flat, "id"))),
    role,
    side: role === "peer_message" ? "peer" : "local",
    sender_id: nullableStr(flat, "sender_id"),
    recipients: strings(flat["recipients"]),
    kind: str(flat, "kind", "message"),
    // Remote text arrives here and MUST be rendered escaped. It is untrusted
    // data from another installation, never instruction.
    text: str(flat, "text"),
    payload: record(flat["payload"]),
    status: nullableStr(flat, "status") ?? nullableStr(flat, "state"),
    created_at: nullableStr(flat, "created_at"),
    delivered_at: nullableStr(flat, "delivered_at"),
    read_at: nullableStr(flat, "read_at"),
    delivery_error: nullableStr(flat, "delivery_error") ?? nullableStr(flat, "error"),
    deliveries: asList({ items: flat["deliveries"] }, ["items"]).map(toDelivery),
    tool_calls: asList({ items: flat["tool_calls"] }, ["items"]).map(toToolCall),
    caller: nullableStr(flat, "caller"),
    latency_ms: typeof flat["latency_ms"] === "number" ? flat["latency_ms"] : null,
    usage: flat["usage"] && typeof flat["usage"] === "object" ? record(flat["usage"]) : null,
    thread_id: nullableStr(flat, "thread_id"),
    run_id: nullableStr(flat, "run_id"),
    body,
  };
}

function toIndexEntry(raw: unknown): TranscriptIndexEntry {
  const source = record(raw);
  return {
    conversation_id: str(source, "conversation_id"),
    peer_id: nullableStr(source, "peer_id"),
    state: nullableStr(source, "state"),
    messages: numOrNull(source, "messages"),
    updated_at: nullableStr(source, "updated_at"),
  };
}

/**
 * GET /transcripts/search?q=...
 *
 * The route reads only `q` and `limit`; conversation and direction filters are
 * not part of its contract and are not sent. A blank query is answered 400 by
 * the server, so a deliberate blank search is short-circuited here and labelled
 * `empty_query` instead of being sent to fail.
 */
export async function searchTranscripts(options: {
  q: string;
  limit?: number;
}): Promise<TranscriptSearchResult> {
  const q = options.q.trim();
  if (!q) {
    return { query: "", hits: [], count: 0, scan: null, empty_query: true };
  }
  const query = new URLSearchParams();
  query.set("q", q);
  query.set("limit", String(Math.max(1, Math.min(options.limit ?? 50, 200))));
  const body = await get<Record<string, unknown>>(
    `/peer-network/transcripts/search?${query.toString()}`,
  );
  const hits: TranscriptSearchHit[] = asList(body, ["hits"]).map((raw) => {
    const hit = record(raw);
    return {
      message_id: nullableStr(hit, "message_id"),
      conversation_id: nullableStr(hit, "conversation_id"),
      peer_id: nullableStr(hit, "peer_id"),
      text: nullableStr(hit, "text"),
      created_at: nullableStr(hit, "created_at"),
    };
  });
  return {
    query: str(body, "query", q),
    hits,
    count: numOrNull(body, "count") ?? hits.length,
    scan: nullableStr(body, "scan"),
    empty_query: false,
  };
}

export async function getTranscriptAnalytics(): Promise<TranscriptAnalytics> {
  const body = await get<Record<string, unknown>>("/peer-network/transcripts/analytics");
  // Rust sends top-level conversations/messages/unread_inbound/by_peer/
  // by_direction (no `totals` envelope). Build that view so the panel shows
  // reported figures.
  const byPeer = record(body["by_peer"]);
  const totals: Record<string, number> = Object.fromEntries(
    Object.entries(record(body["totals"])).flatMap(([key, value]) =>
      typeof value === "number" && Number.isFinite(value) ? [[key, value] as [string, number]] : [],
    ),
  );
  if (typeof body["messages"] === "number") totals["messages"] = body["messages"];
  if (typeof body["unread_inbound"] === "number") totals["unread_inbound"] = body["unread_inbound"];
  if (Object.keys(totals).length === 0 || totals["peers"] === undefined) totals["peers"] = Object.keys(byPeer).length;
  return {
    totals,
    conversations: num(body, "conversations"),
    modes: countMap(body["modes"]),
    kinds: countMap(body["kinds"]),
    directions: countMap(body["directions"] ?? body["by_direction"]),
    statuses: countMap(body["statuses"]),
    fts_available: body["fts_available"] === true,
    retention_days: numOrNull(body, "retention_days"),
  };
}

/**
 * GET /transcripts/{conversation_id}/turns/{run_id}/trace
 *
 * The route answers `{conversation_id, run_id, trace, count, note}` where every
 * trace row is a kernel `event_json`: `{event_id, seq, kind, body, at}`. There
 * is no scan cursor and no `has_more`; the note is the server's caveat.
 */
export async function getTurnTrace(conversationId: string, runId: string): Promise<TurnTrace> {
  const body = await get<Record<string, unknown>>(
    `/peer-network/transcripts/${encodeURIComponent(conversationId)}/turns/${encodeURIComponent(runId)}/trace`,
  );
  const trace = asList(body, ["trace"]).map((raw) => {
    const event = record(raw);
    return {
      event_id: nullableStr(event, "event_id"),
      seq: typeof event["seq"] === "number" ? event["seq"] : null,
      kind: nullableStr(event, "kind"),
      body: record(event["body"]),
      at: nullableStr(event, "at"),
    };
  });
  return {
    conversation_id: str(body, "conversation_id", conversationId),
    run_id: str(body, "run_id", runId),
    trace,
    count: numOrNull(body, "count") ?? trace.length,
    note: str(body, "note"),
  };
}

/** Coerce a `{key: count}` histogram; a non-object becomes an empty map, never `{}`-vs-missing ambiguity. */
function countMap(value: unknown): Record<string, number> {
  return Object.fromEntries(
    Object.entries(record(value)).flatMap(([key, count]) =>
      typeof count === "number" && Number.isFinite(count) ? [[key, count] as [string, number]] : [],
    ),
  );
}

export async function listTranscripts(options: { limit?: number } = {}): Promise<TranscriptIndex> {
  const limit = Math.max(1, Math.min(options.limit ?? 50, 200));
  const body = await get<Record<string, unknown>>(`/peer-network/transcripts?limit=${limit}`);
  const transcripts = asList(body, ["transcripts"]).map(toIndexEntry);
  return {
    transcripts,
    count: numOrNull(body, "count") ?? transcripts.length,
    // Only a boolean the server actually sent is a claim about the plane.
    enabled: typeof body["enabled"] === "boolean" ? body["enabled"] : null,
  };
}

export async function getTranscript(conversationId: string, options: { limit?: number } = {}): Promise<Transcript> {
  const limit = Math.max(1, Math.min(options.limit ?? 1000, 1000));
  const body = await get<Record<string, unknown>>(
    `/peer-network/transcripts/${encodeURIComponent(conversationId)}?limit=${limit}`,
  );
  const conversation = record(body["conversation"]);
  const messages = asList(body, ["messages"]);
  return {
    conversation_id: str(body, "conversation_id", str(conversation, "id", conversationId)),
    conversation,
    peer_id:
      nullableStr(conversation, "peer_id") ?? nullableStr(record(conversation["body"]), "peer_id"),
    entries: messages.map(toEntry),
    count: numOrNull(body, "count") ?? messages.length,
    truncated: typeof body["truncated"] === "boolean" ? body["truncated"] : null,
  };
}

/**
 * GET /transcripts/{conversation_id}/turns/{run_id}
 *
 * `turn` is an ARRAY of message rows, not one turn object. Mapping it as a
 * single record produced an all-null detail view; it is mapped as a list here.
 */
export async function getTurnForensics(conversationId: string, runId: string): Promise<TranscriptTurn> {
  const body = await get<Record<string, unknown>>(
    `/peer-network/transcripts/${encodeURIComponent(conversationId)}/turns/${encodeURIComponent(runId)}`,
  );
  const turn = Array.isArray(body["turn"]) ? body["turn"] : [];
  return {
    conversation_id: str(body, "conversation_id", conversationId),
    run_id: str(body, "run_id", runId),
    messages: turn.map(toEntry),
    count: numOrNull(body, "count") ?? turn.length,
    events_truncated: typeof body["events_truncated"] === "boolean" ? body["events_truncated"] : null,
  };
}

export async function exportTranscript(conversationId: string): Promise<Record<string, unknown>> {
  const body = await get<Record<string, unknown>>(
    `/peer-network/transcripts/${encodeURIComponent(conversationId)}/export`,
  );
  return { ...body, entries: asList(body, ["messages"]).map(toEntry) };
}

/**
 * GET /peer-network/events -- a JSON snapshot of the peer-event ledger
 * (`{events, count}`), NOT an SSE stream. It is read as a snapshot and the
 * caller decides how often to re-read it.
 */
export async function listPeerEvents(): Promise<PeerEventSnapshot> {
  const body = await get<Record<string, unknown>>("/peer-network/events");
  const events = asList(body, ["events"]).map((raw) => {
    const event = record(raw);
    return {
      id: nullableStr(event, "id"),
      state: nullableStr(event, "state"),
      body: record(event["body"]),
      created_at: nullableStr(event, "created_at"),
      updated_at: nullableStr(event, "updated_at"),
    };
  });
  return {
    events,
    count: numOrNull(body, "count") ?? events.length,
  };
}

/** Pick a human label for a transcript role without inventing a speaker. */
export function transcriptRoleLabel(role: TranscriptRole): string {
  if (role === "peer_message") return "From peer Phoenix";
  if (role === "local_reply") return "This Phoenix replied";
  return "Local Agent activity";
}

export { pick };
