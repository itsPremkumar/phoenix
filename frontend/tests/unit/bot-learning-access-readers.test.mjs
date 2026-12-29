import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { commonJsModule } from "../support/test-modules.mjs";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * Lane P1 - the Learning and Access tabs with real data
 * (PHOENIX_BOT_MODE_AGENT_PARITY_PLAN F6, bot_learning.rs + admin_config.rs).
 *
 * Two layers, like the other hub suites:
 *   1. PURE READERS - the learning-ledger and provider-key normalizers run
 *      from their real source, so "absent stays null", "sent empty is []" and
 *      "the state is verbatim" are behaviour, not wording.
 *   2. SOURCE PINS - what a DOM-less suite cannot render: the Learning panel
 *      reads the bot learning routes with a retry and names its source, the
 *      Access tab shows the provider-key REFERENCE (never a secret input) with
 *      set/clear controls that surface the server's typed refusal.
 */

const read = (relative) => {
  try {
    return readFileSync(new URL(relative, import.meta.url), "utf8");
  } catch {
    return "";
  }
};

const botDetail = commonJsModule("bot-detail", {
  require: {
    "./api-envelope": stubModuleExports("./api-envelope"),
    "./api-client": { apiFetch: async () => ({ json: async () => ({}) }) },
    "./bots": { normalizeBot: (raw) => raw },
    "./bot-working-status": {
      fetchPauseState: async () => ({ ok: true, value: {} }),
      normalizeWorkReport: (raw) => raw,
      normalizeHealthOverview: (raw) => raw,
      workRunsFor: () => [],
    },
    "./kanban": { listKanbanTasks: async () => [] },
    "./bot-capabilities": { normalizeCapabilityScope: (raw) => raw },
    "./bot-routines": { normalizeBotRoutines: (raw) => raw },
  },
  globals: { process: { env: {} }, console: { error: () => {} } },
});

const learningTab = read("../../src/components/bots/BotLearningTab.tsx");
const accessTab = read("../../src/components/bots/BotAccessTab.tsx");
const sharedDetail = read("../../src/components/bots/detail-primitives.tsx");
const view = read("../../src/components/bots/BotDetailView.tsx");
const botDetailSource = read("../../src/lib/bot-detail.ts");

/* ── Learning readers ───────────────────────────────────────────────────── */

test("a proposal keeps its state, evidence and stored evaluation verbatim", () => {
  const page = botDetail.normalizeLearningProposals({
    bot_id: "bot-1",
    proposals: [
      {
        id: "proposal-1",
        bot_id: "bot-1",
        name: "triage",
        body: "always label first",
        state: "evaluated",
        evaluation: { score: 0.82, passed: true, reasons: "cheap and correct" },
        evidence: "3 runs, 0 errors",
        confidence: 0.7,
        salience: 0.4,
      },
    ],
    count: 1,
  });
  assert.equal(page.bot_id, "bot-1");
  assert.equal(page.count, 1);
  assert.equal(page.proposals.length, 1);
  assert.equal(page.proposals[0].state, "evaluated");
  assert.equal(page.proposals[0].evidence, "3 runs, 0 errors");
  assert.equal(page.proposals[0].evaluation.score, 0.82);
  assert.equal(page.proposals[0].evaluation.passed, true);
  assert.equal(page.proposals[0].evaluation.reasons, "cheap and correct");
});

test("an absent learning list stays null and a sent-empty one is []", () => {
  const absent = botDetail.normalizeLearningProposals({});
  assert.equal(absent.proposals, null, "the Gateway sent no list - unknown, not empty");
  assert.equal(absent.count, null, "an absent count is not a measured zero");
  assert.equal(absent.bot_id, null);

  const empty = botDetail.normalizeLearningProposals({ proposals: [], count: 0 });
  assert.deepEqual(empty.proposals, [], "a sent-empty list is a real empty ledger");
  assert.equal(empty.count, 0);
});

test("a state this build has never heard of survives verbatim", () => {
  const page = botDetail.normalizeLearningProposals({ proposals: [{ id: "p1", state: "quarantined" }] });
  assert.equal(page.proposals[0].state, "quarantined");
  assert.equal(page.proposals[0].evaluation, null, "no evaluation is not an empty verdict");
});

test("the timeline keeps promoted and rolled-back outcomes with their rows", () => {
  const page = botDetail.normalizeLearningTimeline({
    bot_id: "bot-1",
    timeline: [
      { bot_id: "bot-1", actor: "operator", at: "2026-12-20T00:00:00Z", state: "promoted", outcome: "revision 1 of 'triage' is active", proposal_id: "proposal-1", skill: "triage", revision: 1 },
      { bot_id: "bot-1", actor: "operator", at: "2026-12-20T01:00:00Z", state: "rolled_back", outcome: "revision 1 restored as revision 2", skill: "triage", revision: 2 },
    ],
    count: 2,
  });
  assert.equal(page.count, 2);
  assert.equal(page.events[0].state, "promoted");
  assert.equal(page.events[0].outcome, "revision 1 of 'triage' is active");
  assert.equal(page.events[1].state, "rolled_back");
  assert.equal(page.events[1].proposal_id, null, "an omitted proposal id is null, not ''");
  assert.equal(botDetail.normalizeLearningTimeline({}).events, null);
});

