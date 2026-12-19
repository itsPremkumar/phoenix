import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { createFrameBatcher } = await import(moduleUrl("frame-batch"));

/** A scheduler the test drives by hand, recording every requested frame. */
function manualScheduler() {
  const frames = [];
  return {
    schedule: (callback) => frames.push(callback),
    get pending() {
      return frames.length;
    },
    runNext() {
      const next = frames.shift();
      if (next) next();
    },
  };
}

test("many pushes deliver in one flush, in order", () => {
  const flushes = [];
  const scheduler = manualScheduler();
  const batcher = createFrameBatcher((items) => flushes.push(items), scheduler.schedule);

  batcher.push(1);
  batcher.push(2);
  batcher.push(3);

  assert.equal(scheduler.pending, 1, "at most one frame is scheduled");
  assert.deepEqual(flushes, [], "nothing is delivered before the frame runs");
  scheduler.runNext();
  assert.deepEqual(flushes, [[1, 2, 3]]);
});

test("a push after a flush schedules the next frame", () => {
  const flushes = [];
  const scheduler = manualScheduler();
  const batcher = createFrameBatcher((items) => flushes.push(items), scheduler.schedule);

  batcher.push("a");
  scheduler.runNext();
  batcher.push("b");
  assert.equal(scheduler.pending, 1, "the second batch gets its own frame");
  scheduler.runNext();

  assert.deepEqual(flushes, [["a"], ["b"]]);
});

test("flushNow delivers buffered items immediately and the pending frame cannot flush twice", () => {
  const flushes = [];
  const scheduler = manualScheduler();
  const batcher = createFrameBatcher((items) => flushes.push(items), scheduler.schedule);

  batcher.push("a");
  batcher.push("b");
  batcher.flushNow();
  assert.deepEqual(flushes, [["a", "b"]], "flushNow is synchronous");

  scheduler.runNext();
  assert.deepEqual(flushes, [["a", "b"]], "the invalidated frame must not deliver again");
});

test("cancel drops buffered items and the pending frame", () => {
  const flushes = [];
  const scheduler = manualScheduler();
  const batcher = createFrameBatcher((items) => flushes.push(items), scheduler.schedule);

  batcher.push("a");
  batcher.cancel();
  scheduler.runNext();
  assert.deepEqual(flushes, [], "cancelled items are gone, not deferred");

  batcher.push("b");
  assert.equal(scheduler.pending, 1, "a later push schedules a fresh frame");
  scheduler.runNext();
  assert.deepEqual(flushes, [["b"]]);
});

test("flushNow with nothing buffered does not call flush", () => {
  const flushes = [];
  const scheduler = manualScheduler();
  const batcher = createFrameBatcher((items) => flushes.push(items), scheduler.schedule);

  batcher.flushNow();
  assert.deepEqual(flushes, []);
});

test("an item pushed from inside a flush lands in the next frame", () => {
  const flushes = [];
  const scheduler = manualScheduler();
  const batcher = createFrameBatcher((items) => {
    flushes.push(items);
    if (items.includes(1)) batcher.push(2);
  }, scheduler.schedule);

  batcher.push(1);
  scheduler.runNext();
  assert.deepEqual(flushes, [[1]]);
  assert.equal(scheduler.pending, 1, "re-entrant work is not folded into the running flush");
  scheduler.runNext();
  assert.deepEqual(flushes, [[1], [2]]);
});

test("the default scheduler falls back to a macrotask when requestAnimationFrame is absent", async () => {
  // node has no frame clock (engines pin node 24), so the fallback must still
  // deliver without a browser.
  const flushes = [];
  const batcher = createFrameBatcher((items) => flushes.push(items));

  batcher.push("x");
  assert.deepEqual(flushes, [], "delivery is asynchronous");
  await new Promise((resolve) => setTimeout(resolve, 5));
  assert.deepEqual(flushes, [["x"]]);
});
