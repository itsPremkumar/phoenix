/**
 * Shared EventSource lifecycle for the UI's live channels.
 *
 * Native EventSource reconnects on its own, but with a browser-chosen cadence
 * and no observable state. Surfaces were marking themselves "Live" the moment
 * a subscription was created and staying that way after the stream died. This
 * helper makes the three states explicit, bounds reconnect backoff, and asks
 * the caller to refetch whenever a stream reopens (a reconnect can miss events).
 */

export type SseChannelStatus = "connecting" | "online" | "offline";

export interface SseChannelOptions {
  url: string;
  /** Named frames this channel understands. */
  events: readonly string[];
  onEvent: (type: string, data: unknown) => void;
  onStatus?: (status: SseChannelStatus) => void;
  /** Called on every successful (re)open so the caller can refetch missed rows. */
  onReopen?: () => void;
  onConnectionError?: (event: Event) => void;
  initialBackoffMs?: number;
  maxBackoffMs?: number;
}

function parseData(raw: unknown): unknown {
  if (typeof raw !== "string" || !raw) return null;
  try {
    return JSON.parse(raw);
  } catch {
    return raw;
  }
}

/** Subscribe to a named-frame SSE channel. Returns an idempotent disposer. */
export function subscribeSseChannel(options: SseChannelOptions): () => void {
  const initial = options.initialBackoffMs ?? 1000;
  const ceiling = options.maxBackoffMs ?? 30_000;
  let source: EventSource | null = null;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let attempt = 0;
  let closed = false;
  let reconnecting = false;

  const publish = (status: SseChannelStatus) => options.onStatus?.(status);

  const connect = () => {
    if (closed) return;
    reconnecting = false;
    publish("connecting");
    source = new EventSource(options.url);
    for (const type of options.events) {
      source.addEventListener(type, (event: Event) => {
        options.onEvent(type, parseData((event as MessageEvent<string>).data));
      });
    }
    source.onopen = () => {
      attempt = 0;
      publish("online");
      // Events emitted while disconnected are not replayed by this stream.
      options.onReopen?.();
    };
    source.onerror = (event: Event) => {
      options.onConnectionError?.(event);
      publish("offline");
      source?.close();
      source = null;
      if (closed || reconnecting) return;
      reconnecting = true;
      const delay = Math.min(ceiling, initial * 2 ** attempt);
      attempt += 1;
      retryTimer = setTimeout(() => {
        retryTimer = null;
        connect();
      }, delay);
    };
  };

  connect();
  return () => {
    if (closed) return;
    closed = true;
    if (retryTimer !== null) clearTimeout(retryTimer);
    source?.close();
    source = null;
    publish("offline");
  };
}
