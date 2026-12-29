export interface FakeEventSourceInstance {
  readonly url: string;
  readonly listeners: Map<string, Set<EventListener>>;
  closed: boolean;
  onopen: (() => void) | null;
  onerror: (() => void) | null;
  addEventListener(type: string, listener: EventListener): void;
  removeEventListener(type: string, listener: EventListener): void;
  emit(type: string, data: unknown): void;
  open(): void;
  close(): void;
}

export interface FakeEventSourceHarness {
  new (url: string): FakeEventSourceInstance;
  created: FakeEventSourceInstance[];
  live: FakeEventSourceInstance[];
  reset(): void;
}

export function createFakeEventSource(
  expectedUrl: string,
  options: { rejectDuplicateListeners?: boolean } = {},
): FakeEventSourceHarness {
  class FakeEventSource implements FakeEventSourceInstance {
    static created: FakeEventSourceInstance[] = [];
    static live: FakeEventSourceInstance[] = [];

    readonly url: string;
    readonly listeners = new Map<string, Set<EventListener>>();
    closed = false;
    onopen: (() => void) | null = null;
    onerror: (() => void) | null = null;

    constructor(url: string) {
      if (url !== expectedUrl) throw new Error(`unexpected SSE url: ${url}`);
      this.url = url;
      FakeEventSource.created.push(this);
      FakeEventSource.live.push(this);
    }

    addEventListener(type: string, listener: EventListener): void {
      if (this.closed) throw new Error(`listener for "${type}" added to a closed SSE stream`);
      const listeners = this.listeners.get(type) ?? new Set<EventListener>();
      if (options.rejectDuplicateListeners && listeners.has(listener)) {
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

    static reset(): void {
      FakeEventSource.created = [];
      FakeEventSource.live = [];
    }
  }

  return FakeEventSource;
}
