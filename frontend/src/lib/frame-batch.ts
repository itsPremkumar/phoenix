/**
 * Coalesce high-frequency work into at most one scheduled flush.
 *
 * A stream can deliver events far faster than a display can show them: a fast
 * model emits dozens of updates per second while one animation frame lasts
 * ~16ms. Applying every event immediately therefore buys renders nobody can
 * see. This helper keeps every item - order and final state are unchanged -
 * and merely groups their application into one callback per frame, where
 * React can commit them together.
 *
 * Pure logic with no React import, so it is testable in node and usable
 * anywhere a per-frame batch is wanted.
 */
export type FrameBatcher<T> = {
  /** Buffer one item, scheduling a flush unless one is already pending. */
  push(item: T): void;
  /** Apply everything buffered now and invalidate the pending scheduled flush. */
  flushNow(): void;
  /** Drop everything buffered and invalidate the pending scheduled flush. */
  cancel(): void;
};

type FrameScheduler = (callback: () => void) => void;

/**
 * Default scheduler: the browser's frame clock, or a macrotask where
 * `requestAnimationFrame` does not exist (node, tests). `setTimeout(0)` still
 * batches every push made in the same turn, which is the property the node
 * tests rely on.
 */
const scheduleFrame: FrameScheduler = (callback) => {
  if (typeof requestAnimationFrame === "function") {
    requestAnimationFrame(() => callback());
    return;
  }
  setTimeout(callback, 0);
};

export function createFrameBatcher<T>(
  flush: (items: T[]) => void,
  schedule: FrameScheduler = scheduleFrame,
): FrameBatcher<T> {
  let buffer: T[] = [];
  let pending = false;
  // Identity of the scheduled flush. `flushNow`/`cancel` bump it, so a frame
  // that was already queued can never deliver items twice or after a cancel.
  let generation = 0;
  const run = (scheduledFor: number) => {
    if (!pending || scheduledFor !== generation) return;
    pending = false;
    if (buffer.length === 0) return;
    const items = buffer;
    buffer = [];
    flush(items);
  };
  return {
    push(item) {
      buffer.push(item);
      if (pending) return;
      pending = true;
      const scheduledFor = generation;
      schedule(() => run(scheduledFor));
    },
    flushNow() {
      generation += 1;
      pending = false;
      if (buffer.length === 0) return;
      const items = buffer;
      buffer = [];
      flush(items);
    },
    cancel() {
      generation += 1;
      pending = false;
      buffer = [];
    },
  };
}
