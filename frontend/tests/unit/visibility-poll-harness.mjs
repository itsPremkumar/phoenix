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
function createPollFixture(t, { followVisibility, assert, intervalMs, initiallyHidden = false }) {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost(assert);
  host.hidden = initiallyHidden;
  const state = { refreshes: 0 };
  const start = () =>
    globalThis.setInterval(() => {
      state.refreshes += 1;
    }, intervalMs);
  const stop = followVisibility(
    start,
    () => {
      state.refreshes += 1;
    },
    host,
    globalThis,
  );
  return {
    host,
    stop,
    get refreshes() {
      return state.refreshes;
    },
  };
}

export function assertPollPausesAndCatchesUp(t, { followVisibility, assert, intervalMs = 3_000 }) {
  const fixture = createPollFixture(t, { followVisibility, assert, intervalMs });
  const { host, stop } = fixture;

  // Visible: exactly one refresh per interval period.
  assert.equal(fixture.refreshes, 0);
  t.mock.timers.tick(intervalMs - 1);
  assert.equal(fixture.refreshes, 0);
  t.mock.timers.tick(1);
  assert.equal(fixture.refreshes, 1);
  t.mock.timers.tick(intervalMs);
  assert.equal(fixture.refreshes, 2);

  // Hidden: the interval is cleared, so nine silent seconds add nothing.
  host.hidden = true;
  host.emit();
  t.mock.timers.tick(intervalMs * 3);
  assert.equal(fixture.refreshes, 2);

  // Shown again: one immediate catch-up, then the 3 s cadence resumes.
  host.hidden = false;
  host.emit();
  assert.equal(fixture.refreshes, 3);
  t.mock.timers.tick(intervalMs);
  assert.equal(fixture.refreshes, 4);

  // Teardown clears the live interval and removes the same listener: a later
  // hide/show pair and another period must change nothing.
  stop();
  assert.equal(host.listenerCount(), 0);
  host.hidden = true;
  host.emit();
  host.hidden = false;
  host.emit();
  t.mock.timers.tick(intervalMs * 3);
  assert.equal(fixture.refreshes, 4);
}

/** A host hidden at mount must not poll until it becomes visible. */
export function assertNoPollWhileHiddenAtMount(
  t,
  { followVisibility, assert, hiddenLabel, intervalMs = 3_000 },
) {
  const fixture = createPollFixture(t, {
    followVisibility,
    assert,
    intervalMs,
    initiallyHidden: true,
  });
  const { host, stop } = fixture;

  t.mock.timers.tick(intervalMs * 3);
  assert.equal(fixture.refreshes, 0, hiddenLabel);

  host.hidden = false;
  host.emit();
  assert.equal(fixture.refreshes, 1);
  t.mock.timers.tick(intervalMs);
  assert.equal(fixture.refreshes, 2);
  stop();
}
