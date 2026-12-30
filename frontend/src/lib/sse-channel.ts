/**
 * Shared EventSource lifecycle for the UI's live channels.
 *
 * Native EventSource reconnects on its own, but with a browser-chosen cadence
 * and no observable state. Surfaces were marking themselves "Live" the moment
 * a subscription was created and staying that way after the stream died. This
 * helper makes the three states explicit, bounds reconnect backoff, and asks
 * the caller to refetch whenever a stream reopens (a reconnect can miss events).
 *
 * `SseContract` names the five reconnect policies in use across the UI. The
 * old helper implemented only the first one; the policy table below makes the
 * choice explicit at each call site instead of leaving it implicit in whichever
 * transport the stream happened to use.
 */

export type SseChannelStatus = "connecting" | "online" | "offline";

/** The reconnect strategies the UI's streams actually use. */
type SseReconnectPolicy =
  "ExplicitBackoff" | "NativeAuto" | "FetchNoReconnect" | "RelayNoReconnect" | "HeaderlessFetch";

interface SsePolicy {
  readonly reconnect: SseReconnectPolicy;
  readonly transport: "eventsource" | "fetch" | "relay";
  /** We close and reopen the source ourselves (only ExplicitBackoff). */
  readonly managedReconnect: boolean;
  /** Close the source on error; native auto-reconnect must not be closed. */
  readonly closeOnError: boolean;
  /** A reopened stream may have missed frames; ask the caller to refetch. */
  readonly refetchOnReopen: boolean;
  /** Session/CSRF headers are sent, so EventSource cannot be used. */
  readonly sendsHeaders: boolean;
  readonly initialBackoffMs?: number;
  readonly maxBackoffMs?: number;
}

/**
 * Named policies, keyed by the exact words used in the consolidation design.
 * 1000 → 30000 is the bounded exponential backoff of ExplicitBackoff.
 */
export const SSE_RECONNECT_POLICIES: Readonly<Record<SseReconnectPolicy, SsePolicy>> = {
  ExplicitBackoff: {
    reconnect: "ExplicitBackoff",
    transport: "eventsource",
    managedReconnect: true,
    closeOnError: true,
    refetchOnReopen: true,
    sendsHeaders: false,
    initialBackoffMs: 1000,
    maxBackoffMs: 30_000,
  },
  NativeAuto: {
    reconnect: "NativeAuto",
    transport: "eventsource",
    managedReconnect: false,
    closeOnError: false,
    refetchOnReopen: false,
    sendsHeaders: false,
  },
  FetchNoReconnect: {
    reconnect: "FetchNoReconnect",
    transport: "fetch",
    managedReconnect: false,
    closeOnError: true,
    refetchOnReopen: false,
    sendsHeaders: true,
  },
  RelayNoReconnect: {
    reconnect: "RelayNoReconnect",
    transport: "relay",
    managedReconnect: false,
    closeOnError: true,
    refetchOnReopen: false,
    sendsHeaders: true,
  },
  HeaderlessFetch: {
    reconnect: "HeaderlessFetch",
    transport: "fetch",
    managedReconnect: false,
    closeOnError: true,
    refetchOnReopen: false,
    sendsHeaders: false,
  },
};

/**
 * One stream's declared shape. `events` is the exact set of named frames the
 * surface handles: adding a backend frame is a contract change, not a surprise.
 */
export interface SseContract {
  readonly name: string;
  readonly url: string;
  readonly policy: SseReconnectPolicy;
  readonly events: readonly string[];
  readonly description?: string;
}

/**
 * Header-bearing loops are intentional exceptions to EventSource: it cannot
 * send the Gateway's session/CSRF headers, so `swarm-events.ts` reads the body
 * of an `apiFetch` response (FetchNoReconnect) and `phoenix/proxy.ts` relays it
 * (RelayNoReconnect). Neither reconnects — a resubscribe is an explicit caller
 * decision. HeaderlessFetch is the no-session-body-reading variant.
 */
export const SSE_HEADER_BEARING_EXCEPTIONS = [
  "FetchNoReconnect",
  "RelayNoReconnect",
] as const satisfies readonly SseReconnectPolicy[];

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
  /** Reconnect policy. Defaults to ExplicitBackoff (the historical behavior). */
  policy?: SseReconnectPolicy;
  /** Optional named contract; its policy is used when `policy` is omitted. */
  contract?: SseContract;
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
  const policy =
    SSE_RECONNECT_POLICIES[options.contract?.policy ?? options.policy ?? "ExplicitBackoff"];
  const initial = options.initialBackoffMs ?? policy.initialBackoffMs ?? 1000;
  const ceiling = options.maxBackoffMs ?? policy.maxBackoffMs ?? 30_000;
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
      // Only managed reconnects need an explicit refetch: NativeAuto streams
      // keep their own connection, and header-bearing loops never reconnect.
      if (policy.refetchOnReopen) options.onReopen?.();
    };
    source.onerror = (event: Event) => {
      options.onConnectionError?.(event);
      publish("offline");
      if (!policy.managedReconnect) {
        // NativeAuto leaves the source alone so the browser can reopen it;
        // fetch/relay streams are closed and deliberately stay closed.
        if (policy.closeOnError) {
          source?.close();
          source = null;
        }
        return;
      }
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

/**
 * Gate a reopen callback so a subscription's first open is not a reconnect.
 *
 * `subscribeSseChannel` reports every successful open through `onReopen`,
 * including the first one. A caller that already read its data when it
 * subscribed wants the refetch only after an actual reconnect - treating the
 * first open as one re-entered the code that created the subscription, which
 * resubscribed and opened again, forever.
 */
export function skipFirstOpen(refetch: () => void): () => void {
  let opened = false;
  return () => {
    if (!opened) {
      opened = true;
      return;
    }
    refetch();
  };
}
