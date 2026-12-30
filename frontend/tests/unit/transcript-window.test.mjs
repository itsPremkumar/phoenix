// transcript-window.test.mjs - the visible-window decisions for the chat
// transcript.
//
// The transcript used to render every message of the thread. The window keeps
// the DOM bounded while never removing content the operator is reading,
// always rendering the current search hit, and honoring "Show earlier".
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const {
  CHUNK,
  INITIAL,
  earlierLabel,
  ensureIndexVisible,
  initialStart,
  nextWindowState,
  revealEarlier,
} = await import(moduleUrl("transcript-window"));

const fresh = (threadId, total = 0) =>
  nextWindowState(
    { threadId: null, start: 0, pinned: false },
    { threadId, total, hitIndex: null, scrolledUp: false },
  );

test("a thread opens on its most recent messages", () => {
  assert.equal(INITIAL, 60);
  assert.equal(CHUNK, 40);
  assert.equal(initialStart(10), 0);
  assert.equal(initialStart(200), 140);
  assert.deepEqual(fresh("t1", 200), { threadId: "t1", start: 140, pinned: false });
});

test("appends keep the window bounded, but never while the operator reads history", () => {
  const atBottom = nextWindowState(fresh("t1", 200), {
    threadId: "t1",
    total: 201,
    hitIndex: null,
    scrolledUp: false,
  });
  assert.equal(atBottom.start, 141, "one new message hides one old one at the bottom");
  const reading = nextWindowState(fresh("t1", 200), {
    threadId: "t1",
    total: 201,
    hitIndex: null,
    scrolledUp: true,
  });
  assert.equal(reading.start, 140, "scrolled up: nothing is removed above the viewport");
});

test("a search hit outside the window is always rendered", () => {
  const hit = nextWindowState(fresh("t1", 200), {
    threadId: "t1",
    total: 200,
    hitIndex: 12,
    scrolledUp: true,
  });
  assert.equal(hit.start, 12, "even while scrolled up, the hit must exist to scroll to");
  assert.equal(ensureIndexVisible(140, 12, 200), 12);
  assert.equal(ensureIndexVisible(140, 150, 200), 140, "a visible hit changes nothing");
  assert.equal(ensureIndexVisible(140, null, 200), 140);
});

test("Show earlier reveals one chunk at a time and pins the window", () => {
  const revealed = nextWindowState(
    { threadId: "t1", start: 140, pinned: false },
    { threadId: "t1", total: 200, hitIndex: null, scrolledUp: false, reveal: true },
  );
  assert.deepEqual(revealed, { threadId: "t1", start: 100, pinned: true });
  const afterAppend = nextWindowState(revealed, {
    threadId: "t1",
    total: 201,
    hitIndex: null,
    scrolledUp: false,
  });
  assert.equal(afterAppend.start, 100, "pinned: an append does not undo the reveal");
  assert.equal(revealEarlier(30), 0, "clamped at the first message");
  assert.equal(revealEarlier(0), 0);
});

test("switching threads resets the window and the pin", () => {
  const pinned = { threadId: "t1", start: 5, pinned: true };
  const switched = nextWindowState(pinned, {
    threadId: "t2",
    total: 300,
    hitIndex: null,
    scrolledUp: false,
  });
  assert.deepEqual(switched, { threadId: "t2", start: 240, pinned: false });
});

test("a shrunk thread clamps the start", () => {
  const shrunk = nextWindowState(
    { threadId: "t1", start: 140, pinned: true },
    { threadId: "t1", total: 50, hitIndex: null, scrolledUp: false },
  );
  assert.equal(shrunk.start, 0);
});

test("the Show earlier label counts the messages it will reveal", () => {
  assert.equal(earlierLabel(0), null);
  assert.equal(earlierLabel(140), "Show 40 earlier messages");
  assert.equal(earlierLabel(17), "Show 17 earlier messages");
  assert.equal(earlierLabel(1), "Show 1 earlier message");
});
