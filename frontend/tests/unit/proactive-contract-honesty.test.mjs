// proactive-contract-honesty.test.mjs - the proactive plugin client speaks the
// wire contract the Rust routes actually declare.
//
// Contract hunter round 4 (CTR4-1..5, CTR4-7): the client half of the
// `/plugins/phoenix.proactive.core/v1` API drifted from the Rust definitions in
// crates/plugins/proactive/phoenix-proactive. Every expectation below is
// derived from those sources, not from the client's own guesses:
//   - Signal/SignalKind and the required occurred_at: src/signal.rs
//   - AttentionState: src/attention.rs
//   - GET /trust: {levels, events} (router.rs get_trust, trust.rs)
//   - GET /insights: {insights, count}, rows {id, kind, subject, statement,
//     confidence, support} (router.rs get_insights)
//   - GET /inbox: SuggestionCard rows (router.rs list_inbox, inbox.rs)
//   - GET /config admission rows: AdmissionRule (policy.rs)

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const httpUrl = controllableHttpStubUrl();
const proactive = await import(moduleUrl("proactive", { stubs: { "./http": httpUrl } }));
const { setHttpHandler } = await import(httpUrl);

const BASE = "/plugins/phoenix.proactive.core/v1";
const SECTION = "../../src/components/sections/ProactiveSection.tsx";
const CLIENT = "../../src/lib/proactive.ts";
const SIGNAL_RS = "../../../crates/plugins/proactive/phoenix-proactive/src/signal.rs";
const ATTENTION_RS = "../../../crates/plugins/proactive/phoenix-proactive/src/attention.rs";

/** Install one answer for every request, recording what the client asked. */
function respond(answer) {
  const calls = [];
  setHttpHandler((path, method, payload) => {
    calls.push({ path, method, payload });
    return typeof answer === "function" ? answer(path, method, payload) : answer;
  });
  return calls;
}

/**
 * The wire names a Rust enum's `as_str` declares, read from its source so the
 * client vocabulary is pinned to the server's, not to a copy that can drift.
 */
function wireNames(relative, enumName) {
  const source = read(relative);
  const implStart = source.indexOf(`impl ${enumName} {`);
  assert.ok(implStart >= 0, `impl ${enumName} must exist in ${relative}`);
  const asStrStart = source.indexOf("pub fn as_str", implStart);
  const parseStart = source.indexOf("pub fn parse", asStrStart);
  assert.ok(asStrStart >= 0 && parseStart > asStrStart, `${enumName} must have as_str then parse`);
  return [...source.slice(asStrStart, parseStart).matchAll(/=> "([a-z0-9_]+)"/g)].map(
    (match) => match[1],
  );
}

const sorted = (values) => [...values].sort();

// ---------------------------------------------------------------------------
// CTR4-1: the Tick sends a real timestamp and only declared SignalKinds
// ---------------------------------------------------------------------------

test("the Tick signal carries occurred_at, which Signal requires", async () => {
  const calls = respond({ summary: { tick_id: 1 } });
  await proactive.triggerProactiveTick({
    kind: "anomaly_detected",
    severity: "urgent",
    summary: "CI keeps failing",
    detail: "three consecutive failures",
  });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].path, `${BASE}/tick`);
  assert.equal(calls[0].method, "POST");
  const signal = calls[0].payload.signals[0];
  assert.equal(typeof signal.occurred_at, "string");
  assert.ok(
    !Number.isNaN(Date.parse(signal.occurred_at)),
    `occurred_at must be a real timestamp, got ${JSON.stringify(signal.occurred_at)}`,
  );
  assert.equal(signal.kind, "anomaly_detected");
});

test("the Signal Kind choices are exactly the wire names SignalKind declares", () => {
  const declared = wireNames(SIGNAL_RS, "SignalKind");
  assert.ok(declared.length >= 20, "SignalKind has a broad vocabulary");
  assert.deepEqual(sorted(proactive.PROACTIVE_SIGNAL_KINDS), sorted(declared));
});

test("the Signal Kind select renders the declared vocabulary, not stale names", () => {
  const section = read(SECTION);
  assert.ok(/PROACTIVE_SIGNAL_KINDS\.map/.test(section), "the select maps the declared list");
  for (const stale of ["goal_stalled", "ProviderDegraded", "RoutineCandidate", "AnomalyDetected"]) {
    assert.ok(!section.includes(`value="${stale}"`), `the select must not offer ${stale}`);
  }
});

