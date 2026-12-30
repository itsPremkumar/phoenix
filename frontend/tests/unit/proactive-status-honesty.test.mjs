// proactive-status-honesty.test.mjs - the proactive engine panel reports what
// the server measured, and only that.
//
// TRU2-8 (S3): GET /plugins/phoenix.proactive.core/v1/status answered 579 ticks
// with suggestions_emitted: 0 / cards_batched: 0 / trust_changes: 0 while
// pending_cards: 6 (and /inbox listed those 6). The panel rendered "Cards
// Emitted 0" with no pending count and labelled trust_changes "Autonomous
// Acts"; the reader also hardcoded dropped_by_gate / deferred_by_gate /
// insights_stored to 0 even though the server never sends them.
//
// The wire shape is pinned from the Rust route (phoenix-proactive router
// get_status): { engine: EngineStatus, kill_switch_engaged, pending_cards }.

import assert from "node:assert/strict";
import test from "node:test";
import { createReadOnlyRouteHttpStub } from "../support/http-answer-harness.mjs";
import { createInlineTestModuleTools } from "../support/test-modules.mjs";
import { instantiateCommonJsFile } from "../support/transitive-import-stubs.mjs";

const { read } = createInlineTestModuleTools(import.meta.url);

// Load the real proactive.ts as CommonJS with only `./http` stubbed. An
// unmapped URL throws, so a read the test did not declare fails loudly.
function loadProactive(routes) {
  return instantiateCommonJsFile("../../src/lib/proactive.ts", import.meta.url, {
    "./http": createReadOnlyRouteHttpStub(routes),
  });
}

const STATUS_URL = "/plugins/phoenix.proactive.core/v1/status";

// The live shape from the finding: 579 ticks, nothing emitted, 6 cards waiting.
function wireStatus(overrides = {}) {
  return {
    engine: {
      running: true,
      total_ticks: 579,
      signals_processed: 12,
      suggestions_emitted: 0,
      cards_batched: 0,
      briefs_rendered: 0,
      anomalies_raised: 0,
      trust_changes: 0,
      attention_state: "available",
      dispatched: 0,
      dispatch_failures: 0,
      shadow_cards: 0,
      ...overrides,
    },
    kill_switch_engaged: false,
    pending_cards: 6,
  };
}

test("the status reader keeps the pending count beside the emitted count", async () => {
  const { fetchProactiveEngineStatus } = loadProactive({ [STATUS_URL]: wireStatus() });
  const status = await fetchProactiveEngineStatus();
  assert.equal(status.cards_emitted, 0);
  assert.equal(status.pending_cards, 6);
});

test("trust changes are reported as trust changes, not as autonomous acts", async () => {
  const { fetchProactiveEngineStatus } = loadProactive({
    [STATUS_URL]: wireStatus({ trust_changes: 4 }),
  });
  const status = await fetchProactiveEngineStatus();
  assert.equal(status.trust_changes, 4);
});

test("the reader does not invent counters the server never sends", async () => {
  const { fetchProactiveEngineStatus } = loadProactive({ [STATUS_URL]: wireStatus() });
  const status = await fetchProactiveEngineStatus();
  for (const invented of [
    "autonomous_actions",
    "dropped_by_gate",
    "deferred_by_gate",
    "insights_stored",
  ]) {
    assert.ok(!(invented in status), `normalizeStatus must not invent ${invented}`);
  }
});

test("a reported zero survives as a measurement", async () => {
  const { fetchProactiveEngineStatus } = loadProactive({ [STATUS_URL]: wireStatus() });
  const status = await fetchProactiveEngineStatus();
  assert.equal(status.cards_emitted, 0);
  assert.equal(status.trust_changes, 0);
});

test("an answer without an engine is null, never a zeroed engine", async () => {
  const { fetchProactiveEngineStatus } = loadProactive({ [STATUS_URL]: {} });
  assert.equal(await fetchProactiveEngineStatus(), null);
});

test("proactive.ts no longer names counters the server never sends", () => {
  const src = read("../../src/lib/proactive.ts");
  assert.doesNotMatch(src, /dropped_by_gate|deferred_by_gate|insights_stored|autonomous_actions/);
});

test("the engine panel labels the counters the server actually sends", () => {
  const src = read("../../src/components/sections/ProactiveSection.tsx");
  assert.match(src, /label="Cards Emitted"/);
  assert.match(src, /label="Cards Pending" value=\{String\(engineStatus\.pending_cards\)\}/);
  assert.match(src, /label="Trust Changes" value=\{String\(engineStatus\.trust_changes\)\}/);
  assert.doesNotMatch(src, /Autonomous Acts/);
});