test("the ledger maps active versions from active + active_body and keeps rolled_back_from", () => {
  const ledger = botDetail.normalizeLearningLedger({
    bot_id: "bot-1",
    proposals: [],
    revisions: [
      { id: "revision-1", bot_id: "bot-1", name: "triage", version: 1, body: "v1", proposal_id: "proposal-1", rolled_back_from: null },
      { id: "revision-2", bot_id: "bot-1", name: "triage", version: 2, body: "v1 again", proposal_id: "rollback-of-1", rolled_back_from: 1 },
    ],
    active: { triage: 2 },
    active_body: { triage: "v1 again", docs: "docs body" },
    timeline: [],
  });
  assert.deepEqual(ledger.active, [
    { skill: "docs", version: null, body: "docs body" },
    { skill: "triage", version: 2, body: "v1 again" },
  ]);
  assert.equal(ledger.revisions[1].rolled_back_from, 1, "a rollback revision says which revision it restored");
  assert.equal(ledger.revisions[0].rolled_back_from, null, "an explicit null stays null");
});

test("the ledger distinguishes an empty partition from an unread one", () => {
  const absent = botDetail.normalizeLearningLedger({});
  assert.equal(absent.proposals, null);
  assert.equal(absent.revisions, null);
  assert.equal(absent.active, null);
  assert.equal(absent.timeline, null);

  const empty = botDetail.normalizeLearningLedger({ proposals: [], revisions: [], active: {}, active_body: {}, timeline: [] });
  assert.deepEqual(empty.proposals, []);
  assert.deepEqual(empty.revisions, []);
  assert.deepEqual(empty.active, []);
  assert.deepEqual(empty.timeline, []);
});

/* ── Typed failures ─────────────────────────────────────────────────────── */

test("typedFailure keeps the HTTP status and the server's own detail", () => {
  const refused = botDetail.typedFailure(
    Object.assign(new Error("Request failed (HTTP 422)."), {
      status: 422,
      detail: "provider `nope` is not configured; configured providers: openai",
    }),
  );
  assert.equal(refused.status, 422);
  assert.equal(refused.message, "provider `nope` is not configured; configured providers: openai");

  const plain = botDetail.typedFailure(new Error("boom"));
  assert.equal(plain.status, null);
  assert.equal(plain.message, "boom");

  const text = botDetail.typedFailure("nope");
  assert.equal(text.status, null);
  assert.equal(text.message, "nope");
});

/* ── Provider-key readers ──────────────────────────────────────────────── */

test("the provider-key read keeps the reference and never a secret", () => {
  const key = botDetail.normalizeBotProviderKey({
    bot_id: "bot-9",
    state: "configured",
    configured: true,
    reference: { provider: "openai", key_ref: "prod-openai" },
    resolvable: false,
    secret_store: { available: true, repository: "provider_keys" },
  });
  assert.equal(key.bot_id, "bot-9");
  assert.equal(key.state, "configured");
  assert.equal(key.configured, true);
  assert.equal(key.reference.provider, "openai");
  assert.equal(key.reference.key_ref, "prod-openai");
  assert.deepEqual(Object.keys(key.reference).sort(), ["key_ref", "provider"], "the reference carries no secret field");
  assert.equal(key.resolvable, false, "a false resolvability is preserved, not folded into null");
  assert.equal(key.secret_store_available, true);
  assert.equal(key.secret_store_repository, "provider_keys");
});

test("a not-configured provider key keeps the server's reason and a null reference", () => {
  const key = botDetail.normalizeBotProviderKey({
    bot_id: "bot-9",
    state: "not_configured",
    configured: false,
    reason: "no provider key reference is configured for this bot",
    reference: null,
    resolvable: false,
    secret_store: { available: true, repository: "provider_keys" },
  });
  assert.equal(key.state, "not_configured");
  assert.equal(key.configured, false);
  assert.equal(key.reference, null);
  assert.equal(key.reason, "no provider key reference is configured for this bot");
});

test("an absent provider-key payload normalizes to nulls, never defaults", () => {
  const key = botDetail.normalizeBotProviderKey({});
  assert.equal(key.bot_id, null);
  assert.equal(key.state, null);
  assert.equal(key.configured, null);
  assert.equal(key.reference, null);
  assert.equal(key.resolvable, null);
  assert.equal(key.reason, null);
  assert.equal(key.cleared, null);
  assert.equal(key.secret_store_available, null);
});