// ---------------------------------------------------------------------------
// CTR4-2: the Attention control uses the server's states and shows unknowns
// ---------------------------------------------------------------------------

test("the Attention choices are exactly the states AttentionState declares", () => {
  const declared = wireNames(ATTENTION_RS, "AttentionState");
  assert.deepEqual(sorted(proactive.PROACTIVE_ATTENTION_STATES), sorted(declared));
});

test("a reported attention state survives verbatim, including engaged", async () => {
  respond({
    engine: { running: true, attention_state: "engaged" },
    kill_switch_engaged: false,
    pending_cards: 0,
  });
  const status = await proactive.fetchProactiveEngineStatus();
  assert.equal(status.attention_state, "engaged");
});

test("an unrecognized attention state is never coerced to available", async () => {
  respond({
    engine: { running: true, attention_state: "teleporting" },
    kill_switch_engaged: false,
    pending_cards: 0,
  });
  const status = await proactive.fetchProactiveEngineStatus();
  assert.equal(status.attention_state, "teleporting");
});

test("the Attention select shows an unknown server state honestly", () => {
  const section = read(SECTION);
  assert.ok(/PROACTIVE_ATTENTION_STATES\.map/.test(section), "the select maps the declared list");
  assert.ok(/unrecognized server state/.test(section), "an unknown state is labelled, not hidden");
  for (const stale of ["focused", "in_meeting", "sleeping"]) {
    assert.ok(!section.includes(`value="${stale}"`), `the select must not offer ${stale}`);
  }
});

// ---------------------------------------------------------------------------
// CTR4-3: trust is {levels, events}, not {records}
// ---------------------------------------------------------------------------

test("trust reads the server's levels and events", async () => {
  respond({
    levels: { run_failed: "L3Prepare" },
    events: [
      {
        kind: "run_failed",
        from: "L2Recommend",
        to: "L3Prepare",
        reason: "promoted: 8 clean accepts / 10 decisions",
        at: "2026-12-17T10:00:00+00:00",
      },
    ],
  });
  const trust = await proactive.fetchProactiveTrust();
  assert.deepEqual(trust.levels, { run_failed: "L3Prepare" });
  assert.equal(trust.events.length, 1);
  assert.equal(trust.events[0].from, "L2Recommend");
  assert.equal(trust.events[0].to, "L3Prepare");
});

test("an empty trust answer is an empty snapshot, not a phantom record list", async () => {
  respond({});
  assert.deepEqual(await proactive.fetchProactiveTrust(), { levels: {}, events: [] });
});

// ---------------------------------------------------------------------------
// CTR4-4: insights are {insights, count} with statement/support rows
// ---------------------------------------------------------------------------

test("insights unwrap the {insights, count} answer and keep the sent fields", async () => {
  respond({
    insights: [
      {
        id: "insight_1",
        kind: "preference",
        subject: "kind:run_failed",
        statement: "the operator accepts failure cards",
        confidence: 0.62,
        support: 3,
      },
    ],
    count: 1,
  });
  const insights = await proactive.fetchProactiveInsights();
  assert.equal(insights.length, 1);
  assert.equal(insights[0].statement, "the operator accepts failure cards");
  assert.equal(insights[0].support, 3);
  // The route never sends these; the client must not claim them.
  assert.ok(!("summary" in insights[0]));
  assert.ok(!("updated_at" in insights[0]));
});

test("an absent insights list is empty, never invented", async () => {
  respond({ count: 0 });
  assert.deepEqual(await proactive.fetchProactiveInsights(), []);
});

// ---------------------------------------------------------------------------
// CTR4-5: inbox cards are SuggestionCard rows
// ---------------------------------------------------------------------------

const INBOX_CARD = {
  id: "card-1",
  title: "Repeated CI failure",
  description: "the same build failed three times",
  source_event_id: "automation_failed:ci",
  recommended_action: "open a triage ticket",
  autonomy_level: "L2Recommend",
  confidence: 0.7,
  status: "pending",
  created_at: "2026-12-17T10:00:00+00:00",
  snoozed_until: null,
  priority: 71.5,
  score_version: 2,
  rationale: "urgency times impact",
  evidence: [{ kind: "signal", id: "sig-1" }],
  expires_at: null,
  signal_kind: "automation_failed",
  shadow: false,
  policy_version: 3,
};

