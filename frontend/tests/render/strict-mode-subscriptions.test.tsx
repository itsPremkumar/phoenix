// StrictMode subscription harness.
//
// React's StrictMode double-invokes effects in development: setup -> cleanup ->
// setup. A subscription whose cleanup does not release the SAME resource leaves
// one extra subscription per mount. Each case below mounts a real subscription
// owner inside <StrictMode>, counts the live resources on a stubbed edge, and
// asserts the count is exactly one after mount and zero after unmount.
//
// The stubs are edges only - the network transport, the interval factory, the
// EventSource class - and each one fails loudly on a call the owner should
// never make (a different URL, an unknown interval id, a second close).

import { act, render } from "@testing-library/react";
import { StrictMode, useEffect } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ActivityStatus } from "@/components/ActivityStatus";
import { NetworkWaitBubbles } from "@/components/NetworkWaitBubbles";
import { subscribeRoomEvents } from "@/lib/comm";

const THREAD_ID = "strict-mode-thread";
const WAITS_PATH = `/threads/${THREAD_ID}/network-waits`;
const ROOM = "ops";
const ROOM_STREAM_URL = `/api/groups/${ROOM}/stream`;
const ROOM_EVENT_TYPES = ["room_event", "resync"] as const;
/** NetworkWaitBubbles' poll cadence; the test pins it so a change is visible. */
const POLL_MS = 5_000;

/** The quiet timeline: reported, nothing parked, so only the poll interval runs. */
const QUIET_TIMELINE = {
  reported: true,
  reason: "",
  detail: "",
  connectivity: {},
  bounded: null,
  max_attempts: null,
  waits: [],
  open_wait: null,
  wait_seconds: null,
  total_waits: 0,
  returned_waits: 0,
};

interface FetchHookHost {
  __phoenixFetch__?: (path: string, init?: RequestInit) => Promise<Response>;
}

/**
 * Install the transport hook `api-client` resolves per request.
 *
 * This is the same seam `main.tsx` uses for the real relay, so the component,
 * `http.ts` and the payload mapper all stay real; only the socket is replaced.
 */
function installFetchHook(
  hook: (path: string, init?: RequestInit) => Promise<Response>,
): void {
  const host = globalThis as FetchHookHost;
  host.__phoenixFetch__ = hook;
}

interface IntervalRecord {
  handler: TimerHandler;
  delay: number | undefined;
}

interface ListenerCall {
  type: string;
  handler: EventListenerOrEventListenerObject | null;
}

/**
 * A room stream whose constructor, listener registry and close() all enforce
 * the lifecycle contract. `live` is the resource count the test asserts on.
 */
class FakeEventSource {
  static created: FakeEventSource[] = [];
  static live: FakeEventSource[] = [];

  readonly url: string;
  readonly listeners = new Map<string, Set<EventListener>>();
  closed = false;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;

  constructor(url: string) {
    if (url !== ROOM_STREAM_URL) {
      throw new Error(`unexpected SSE url: ${url}`);
    }
    this.url = url;
    FakeEventSource.created.push(this);
    FakeEventSource.live.push(this);
  }

  addEventListener(type: string, listener: EventListener): void {
    if (this.closed) {
      throw new Error(`listener for "${type}" added to a closed SSE stream`);
    }
    const listeners = this.listeners.get(type) ?? new Set<EventListener>();
    if (listeners.has(listener)) {
      throw new Error(`duplicate "${type}" listener on one SSE stream`);
    }
    listeners.add(listener);
    this.listeners.set(type, listeners);
  }

  removeEventListener(type: string, listener: EventListener): void {
    this.listeners.get(type)?.delete(listener);
  }

  emit(type: string, data: unknown): void {
    const event = new MessageEvent(type, { data: JSON.stringify(data) });
    for (const listener of this.listeners.get(type) ?? []) listener(event);
  }

  close(): void {
    if (this.closed) throw new Error("SSE stream closed twice");
    const index = FakeEventSource.live.indexOf(this);
    if (index === -1) throw new Error("closing an SSE stream that was not live");
    this.closed = true;
    this.listeners.clear();
    FakeEventSource.live.splice(index, 1);
  }
}

/** The smallest real owner of the room stream: one effect, one subscription. */
function RoomStreamHarness({
  room,
  onEvent,
}: {
  room: string;
  onEvent: (event: Record<string, unknown>) => void;
}) {
  useEffect(() => subscribeRoomEvents(room, onEvent), [room, onEvent]);
  return null;
}

beforeEach(() => {
  FakeEventSource.created = [];
  FakeEventSource.live = [];
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(globalThis, "__phoenixFetch__");
});

