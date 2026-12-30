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
import {
  assertNoPollWhileHiddenAtMount,
  assertPollPausesAndCatchesUp,
  fakeVisibilityHost,
} from "./visibility-poll-harness.mjs";

const { followVisibility } = await import(moduleUrl("visibility"));

test("the poll runs while visible, none while hidden, and once immediately on show", (t) => {
  assertPollPausesAndCatchesUp(t, { followVisibility, assert });
});

test("a window hidden at mount starts no poll until it is shown", (t) => {
  assertNoPollWhileHiddenAtMount(t, {
    followVisibility,
    assert,
    hiddenLabel: "a hidden window must never poll",
  });
});

test("a poll released by its own catch-up is not restarted", (t) => {
  // The catch-up read can unmount its own view (e.g. a thread that turned out
  // to be gone). Restarting the interval after that would leave a timer with
  // no owner, so the release during `onShow` wins.
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost(assert);
  host.hidden = true;
  let refreshes = 0;
  let stop = () => {};
  stop = followVisibility(
    () =>
      globalThis.setInterval(() => {
        refreshes += 1;
      }, 3_000),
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
