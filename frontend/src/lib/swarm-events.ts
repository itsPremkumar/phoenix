/**
 * swarm-events.ts — consuming one swarm's ordered event stream.
 *
 * `GET /api/swarms/{swarm_id}/events/stream` is server-sent events, and two
 * properties of that stream decide the whole design here:
 *
 * 1. Every frame is NAMED by the runtime's event type (`SWARM_STARTED`,
 *    `TASK_FAILED`, …) — a vocabulary owned by the backend's event journal.
 *    The browser `EventSource` delivers named events only to listeners
 *    registered for that exact name, so a client that must react to *any*
 *    change would have to freeze the vocabulary into a listener list that
 *    silently stops seeing event types the backend adds later. Reading the
 *    response body directly treats every frame as the one thing this client
 *    needs — a change notification — with no vocabulary coupling.
 * 2. `EventSource` cannot send the Gateway's session/CSRF headers, while
 *    `apiFetch` can, so the subscription travels the same auth path as every
 *    other read. This is the documented Header-bearing exception to the
 *    `SseContract` policies in `lib/sse-channel.ts`: `FetchNoReconnect` (no
 *    automatic reopen; the caller decides when to resubscribe). It stays on
 *    the fetch transport deliberately — adopting `subscribeSseChannel` here
 *    would drop the session/CSRF headers.
 *
 * The stream is a notification, never a second source of truth: `onEvent`
 * means "something changed — re-read the detail you trust". `onEnd` is the
 * server's terminal frame (the swarm reached a final verdict, or the server's
 * observation window closed). `onError` carries the real reason so the caller
 * can disclose why it stopped streaming instead of going quiet.
 *
 * A resubscription resumes from the last frame id this module saw for the
 * swarm (`Last-Event-ID`), so a reconnect does not replay the journal. When the
 * bounded replay cannot reach that cursor the server labels the hole with a
 * `gap` frame carrying its own skipped count: the notice is surfaced to the
 * caller (and kept on the handle) instead of being consumed as one more
 * anonymous refresh. The server's `error` frame is a real failure, not a
 * change: it is surfaced through `onError` with the server's message.
 */

import { apiFetch } from "./api-client";
import { errMsg } from "./http";

/**
 * One labelled hole in a swarm's event stream (`event: gap`).
 *
 * The server sends this when a reconnect's bounded replay cannot reach the
 * requested cursor: the events between the cursor and the oldest replayed one
 * were not delivered. Every count is the server's own, or `null` when the
 * frame did not carry a readable number - never a locally guessed zero.
 */
export interface SwarmEventGap {
  /** How many journal events the client did not see. */
  skipped: number | null;
  /** The sequence the client resumed after, when the server sent it. */
  resumedAfter: number | null;
  /** The oldest sequence the server could replay, when it sent it. */
  oldestReplayed: number | null;
}

export interface SwarmEventStreamHandlers {
  /** One frame arrived. Callers re-read authoritative state; never parse this as state. */
  onEvent: () => void;
  /** The server declared the stream finished (`event: end`). No `onError` follows. */
  onEnd: () => void;
  /** The stream failed. `reason` is the real one, for a visible fallback note. */
  onError: (reason: string) => void;
  /**
   * The server labelled a hole in the journal (`event: gap`).
   *
   * A gap is neither an event nor a failure: the stream continues, and
   * `onEvent` still fires because the swarm may have changed. This carries
   * the server's skipped count so the caller can disclose what it missed
   * instead of refreshing silently.
   */
  onGap?: (gap: SwarmEventGap) => void;
}

export interface SwarmEventStreamHandle {
  /** Stop consuming. Idempotent; no `onEnd`/`onError` fires after this. */
  close: () => void;
  /**
   * The last gap the server labelled on this subscription, or `null`.
   *
   * The notice also reaches `onGap` as it arrives; this is for callers that
   * hold the handle and cannot pass a handler of their own.
   */
  lastGap: () => SwarmEventGap | null;
}

/**
 * Last delivered event id per swarm. Kept across subscriptions so the next
 * connection for the same swarm can send `Last-Event-ID` and resume instead of
 * replaying up to the server's whole window. Cleared when the server ends the
 * stream (a terminal swarm has nothing to resume).
 */
const resumeCursors = new Map<string, string>();
const MAX_SWARM_EVENT_FRAME_BYTES = 1024 * 1024;
const SWARM_EVENT_DECODE_CHUNK_BYTES = 64 * 1024;

/** One SSE frame split into the fields this client uses. */
interface SseFrame {
  event: string | null;
  id: string | null;
  data: string;
}

function parseFrame(frame: string): SseFrame {
  let event: string | null = null;
  let id: string | null = null;
  const data: string[] = [];
  for (const line of frame.split("\n")) {
    if (line.startsWith("event:")) event = line.slice(6).trim();
    else if (line.startsWith("id:")) id = line.slice(3).trim();
    else if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
  }
  return { event, id, data: data.join("\n") };
}

