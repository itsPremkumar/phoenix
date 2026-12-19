// visibility.test.mjs - the shared pause-on-hidden interval.
//
// The TeamOps pattern, extracted into `lib/visibility.ts`: a poll keeps its
// cadence while the window is visible, stops while it is hidden (nothing can
// see its result), and catches up immediately when the window is shown again.
// A pause without that catch-up would be a stale-data bug, so both halves are
// driven here with fake timers.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { followVisibility } = await import(moduleUrl("visibility"));

/**
 * A minimal `document`: the hidden flag plus the exact listener registry, so a
 * removal with a different reference would leave the listener behind and show
 * up in `listenerCount`.
 */
function fakeVisibilityHost() {
  const listeners = new Set();
  return {
    hidden: false,
    addEventListener(type, listener) {
      assert.equal(type, "visibilitychange");
      listeners.add(listener);
    },
    removeEventListener(type, listener) {
      assert.equal(type, "visibilitychange");
      listeners.delete(listener);
    },
    emit() {
      for (const listener of [...listeners]) listener();
    },
    listenerCount() {
      return listeners.size;
    },
  };
}

test("the poll runs while visible, none while hidden, and once immediately on show", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost();
  let refreshes = 0;
  const start = () => globalThis.setInterval(() => { refreshes += 1; }, 3_000);
  const stop = followVisibility(start, () => { refreshes += 1; }, host, globalThis);

  // Visible: exactly one refresh per 3 s period.
  assert.equal(refreshes, 0);
  t.mock.timers.tick(2_999);
  assert.equal(refreshes, 0);
  t.mock.timers.tick(1);
  assert.equal(refreshes, 1);
  t.mock.timers.tick(3_000);
  assert.equal(refreshes, 2);

  // Hidden: the interval is cleared, so nine silent seconds add nothing.
  host.hidden = true;
  host.emit();
  t.mock.timers.tick(9_000);
  assert.equal(refreshes, 2);

  // Shown again: one immediate catch-up, then the 3 s cadence resumes.
  host.hidden = false;
  host.emit();
  assert.equal(refreshes, 3);
  t.mock.timers.tick(3_000);
  assert.equal(refreshes, 4);

  // Teardown clears the live interval and removes the same listener: a later
  // hide/show pair and another period must change nothing.
  stop();
  assert.equal(host.listenerCount(), 0);
  host.hidden = true;
  host.emit();
  host.hidden = false;
  host.emit();
  t.mock.timers.tick(9_000);
  assert.equal(refreshes, 4);
});

test("a window hidden at mount starts no poll until it is shown", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost();
  host.hidden = true;
  let refreshes = 0;
  const start = () => globalThis.setInterval(() => { refreshes += 1; }, 3_000);
  const stop = followVisibility(start, () => { refreshes += 1; }, host, globalThis);

  t.mock.timers.tick(9_000);
  assert.equal(refreshes, 0, "a hidden window must never poll");

  host.hidden = false;
  host.emit();
  assert.equal(refreshes, 1);
  t.mock.timers.tick(3_000);
  assert.equal(refreshes, 2);
  stop();
});

test("a poll released by its own catch-up is not restarted", (t) => {
  // The catch-up read can unmount its own view (e.g. a thread that turned out
  // to be gone). Restarting the interval after that would leave a timer with
  // no owner, so the release during `onShow` wins.
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost();
  host.hidden = true;
  let refreshes = 0;
  let stop = () => {};
  stop = followVisibility(
    () => globalThis.setInterval(() => { refreshes += 1; }, 3_000),
    () => {
      refreshes += 1;
      stop();
    },
    host,
    globalThis,
  );

  host.hidden = false;
  host.emit();
  assert.equal(refreshes, 1);
  assert.equal(host.listenerCount(), 0);
  t.mock.timers.tick(9_000);
  assert.equal(refreshes, 1, "a released poll must not come back after its catch-up");
});