/* ── Learning panel pins ───────────────────────────────────────────────── */

test("the learning panel reads the bot learning routes and names its source", () => {
  assert.ok(learningTab.length > 0, "expected BotLearningTab.tsx");
  assert.match(botDetailSource, /\/learning\/proposals/);
  assert.match(botDetailSource, /\/learning\/timeline/);
  assert.match(botDetailSource, /\/learning\/ledger/);
  assert.match(learningTab, /GET \/api\/bots\/\{bot_id\}\/learning\/proposals/);
  assert.match(learningTab, /LEARNING_READ_LIMIT/);
});

test("an empty learning ledger says so with the source named", () => {
  assert.match(learningTab, /No proposal has been recorded for this bot/);
  assert.match(learningTab, /No learning event has been recorded for this bot/);
  assert.match(learningTab, /Source: \$\{LEARNING_SOURCE\}/);
});

test("a failed learning read is a failure with a retry, never an empty ledger", () => {
  assert.match(learningTab, /state=\{sectionReadState\(proposals\.read\)\}/);
  assert.match(learningTab, /state=\{sectionReadState\(timeline\.read\)\}/);
  assert.match(learningTab, /state=\{sectionReadState\(ledger\.read\)\}/);
  assert.match(sharedDetail, /if \(read\.state === "error"\) return \{ state: "error", reason: read\.reason \}/);
  assert.match(learningTab, /onClick=\{\(\) => proposals\.reload\(\)\}/);
  assert.match(learningTab, /onClick=\{\(\) => timeline\.reload\(\)\}/);
  assert.match(learningTab, /onClick=\{\(\) => ledger\.reload\(\)\}/);
});

test("counts equal the rows or are marked as a cap", () => {
  assert.match(learningTab, /count !== rows\.length/);
  assert.match(learningTab, /capped at the read limit of/);
});

test("promote calls the server and paints its refusal, never a fake success", () => {
  assert.match(learningTab, /await promoteBotLearningProposal\(botId, proposalId\)/);
  assert.match(learningTab, /setFailure\(typedFailure\(err\)\)/);
  assert.doesNotMatch(learningTab, /state: "promoted"/, "the panel never writes a promotion the server did not answer");
  // The refusal is the server's typed text, rendered verbatim - not a
  // locally-invented sentence and not a success.
  assert.match(learningTab, /failure\.message/, "the server's typed refusal is rendered");
  assert.match(learningTab, /Nothing was applied/);
});

test("rollback is confirmed and cannot fake success", () => {
  assert.match(learningTab, /<ConfirmDialog/);
  assert.match(learningTab, /onConfirm=\{runRollback\}/);
  assert.match(learningTab, /await rollbackBotLearningRevision\(/);
});

test("the Learning tab renders the ledger panel beside the evolution panel", () => {
  const start = view.indexOf('<TabPanel tab="learning"');
  assert.ok(start !== -1, "missing learning panel");
  const next = view.indexOf("<TabPanel tab=", start + 1);
  const panel = view.slice(start, next === -1 ? view.length : next);
  assert.match(panel, /<BotEvolutionPanel/);
  assert.match(panel, /<BotLearningTab/);
});

/* ── Access tab pins ───────────────────────────────────────────────────── */

test("the access tab shows the provider-key reference with set and clear controls", () => {
  assert.match(accessTab, /SECTION_TITLES\.providerKey/);
  assert.match(accessTab, /useBotDetailRead\(botId, fetchBotProviderKey\)/);
  assert.match(accessTab, /await setBotProviderKey\(botId, provider, ref\)/);
  assert.match(accessTab, /await clearBotProviderKey\(botId\)/);
  assert.match(accessTab, /Key reference/);
  assert.match(accessTab, /<ConfirmDialog/);
  assert.match(accessTab, /onConfirm=\{runClearProviderKey\}/);
  assert.match(accessTab, /typedFailure\(err\)/);
  assert.match(accessTab, /not_configured|value\.reason/);
});

test("the access tab never offers a secret input", () => {
  assert.doesNotMatch(accessTab, /type="password"/);
  assert.match(accessTab, /carries no secret value/);
});

test("the sandbox policy row stays an honest not-reported row", () => {
  assert.match(accessTab, /SECTION_TITLES\.sandboxPolicy/);
  // The absence is stated with its reason; a null placeholder could be
  // repainted by the primitive as an empty policy.
  assert.match(accessTab, /not available yet/);
  assert.doesNotMatch(accessTab, /label="Per-bot sandbox policy" value=\{null\}/);
  assert.match(accessTab, /no per-bot sandbox-policy read/i);
});
