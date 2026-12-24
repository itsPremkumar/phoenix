// messages-room-sse.test.tsx - MSG-4 regression: the open room's SSE stream.
//
// A live room event re-reads the room (`openRoom`) so the transcript reflects a
// message the moment it lands. That re-read must not feed back into the
// subscription:
//   - `openRoom` keeps the SAME `sel` object for the room already on screen
//     (a fresh object tears down the `[sel]` effect and resubscribes), and
//   - the subscription's first open is not treated as a reconnect (the
//     reconnect refetch is what re-reads the room on every open).
// With either guard gone, one message re-opens the room, replaces `sel`,
// resubscribes, and re-issues the room reads - forever.
//
// The real `useMessagesWorkspace` is mounted with only the transport edges
// stubbed: the HTTP seam the app installs for its relay and the `EventSource`
// class. The workspace's own hooks, the room subscription and its URL are real.
//
// bunx vitest run tests/render/messages-room-sse.test.tsx

import { act, render, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useMessagesWorkspace } from "@/components/messages/useMessagesWorkspace";

const ROOM = "ops";
const ROOM_STREAM_URL = `/api/groups/${ROOM}/stream`;

/**
 * The room stream, enforcing its lifecycle: the one expected URL, no listener
 * on a closed stream, and no double close. `live` is the resource the test
 * asserts on.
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
    if (url !== ROOM_STREAM_URL) throw new Error(`unexpected SSE url: ${url}`);
    this.url = url;
    FakeEventSource.created.push(this);
    FakeEventSource.live.push(this);
  }

  addEventListener(type: string, listener: EventListener): void {
    if (this.closed) throw new Error(`listener for "${type}" added to a closed SSE stream`);
    const listeners = this.listeners.get(type) ?? new Set<EventListener>();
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

  open(): void {
    this.onopen?.();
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

/** Every read the workspace issued, in order, through the app's fetch seam. */
const READS: string[] = [];

/**
 * Install the transport hook `api-client` resolves per request, answering
 * every read with the one room and empty collections. Only the socket is
 * replaced: the workspace, its hooks and their URL building stay real.
 */
function installFetchHook(): void {
  const envelope = {
    rooms: [{ name: ROOM, members: [], status: "active" }],
    data: [],
    messages: [],
    members: [],
    templates: [],
    projects: [],
    companies: [],
    polls: [],
    threads: [],
    bots: [],
    roster: [],
    direct: [],
    effective: [],
    crumbs: [],
    typing: [],
    room: { name: ROOM, members: [], status: "active", messages: [] },
  };
  (globalThis as { __phoenixFetch__?: unknown }).__phoenixFetch__ = async (
    path: string,
    init?: RequestInit,
  ) => {
    READS.push(`${init?.method ?? "GET"} ${path}`);
    return new Response(JSON.stringify(envelope), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  };
}

function Workspace() {
  useMessagesWorkspace({ threadId: null, botNames: [] });
  return null;
}

/** Let effects' async reads settle inside act. */
async function flush(): Promise<void> {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
}

/** Reads of the open room itself - the re-read one message must issue once. */
const roomReads = (): number => READS.filter((read) => read === `GET /groups/${ROOM}`).length;

describe("the open room's SSE subscription", () => {
  it("room_sse_does_not_resubscribe_after_a_message", async () => {
    vi.stubGlobal("EventSource", FakeEventSource);
    FakeEventSource.created = [];
    FakeEventSource.live = [];
    READS.length = 0;
    installFetchHook();

    const view = render(<Workspace />);
    await waitFor(() => expect(FakeEventSource.live).toHaveLength(1), { timeout: 3000 });
    await flush();

    const stream = FakeEventSource.live[0];
    if (!stream) throw new Error("expected one live SSE stream");

    const createdBefore = FakeEventSource.created.length;
    const readsBeforeOpen = roomReads();

    // The subscription's first open is not a reconnect: the room was already
    // read when it was opened, so nothing may be re-read here.
    act(() => stream.open());
    await flush();
    expect(roomReads() - readsBeforeOpen).toBe(0);

    // One message: exactly one room re-read, on the SAME subscription.
    act(() =>
      stream.emit("room_event", { type: "message", room_id: "grp_ops", data: { id: "m1" } }),
    );
    await waitFor(() => expect(roomReads() - readsBeforeOpen).toBe(1));
    await flush();

    expect(FakeEventSource.created).toHaveLength(createdBefore);
    expect(FakeEventSource.live).toHaveLength(1);
    // No second cycle: the re-read did not re-enter the subscription.
    expect(roomReads() - readsBeforeOpen).toBe(1);

    view.unmount();
    expect(FakeEventSource.live).toHaveLength(0);
  });
});