describe("StrictMode subscription lifecycle", () => {
  it("keeps exactly one poll interval after StrictMode remounts NetworkWaitBubbles, and releases it on unmount", async () => {
    const reads: string[] = [];
    installFetchHook(async (path, init) => {
      const method = init?.method ?? "GET";
      if (path !== WAITS_PATH || method !== "GET") {
        throw new Error(`unexpected network read: ${method} ${path}`);
      }
      reads.push(path);
      return new Response(JSON.stringify(QUIET_TIMELINE), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    });

    const intervals = new Map<number, IntervalRecord>();
    let nextIntervalId = 1;
    const setIntervalSpy = vi
      .spyOn(window, "setInterval")
      .mockImplementation((handler, delay) => {
        const id = nextIntervalId++;
        intervals.set(id, { handler, delay });
        return id;
      });
    const clearIntervalSpy = vi
      .spyOn(window, "clearInterval")
      .mockImplementation((id) => {
        if (id === undefined || !intervals.delete(id)) {
          throw new Error(
            `clearInterval(${String(id)}) does not match a live interval`,
          );
        }
      });

    const view = render(
      <StrictMode>
        <NetworkWaitBubbles threadId={THREAD_ID} />
      </StrictMode>,
    );
    // Let the stubbed reads settle inside act; the interval stub never fires.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    // StrictMode ran the effect twice: two interval setups, one matching clear.
    expect(setIntervalSpy).toHaveBeenCalledTimes(2);
    expect(clearIntervalSpy).toHaveBeenCalledTimes(1);
    // The interval is the resource: exactly one may stay live.
    expect(intervals.size).toBe(1);
    const [liveInterval] = [...intervals.values()];
    expect(liveInterval?.delay).toBe(POLL_MS);
    // The reads are the same real path, never a stray endpoint.
    expect(reads.length).toBeGreaterThan(0);
    expect(reads.every((path) => path === WAITS_PATH)).toBe(true);

    view.unmount();
    expect(intervals.size).toBe(0);
  });

  it("keeps one online/offline listener per event after StrictMode remounts ActivityStatus, and removes the same handlers on unmount", () => {
    const add = vi.spyOn(window, "addEventListener");
    const remove = vi.spyOn(window, "removeEventListener");

    const view = render(
      <StrictMode>
        <ActivityStatus
          actor="Scout"
          elapsedMs={0}
          state={{
            phase: "thinking",
            toolTotal: 0,
            toolRunning: 0,
            toolSettled: 0,
            hasThinking: true,
            hasContent: false,
          }}
        />
      </StrictMode>,
    );

    const callsFor = (
      spy: typeof add,
      type: "online" | "offline",
    ): ListenerCall[] =>
      spy.mock.calls.flatMap(([event, handler]) =>
        event === type ? [{ type: event, handler }] : [],
      );

    /** Added handlers minus removed ones, matched by function identity. */
    const activeHandlers = (
      type: "online" | "offline",
    ): Array<EventListenerOrEventListenerObject | null> => {
      const added = callsFor(add, type).map((call) => call.handler);
      const removed = callsFor(remove, type).map((call) => call.handler);
      for (const handler of removed) {
        if (!added.includes(handler)) {
          throw new Error(
            `removeEventListener("${type}") released a handler that was never added`,
          );
        }
      }
      return added.filter((handler) => !removed.includes(handler));
    };

    expect(activeHandlers("online")).toHaveLength(1);
    expect(activeHandlers("offline")).toHaveLength(1);
    // StrictMode ran the effect twice: two adds per event, one matching remove.
    expect(callsFor(add, "online")).toHaveLength(2);

    view.unmount();
    expect(activeHandlers("online")).toHaveLength(0);
    expect(activeHandlers("offline")).toHaveLength(0);
  });

  it("keeps exactly one room SSE stream after StrictMode remounts its owner, and closes it on unmount", () => {
    vi.stubGlobal("EventSource", FakeEventSource);
    const received: Array<Record<string, unknown>> = [];
    const onEvent = (event: Record<string, unknown>) => received.push(event);

    const view = render(
      <StrictMode>
        <RoomStreamHarness room={ROOM} onEvent={onEvent} />
      </StrictMode>,
    );

    // StrictMode opened two streams and closed the first one: one live read.
    expect(FakeEventSource.created).toHaveLength(2);
    expect(FakeEventSource.live).toHaveLength(1);
    const stream = FakeEventSource.live[0];
    if (!stream) throw new Error("expected one live SSE stream");
    expect(stream.url).toBe(ROOM_STREAM_URL);
    for (const type of ROOM_EVENT_TYPES) {
      expect(stream.listeners.get(type)?.size).toBe(1);
    }

    // The live stream is the one wired to the caller's handler.
    stream.emit("room_event", { type: "message", content: "hello" });
    expect(received).toEqual([{ type: "message", content: "hello" }]);

    view.unmount();
    expect(FakeEventSource.live).toHaveLength(0);
    expect(FakeEventSource.created.every((source) => source.closed)).toBe(true);
  });
});