test("inbox cards keep the server's description, priority and recommended action", async () => {
  respond([INBOX_CARD]);
  const cards = await proactive.fetchProactivePluginInbox();
  assert.equal(cards.length, 1);
  assert.equal(cards[0].description, INBOX_CARD.description);
  assert.equal(cards[0].recommended_action, INBOX_CARD.recommended_action);
  assert.equal(cards[0].priority, 71.5);
  assert.equal(cards[0].snoozed_until, null);
  assert.equal(cards[0].signal_kind, "automation_failed");
});

test("the inbox card type names the server's fields, not body/priority_tier/verdict", () => {
  const client = read(CLIENT);
  const start = client.indexOf("export interface ProactivePluginCard");
  assert.ok(start >= 0);
  const end = client.indexOf("\n}", start);
  const block = client.slice(start, end);
  for (const real of ["description", "recommended_action", "priority", "autonomy_level"]) {
    assert.match(block, new RegExp(`\\b${real}\\b`), `the card type must declare ${real}`);
  }
  for (const invented of ["body", "priority_tier", "verdict"]) {
    assert.doesNotMatch(
      block,
      new RegExp(`\\b${invented}\\b`),
      `the card type must not declare ${invented}`,
    );
  }
});

// ---------------------------------------------------------------------------
// CTR4-7: admission rows are AdmissionRule, mapped not cast
// ---------------------------------------------------------------------------

const CONFIG = {
  enabled: true,
  tick_seconds: 20,
  min_gap_minutes: 45,
  max_items_per_day: 4,
  quiet_start: "22:00",
  quiet_end: "08:00",
  autonomous_mode: "reversible_only",
  autonomous_daily_cap: 8,
  judgment: "heuristic",
  brief_enabled: true,
  brief_times: ["09:00"],
  item_ttl_hours: 72,
  severity_floor: "notable",
  dedup_window_minutes: 240,
  muted_kinds: [],
};

test("admission rules keep the server's source_id, scope and per-strength cells", async () => {
  respond({
    ...CONFIG,
    admission: [
      {
        id: "gh-1",
        source_id: "github",
        scope: null,
        explicit_cell: "admit",
        inferred_cell: "drop",
      },
      {
        id: "ci-1",
        source_id: "ci",
        scope: "workspace-a",
        explicit_cell: "defer",
        inferred_cell: "defer",
      },
    ],
  });
  const config = await proactive.fetchProactiveEngineConfig();
  assert.deepEqual(config.admission, [
    { id: "gh-1", source_id: "github", scope: null, explicit_cell: "admit", inferred_cell: "drop" },
    {
      id: "ci-1",
      source_id: "ci",
      scope: "workspace-a",
      explicit_cell: "defer",
      inferred_cell: "defer",
    },
  ]);
});

test("a rule without a scope reports null, not an invented scope", async () => {
  respond({
    ...CONFIG,
    admission: [
      { id: "gh-1", source_id: "github", explicit_cell: "admit", inferred_cell: "defer" },
    ],
  });
  const config = await proactive.fetchProactiveEngineConfig();
  assert.deepEqual(config.admission, [
    {
      id: "gh-1",
      source_id: "github",
      scope: null,
      explicit_cell: "admit",
      inferred_cell: "defer",
    },
  ]);
});

test("a row in the client's old shape is refused, never cast into a rule", async () => {
  respond({
    ...CONFIG,
    admission: [{ cell: "admit", strength: "explicit", kind: "github" }],
  });
  const config = await proactive.fetchProactiveEngineConfig();
  assert.deepEqual(config.admission, []);
});

test("an unknown cell is refused rather than displayed as admit", async () => {
  respond({
    ...CONFIG,
    admission: [{ id: "x", source_id: "github", explicit_cell: "sideways", inferred_cell: "drop" }],
  });
  const config = await proactive.fetchProactiveEngineConfig();
  assert.deepEqual(config.admission, []);
});