/** The server's `error` frame carries `{message}`; anything else is shown as-is. */
function errorReason(data: string): string {
  try {
    const parsed: unknown = JSON.parse(data);
    if (parsed && typeof parsed === "object" && "message" in parsed) {
      const message = (parsed as { message?: unknown }).message;
      if (typeof message === "string" && message.trim()) return message;
    }
  } catch {
    // Not JSON: fall through and disclose the raw frame body.
  }
  return data.trim() || "the swarm event stream reported an error";
}

/**
 * The server's `gap` frame carries `{resumed_after, oldest_replayed, skipped}`.
 *
 * Unreadable fields stay `null`: a frame this client cannot parse must not be
 * reported as "zero events skipped".
 */
function gapNotice(data: string): SwarmEventGap {
  const absent: SwarmEventGap = {
    skipped: null,
    resumedAfter: null,
    oldestReplayed: null,
  };
  let parsed: unknown;
  try {
    parsed = JSON.parse(data);
  } catch {
    return absent;
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return absent;
  }
  const row = parsed as Record<string, unknown>;
  const count = (value: unknown): number | null =>
    typeof value === "number" && Number.isFinite(value) ? value : null;
  return {
    skipped: count(row["skipped"]),
    resumedAfter: count(row["resumed_after"]),
    oldestReplayed: count(row["oldest_replayed"]),
  };
}

export function subscribeSwarmEvents(swarmId: string, handlers: SwarmEventStreamHandlers): SwarmEventStreamHandle {
  const controller = new AbortController();
  let closed = false;
  let lastGap: SwarmEventGap | null = null;

  const close = () => {
    closed = true;
    controller.abort();
  };
  const fail = (reason: string) => {
    if (closed) return;
    close();
    handlers.onError(reason);
  };

  void (async () => {
    let response: Response;
    const cursor = resumeCursors.get(swarmId);
    try {
      response = await apiFetch(`/swarms/${encodeURIComponent(swarmId)}/events/stream`, {
        signal: controller.signal,
        ...(cursor ? { headers: { "Last-Event-ID": cursor } } : {}),
      });
    } catch (err) {
      fail(errMsg(err));
      return;
    }
    const body = response.body;
    if (!body) {
      fail("the Gateway returned no event-stream body");
      return;
    }
    const reader = body.getReader();
    const decoder = new TextDecoder();
    const byteLengthEncoder = new TextEncoder();
    let buffer = "";
    let frameLines: string[] = [];
    let frameBytes = 0;
    const consumeFrame = (frame: SseFrame): boolean => {
      if (frame.id) resumeCursors.set(swarmId, frame.id);
      if (frame.event === "end") {
        // Terminal: a later subscription for this swarm must start fresh.
        resumeCursors.delete(swarmId);
        close();
        handlers.onEnd();
        return false;
      }
      if (frame.event === "error") {
        fail(errorReason(frame.data));
        return false;
      }
      if (frame.event === "gap") {
        // The server labelled a hole it could not replay. The stream is
        // still healthy, so this is a notice, not a failure - and not one
        // more anonymous event either.
        lastGap = gapNotice(frame.data);
        handlers.onGap?.(lastGap);
      }
      handlers.onEvent();
      return true;
    };
    const drain = (final: boolean): boolean => {
      for (;;) {
        const index = buffer.search(/[\r\n]/);
        if (index < 0 || (!final && buffer[index] === "\r" && index === buffer.length - 1)) break;
        const delimiterBytes = buffer[index] === "\r" && buffer[index + 1] === "\n" ? 2 : 1;
        const line = buffer.slice(0, index);
        buffer = buffer.slice(index + delimiterBytes);
        frameBytes += byteLengthEncoder.encode(line).byteLength + delimiterBytes;
        if (frameBytes > MAX_SWARM_EVENT_FRAME_BYTES) {
          throw new Error("swarm event frame exceeds the 1 MiB limit");
        }
        if (!line) {
          const keepReading = consumeFrame(parseFrame(frameLines.join("\n")));
          frameLines = [];
          frameBytes = 0;
          if (!keepReading) return false;
        } else {
          frameLines.push(line);
        }
      }
      if (byteLengthEncoder.encode(buffer).byteLength + frameBytes > MAX_SWARM_EVENT_FRAME_BYTES) {
        throw new Error("swarm event frame exceeds the 1 MiB limit");
      }
      return true;
    };
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (closed) return;
        if (done) break;
        for (let offset = 0; offset < value.byteLength; offset += SWARM_EVENT_DECODE_CHUNK_BYTES) {
          const end = Math.min(offset + SWARM_EVENT_DECODE_CHUNK_BYTES, value.byteLength);
          buffer += decoder.decode(value.subarray(offset, end), { stream: true });
          if (!drain(false)) return;
        }
      }
      buffer += decoder.decode();
      if (!drain(true)) return;
    } catch (err) {
      fail(errMsg(err));
      return;
    }
    // Clean EOF without an `end` frame: the server closed the observation
    // window (its own timeout). Treat it like `end` for the caller's decision,
    // but keep the cursor: a resubscribe resumes where this window stopped.
    if (!closed) {
      close();
      handlers.onEnd();
    }
  })();

  return { close, lastGap: () => lastGap };
}
