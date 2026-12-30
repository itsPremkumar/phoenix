/**
 * Shared scaffolding for `followVisibility` poll tests.
 *
 * The fake host is a minimal `document`: the hidden flag plus the exact
 * listener registry, so a removal with a different reference would leave the
 * listener behind and show up in `listenerCount`.
 */
export function fakeVisibilityHost(assert) {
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

/** Common cadence: run while visible, pause while hidden, catch up on show. */
export function assertPollPausesAndCatchesUp(t, { followVisibility, assert }) {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost(assert);
  let refreshes = 0;
  const start = () =>
    globalThis.setInterval(() => {
      refreshes += 1;
    }, 3_000);
  const stop = followVisibility(
    start,
    () => {
      refreshes += 1;
    },
    host,
    globalThis,
  );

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
}

/** A host hidden at mount must not poll until it becomes visible. */
export function assertNoPollWhileHiddenAtMount(t, { followVisibility, assert, hiddenLabel }) {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost(assert);
  host.hidden = true;
  let refreshes = 0;
  const start = () =>
    globalThis.setInterval(() => {
      refreshes += 1;
    }, 3_000);
  const stop = followVisibility(
    start,
    () => {
      refreshes += 1;
    },
    host,
    globalThis,
  );

  t.mock.timers.tick(9_000);
  assert.equal(refreshes, 0, hiddenLabel);

  host.hidden = false;
  host.emit();
  assert.equal(refreshes, 1);
  t.mock.timers.tick(3_000);
  assert.equal(refreshes, 2);
  stop();
}
