// visible-poll.test.mjs - every poll that follows the shared visibility helper.
//
// Two kinds of evidence, the same split the Team Ops poll uses:
//   1. The real `lib/visibility.ts` helper driven with mock timers: the cadence
//      while visible, nothing while hidden, one immediate catch-up on show, no
//      interval for a tab hidden at mount, teardown, and the StrictMode replay
//      (setup -> cleanup -> setup) leaving one of each.
//   2. One source pin per converted site: the site calls followVisibility and
//      its documented cadence lives inside that call, so a later edit cannot
//      silently turn it back into a bare interval.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const { followVisibility, pollWhileVisible } = await import(moduleUrl("visibility"));

/**
 * A minimal `document` for the visibility-aware poller: the hidden flag plus
 * the exact listener registry, so a removal with a different reference would
 * leave the listener behind and show up in `listenerCount`.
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

test("polls every period while visible, none while hidden, once immediately on show", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost();
  let ticks = 0;
  const stop = followVisibility(
    () => globalThis.setInterval(() => { ticks += 1; }, 1_000),
    () => { ticks += 1; },
    host,
    globalThis,
  );

  assert.equal(ticks, 0);
  t.mock.timers.tick(999);
  assert.equal(ticks, 0);
  t.mock.timers.tick(1);
  assert.equal(ticks, 1);
  t.mock.timers.tick(1_000);
  assert.equal(ticks, 2);

  // Hidden: the interval is cleared, so ten silent seconds add nothing.
  host.hidden = true;
  host.emit();
  t.mock.timers.tick(10_000);
  assert.equal(ticks, 2);

  // Shown again: one immediate catch-up, then the cadence resumes.
  host.hidden = false;
  host.emit();
  assert.equal(ticks, 3);
  t.mock.timers.tick(1_000);
  assert.equal(ticks, 4);

  // Teardown clears the live interval and removes the same listener.
  stop();
  assert.equal(host.listenerCount(), 0);
  host.hidden = true;
  host.emit();
  host.hidden = false;
  host.emit();
  t.mock.timers.tick(5_000);
  assert.equal(ticks, 4);
});

test("a tab hidden at mount starts no interval until it is shown", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost();
  host.hidden = true;
  let ticks = 0;
  const stop = followVisibility(
    () => globalThis.setInterval(() => { ticks += 1; }, 1_000),
    () => { ticks += 1; },
    host,
    globalThis,
  );

  t.mock.timers.tick(5_000);
  assert.equal(ticks, 0, "a hidden tab must never poll");

  host.hidden = false;
  host.emit();
  assert.equal(ticks, 1);
  t.mock.timers.tick(1_000);
  assert.equal(ticks, 2);
  stop();
});

test("a StrictMode replay leaves exactly one interval and one listener", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost();
  let ticks = 0;
  const start = () => globalThis.setInterval(() => { ticks += 1; }, 1_000);

  const stopFirst = followVisibility(start, () => {}, host, globalThis);
  stopFirst();
  const stopSecond = followVisibility(start, () => {}, host, globalThis);

  assert.equal(host.listenerCount(), 1);
  t.mock.timers.tick(1_000);
  assert.equal(ticks, 1);
  stopSecond();
  assert.equal(host.listenerCount(), 0);
});

test("pollWhileVisible performs its initial read and preserves hidden catch-up semantics", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const host = fakeVisibilityHost();
  let reads = 0;
  let refreshes = 0;
  const stop = pollWhileVisible(
    () => { reads += 1; },
    () => { refreshes += 1; },
    1_000,
    host,
    globalThis,
  );

  assert.equal(reads, 1);
  t.mock.timers.tick(1_000);
  assert.equal(refreshes, 1);
  host.hidden = true;
  host.emit();
  t.mock.timers.tick(5_000);
  assert.equal(refreshes, 1);
  host.hidden = false;
  host.emit();
  assert.equal(refreshes, 2);
  stop();
  assert.equal(host.listenerCount(), 0);
});

/* ── Every converted site ──────────────────────────────────────────────── */

