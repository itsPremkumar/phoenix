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
 * swarm (`Last-Event-ID`), so a reconnect does not replay the journal. The
 * server's `error` frame is a real failure, not a change: it is surfaced
 * through `onError` with the server's message.
 */

import { apiFetch } from "./api-client";
import { errMsg } from "./http";

export interface SwarmEventStreamHandlers {
  /** One frame arrived. Callers re-read authoritative state; never parse this as state. */
  onEvent: () => void;
  /** The server declared the stream finished (`event: end`). No `onError` follows. */
  onEnd: () => void;
  /** The stream failed. `reason` is the real one, for a visible fallback note. */
  onError: (reason: string) => void;
}

export interface SwarmEventStreamHandle {
  /** Stop consuming. Idempotent; no `onEnd`/`onError` fires after this. */
  close: () => void;
}

/**
 * Last delivered event id per swarm. Kept across subscriptions so the next
 * connection for the same swarm can send `Last-Event-ID` and resume instead of
 * replaying up to the server's whole window. Cleared when the server ends the
 * stream (a terminal swarm has nothing to resume).
 */
const resumeCursors = new Map<string, string>();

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

export function subscribeSwarmEvents(swarmId: string, handlers: SwarmEventStreamHandlers): SwarmEventStreamHandle {
  const controller = new AbortController();
  let closed = false;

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
    let buffer = "";
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (closed) return;
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        let boundary = buffer.indexOf("\n\n");
        while (boundary !== -1) {
          const frame = parseFrame(buffer.slice(0, boundary));
          buffer = buffer.slice(boundary + 2);
          if (frame.id) resumeCursors.set(swarmId, frame.id);
          if (frame.event === "end") {
            // Terminal: a later subscription for this swarm must start fresh.
            resumeCursors.delete(swarmId);
            close();
            handlers.onEnd();
            return;
          }
          if (frame.event === "error") {
            fail(errorReason(frame.data));
            return;
          }
          handlers.onEvent();
          boundary = buffer.indexOf("\n\n");
        }
      }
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

  return { close };
}