/**
 * The site, its cadence tokens, and how many followVisibility polls it holds.
 * The cadences are the exact literals/constants the site passes today, so the
 * pin fails if a poll is removed OR re-cadenced without updating this table.
 */
const SITES = [
  { file: "src/components/sections/ApexSection.tsx", cadences: ["30_000"], polls: 1 },
  { file: "src/components/sections/BotOpsSection.tsx", cadences: ["15_000"], polls: 1 },
  { file: "src/components/sections/DelegatedWorkPanel.tsx", cadences: ["5000"], polls: 1 },
  { file: "src/components/sections/ExternalAlphaSection.tsx", cadences: ["10000"], polls: 1, immediatePolls: 1 },
  { file: "src/components/sections/KanbanSection.tsx", cadences: ["12000"], polls: 1 },
  { file: "src/components/sections/MemorySection.tsx", cadences: ["5000"], polls: 1 },
  { file: "src/components/sections/PeerNetworkSection.tsx", cadences: ["7000"], polls: 0, immediatePolls: 1 },
  { file: "src/components/sections/ProactiveSection.tsx", cadences: ["30_000"], polls: 1 },
  { file: "src/components/sections/ProjectsSection.tsx", cadences: ["PROJECT_REFRESH_MS"], polls: 1 },
  { file: "src/components/sections/ReliabilitySection.tsx", cadences: ["POLL_MS"], polls: 1 },
  { file: "src/components/sections/SystemMonitorSection.tsx", cadences: ["5000"], polls: 1 },
  { file: "src/components/sections/SystemSection.tsx", cadences: ["15000"], polls: 1 },
  { file: "src/components/sections/TeamOpsSection.tsx", cadences: ["3_000"], polls: 1 },
  { file: "src/components/shell/NotificationsBell.tsx", cadences: ["POLL_MS", "TOAST_MS"], polls: 2 },
  { file: "src/components/bots/BotDetailView.tsx", cadences: ["10_000"], polls: 1 },
  { file: "src/components/messages/use-room-activity.ts", cadences: ["10000"], polls: 1 },
  { file: "src/components/messages/use-room-list.ts", cadences: ["10000"], polls: 1 },
  { file: "src/components/SwarmRunBoard.tsx", cadences: ["3_000"], polls: 1 },
  { file: "src/components/ThreadBatchRunBoard.tsx", cadences: ["3_000"], polls: 1 },
  { file: "src/components/WorkspaceVitals.tsx", cadences: ["10000"], polls: 1 },
  { file: "src/components/ConversationGoalPanel.tsx", cadences: ["60_000"], polls: 1 },
  { file: "src/components/workspace/CompanyWorkspacePanel.tsx", cadences: ["15_000"], polls: 1 },
];

/** The call's own arguments: start() then the catch-up callback. */
const pollRegion = (source, poll) => source.slice(poll.index, poll.index + 400);

for (const site of SITES) {
  test(`${site.file} runs its ${site.cadences.join(" + ")} poll(s) through the visibility helpers`, () => {
    const source = read(`../../${site.file}`);
    const polls = [...source.matchAll(/followVisibility\(/g)];
    const immediatePolls = [...source.matchAll(/pollWhileVisible\(/g)];
    assert.equal(
      polls.length,
      site.polls,
      `${site.file} must start exactly ${site.polls} visibility-aware poll(s)`,
    );
    assert.equal(
      immediatePolls.length,
      site.immediatePolls ?? 0,
      `${site.file} must start exactly ${site.immediatePolls ?? 0} immediate visibility-aware poll(s)`,
    );
    for (const poll of [...polls, ...immediatePolls]) {
      const region = pollRegion(source, poll);
      assert.match(region, /setInterval\(|pollWhileVisible\(/, "the poll must own an interval");
      assert.ok(
        site.cadences.some((cadence) => region.includes(cadence)),
        `one of ${site.cadences.join(", ")} must live inside a visibility helper, not beside it`,
      );
    }
    // Every declared cadence is still spent by a poll, so dropping one (or
    // renaming a constant) fails even when another poll remains.
    for (const cadence of site.cadences) {
      assert.ok(
        [...polls, ...immediatePolls].some((poll) => pollRegion(source, poll).includes(cadence)),
        `${site.file}: the ${cadence} cadence must live inside a visibility-helper call`,
      );
    }
  });
}

/**
 * The milliseconds a pinned cadence token stands for, from the site's own
 * source: a numeric literal is read directly, a named constant is read from
 * its declaration in the same file - never re-typed here, so a re-cadence
 * fails this table instead of drifting from it.
 */
function cadenceMs(file, token) {
  const literal = Number(token.replaceAll("_", ""));
  if (Number.isFinite(literal)) return literal;
  const declared = read(`../../${file}`).match(new RegExp(`const ${token} = ([\\d_]+)`));
  assert.ok(declared, `${file}: ${token} must be declared as a numeric constant in the file`);
  return Number(declared[1].replaceAll("_", ""));
}

for (const site of SITES) {
  for (const cadence of site.cadences) {
    const period = cadenceMs(site.file, cadence);
    test(`${site.file}: the ${cadence} (${period} ms) poll keeps its cadence, sleeps hidden, catches up on show`, (t) => {
      t.mock.timers.enable({ apis: ["setInterval"] });
      const host = fakeVisibilityHost();
      let ticks = 0;
      let catchUps = 0;
      const stop = followVisibility(
        () => globalThis.setInterval(() => { ticks += 1; }, period),
        () => { catchUps += 1; },
        host,
        globalThis,
      );

      t.mock.timers.tick(period - 1);
      assert.equal(ticks, 0, "the interval must not fire before its period");
      t.mock.timers.tick(1);
      assert.equal(ticks, 1);
      t.mock.timers.tick(period);
      assert.equal(ticks, 2, "the cadence repeats while visible");

      host.hidden = true;
      host.emit();
      t.mock.timers.tick(period * 3);
      assert.equal(ticks, 2, "a hidden window must never tick");
      assert.equal(catchUps, 0, "hiding performs no catch-up");

      host.hidden = false;
      host.emit();
      assert.equal(catchUps, 1, "showing the window runs exactly one catch-up");
      t.mock.timers.tick(period);
      assert.equal(ticks, 3, "the cadence resumes after the catch-up");

      stop();
      assert.equal(host.listenerCount(), 0, "teardown removes the same listener it added");
    });
  }
}

/**
 * Files whose old "skip this tick while hidden" check was replaced by the
 * pause. KanbanSection is absent on purpose: its one-shot throttled reload
 * after a stream event still checks visibility before spending a read.
 */
const NO_RAW_VISIBILITY_SKIP = [
  "src/components/sections/ApexSection.tsx",
  "src/components/sections/BotOpsSection.tsx",
  "src/components/sections/DelegatedWorkPanel.tsx",
  "src/components/sections/ExternalAlphaSection.tsx",
  "src/components/sections/MemorySection.tsx",
  "src/components/sections/PeerNetworkSection.tsx",
  "src/components/sections/ProactiveSection.tsx",
  "src/components/sections/ReliabilitySection.tsx",
  "src/components/sections/SystemMonitorSection.tsx",
  "src/components/sections/SystemSection.tsx",
  "src/components/sections/TeamOpsSection.tsx",
  "src/components/shell/NotificationsBell.tsx",
  "src/components/bots/BotDetailView.tsx",
  "src/components/WorkspaceVitals.tsx",
  "src/components/workspace/CompanyWorkspacePanel.tsx",
];
// useMessagesWorkspace is absent on purpose: its pageVisible state still
// gates the read receipt, so it keeps reading document.visibilityState - the
// two polls themselves are pinned above.

test("no converted poll still skips ticks on document.hidden", () => {
  for (const file of NO_RAW_VISIBILITY_SKIP) {
    assert.doesNotMatch(
      read(`../../${file}`),
      /document\.(hidden|visibilityState)/,
      `${file}: the visibility check belongs to followVisibility now`,
    );
  }
});
