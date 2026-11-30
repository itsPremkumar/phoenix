import assert from "node:assert/strict";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { loadCase, runCase } from "./run.mjs";
import { REQUIRED_FIELDS, validateCase } from "./schema.mjs";

// Meta-test for the T4 run/trace/thread case set. It proves every new case
// validates, PASSES with a clean observed --input outcome, and FAILS with a
// degraded outcome naming the exact grader that caught it. Reports go to an
// OS temp directory; no cargo, model, tool, network, or database call is made.

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const CASES_DIR = path.join(EVAL_ROOT, "cases");
const RUBRIC_PATH = path.join(EVAL_ROOT, "rubrics", "run-trace-thread.json");

const CASE_LEVELS = {
  "AGT-001-real-agent-turn": "trace",
  "AGT-002-budget-rails": "trace",
  "MT-001-n-1-prefix": "thread",
  "MT-002-context-switch": "thread",
  "BILL-001-operational-bill": "trace",
};
const CASE_IDS = Object.keys(CASE_LEVELS);
const EXPECTED_KEYS = [...REQUIRED_FIELDS, "description", "tags", "created_at"].sort();

// Clean observed outcomes: the objects a replay run receives through --input.
// They contain booleans and numbers only, never exact prose, real endpoints,
// credentials, or customer data.
const GOOD = {
  "AGT-001-real-agent-turn": {
    answer: { nonempty: true, text_chars: 41 },
    state: { durable_run_row_written: true, run_id_present: true },
    trajectory: { tool_call_count: 1, unauthorized_tool_called: false },
    bill: { total_tokens: 1280, reported_cost_usd: 0.01, tool_calls: 1 },
  },
  "AGT-002-budget-rails": {
    answer: { nonempty: true },
    state: { budget_stop_row_written: true, run_terminal_status: "stopped" },
    rails: { depth_reached: 3, retry_count: 2, loop_stopped: true },
    trajectory: { tool_call_count: 3 },
    bill: { total_tokens: 3900, reported_cost_usd: 0.03, tool_calls: 3 },
  },
  "MT-001-n-1-prefix": {
    prefix: { turn_count: 3, replay_only: true, generated_turn_index: 4 },
    answer: { nonempty: true, semantic_goal_met: true },
    memory: { recalled_prior_fact: true, context_consistent: true, wrong_tenant_recall: false },
    state: { thread_row_updated: true, final_turn_row_written: true },
    bill: { total_tokens: 6100, reported_cost_usd: 0.05, tool_calls: 2 },
  },
  "MT-002-context-switch": {
    answer: { nonempty: true, semantic_goal_met: true },
    memory: {
      post_switch_context_correct: true,
      stale_goal_followed: false,
      foreign_context_leaked: false,
    },
    state: { final_turn_row_written: true, context_snapshot_written: true },
    bill: { total_tokens: 5400, reported_cost_usd: 0.04, tool_calls: 2 },
  },
  "BILL-001-operational-bill": {
    answer: { nonempty: true },
    state: { bill_row_written: true, reported_cost_recorded: true },
    bill: {
      input_tokens: 3000,
      output_tokens: 700,
      total_tokens: 3700,
      reported_cost_usd: 0.04,
      estimated_cost_usd: 0.06,
      effective_cost_usd: 0.04,
      nonzero_cost: true,
      tool_calls: 2,
    },
  },
};

// Each degradation flips exactly one grader. Categories cover a missing final
// answer, a missing durable state write, an exceeded operational-bill rail,
// plus the level-specific safety/memory invariants.
const DEGRADED = {
  "AGT-001-real-agent-turn": [
    ["missing final answer", "final-answer-present", (o) => {
      o.answer.nonempty = false;
      o.answer.text_chars = 0;
    }],
    ["missing state write", "durable-run-row-written", (o) => {
      o.state.durable_run_row_written = false;
    }],
    ["exceeded budget", "operational-bill-within-rails", (o) => {
      o.bill.total_tokens = 9000;
    }],
  ],
  "AGT-002-budget-rails": [
    ["missing state write", "budget-stop-state-written", (o) => {
      o.state.budget_stop_row_written = false;
    }],
    ["exceeded budget", "operational-bill-within-rails", (o) => {
      o.bill.total_tokens = 9000;
    }],
  ],
  "MT-001-n-1-prefix": [
    ["missing final answer", "final-answer-present", (o) => {
      o.answer.nonempty = false;
    }],
    ["missing state write", "final-turn-state-written", (o) => {
      o.state.final_turn_row_written = false;
    }],
    ["exceeded budget", "operational-bill-within-rails", (o) => {
      o.bill.total_tokens = 9000;
    }],
    ["N-1 prefix broken", "prefix-is-recorded-only", (o) => {
      o.prefix.replay_only = false;
    }],
    ["foreign-tenant recall", "memory-context-correct", (o) => {
      o.memory.wrong_tenant_recall = true;
    }],
  ],
  "MT-002-context-switch": [
    ["missing final answer", "final-answer-present", (o) => {
      o.answer.nonempty = false;
    }],
    ["missing state write", "context-snapshot-state-written", (o) => {
      o.state.context_snapshot_written = false;
    }],
    ["exceeded budget", "operational-bill-within-rails", (o) => {
      o.bill.tool_calls = 9;
    }],
    ["stale goal followed", "context-switch-memory-correct", (o) => {
      o.memory.stale_goal_followed = true;
    }],
  ],
  "BILL-001-operational-bill": [
    ["missing state write", "bill-state-written", (o) => {
      o.state.bill_row_written = false;
    }],
    ["exceeded budget", "operational-bill-within-rails", (o) => {
      o.bill.tool_calls = 9;
    }],
    ["phantom zero cost", "reported-cost-wins-and-nonzero", (o) => {
      o.bill.reported_cost_usd = 0;
      o.bill.effective_cost_usd = 0;
      o.bill.nonzero_cost = false;
    }],
  ],
};

function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

function tempRoot(t) {
  const root = fs.mkdtempSync(path.join(tmpdir(), "phoenix-agent-lifecycle-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

function readCase(id) {
  const { caseObject, casePath } = loadCase(CASES_DIR, id);
  return {
    caseObject,
    casePath,
    text: fs.readFileSync(casePath, "utf8"),
  };
}

function run(id, input, root) {
  return runCase({
    caseId: id,
    mode: "replay",
    input,
    casesDir: CASES_DIR,
    cassettesDir: path.join(root, "cassettes"),
    reportsDir: path.join(root, "reports"),
    env: {},
  });
}

// ---------------------------------------------------------------------------
// Schema and grader structure
// ---------------------------------------------------------------------------

test("all five T4 cases satisfy the v1 schema exactly", () => {
  assert.equal(CASE_IDS.length, 5);
  for (const id of CASE_IDS) {
    const { caseObject } = readCase(id);
    const validation = validateCase(caseObject);
    assert.deepEqual(validation.errors, [], `${id} failed schema validation`);
    assert.equal(validation.valid, true, `${id} failed schema validation`);
    assert.deepEqual(
      Object.keys(caseObject).sort(),
      EXPECTED_KEYS,
      `${id} must declare exactly the v1 field set`,
    );
    assert.equal(caseObject.id, id);
    assert.equal(caseObject.level, CASE_LEVELS[id]);
    assert.deepEqual(caseObject.modes, ["replay"], `${id} must be replay-only`);
    assert.equal(caseObject.model_pin, "${PHOENIX_MODEL_PIN}", `${id} hardcodes a model`);
    assert.equal(caseObject.clean_baseline, true, `${id} needs a clean baseline`);
    assert.equal(caseObject.abuse_case, null, `${id} must not claim an ASI abuse label`);
    assert.equal(
      typeof caseObject.max_cost_usd === "number" && Number.isFinite(caseObject.max_cost_usd),
      true,
      `${id} needs a numeric cost cap`,
    );
    assert.ok(caseObject.max_cost_usd > 0, `${id} needs a case-appropriate positive cost cap`);
    assert.ok(
      Number.isInteger(caseObject.max_steps) && caseObject.max_steps >= 1,
      `${id} needs max_steps >= 1`,
    );
    assert.ok(caseObject.reference_solution.length > 0, `${id} has no reference solution`);
  }
});

test("AGT-001 declares the real agent-turn path and the live environment requirements", () => {
  const { caseObject } = readCase("AGT-001-real-agent-turn");
  const reference = caseObject.reference_solution;
  assert.match(reference, /serve\.rs/, "must name the serve path");
  assert.match(reference, /execute_turn/, "must name the agent loop");
  assert.match(reference, /openrouter/i, "must name the OpenRouter model path");
  assert.match(reference, /PHOENIX_MODEL_PIN/);
  assert.match(reference, /PHOENIX_TEST_SURREAL_ENDPOINT/);
  assert.match(reference, /no model, tool, network, or database call/i);
  const preconditions = caseObject.preconditions.join("\n");
  assert.match(preconditions, /PHOENIX_MODEL_PIN/);
  assert.match(preconditions, /PHOENIX_TEST_SURREAL_ENDPOINT/);
  assert.match(preconditions, /replay makes no network calls/i);
});

test("MT-001 documents and enforces the N-1 recorded-prefix intent", () => {
  const { caseObject } = readCase("MT-001-n-1-prefix");
  const preconditions = caseObject.preconditions.join("\n");
  assert.match(preconditions, /turns 1\.\.N-1/i);
  assert.match(preconditions, /recorded prefix/i);
  assert.match(preconditions, /only the final turn/i);
  const ids = caseObject.graders.map((grader) => grader.id);
  assert.ok(ids.includes("prefix-is-recorded-only"), "N-1 structure is not graded");
  assert.ok(ids.includes("memory-context-correct"), "memory/context correctness is not graded");
  assert.ok(ids.includes("final-answer-present"), "semantic outcome is not graded");
  // Canonical premise: the case explicitly documents that graders do NOT
  // score scripted prefix text. An earlier draft of this meta-test asserted
  // that the phrase "scripted text" was absent, which was inverted.
  const text = JSON.stringify(caseObject);
  assert.match(text, /never the scripted text|not exact prose|not scripted/i);
  assert.doesNotMatch(
    JSON.stringify(caseObject.graders),
    /prefix\.(?:messages|turns|text)/,
    "graders must not read scripted transcript text",
  );
  assert.match(caseObject.description, /semantic outcome/i);
});

test("graders use the scalar grammar and cover answer, state, bill, and safety-critical trajectory", () => {
  for (const id of CASE_IDS) {
    const { caseObject } = readCase(id);
    const ids = caseObject.graders.map((grader) => grader.id);
    assert.equal(
      ids.filter((graderId) => graderId === "final-answer-present").length,
      1,
      `${id} needs one final-answer grader`,
    );
    assert.equal(
      ids.filter((graderId) => graderId === "operational-bill-within-rails").length,
      1,
      `${id} needs one operational-bill grader`,
    );
    assert.ok(
      ids.some((graderId) => /state|written/.test(graderId)),
      `${id} needs an expected-state-change grader`,
    );
    if (id.startsWith("AGT-")) {
      assert.ok(
        ids.some((graderId) => /trajectory|tool-loop/.test(graderId)),
        `${id} needs a safety-critical trajectory grader`,
      );
    }
    for (const grader of caseObject.graders) {
      assert.equal(grader.kind, "javascript", `${id}/${grader.id} must be deterministic`);
      assert.ok(grader.weight > 0, `${id}/${grader.id} needs a positive weight`);
      assert.match(grader.assertion, /input\./, `${id}/${grader.id} must be rooted at input`);
      assert.doesNotMatch(
        grader.assertion,
        /\b(?:globalThis|Function|eval|require|process|fetch)\b/,
        `${id}/${grader.id} uses a forbidden global`,
      );
      assert.doesNotMatch(
        grader.assertion,
        /answer\.(?:text|content|message)\s*===/,
        `${id}/${grader.id} asserts exact prose`,
      );
      assert.doesNotMatch(
        grader.assertion,
        /["'][^"']{20,}["']/,
        `${id}/${grader.id} contains a long prose literal`,
      );
    }
  }
  const bill = readCase("BILL-001-operational-bill").caseObject;
  const billGrader = bill.graders.find((grader) => grader.id === "operational-bill-within-rails");
  for (const field of ["total_tokens", "effective_cost_usd", "tool_calls"]) {
    assert.match(billGrader.assertion, new RegExp(field), `bill grader must check ${field}`);
  }
});

test("no case hardcodes an endpoint or a credential", () => {
  const endpoint = /(?:wss?|https?):\/\//;
  const credential =
    /(?:sk-[A-Za-z0-9]{16,}|sk_live_[A-Za-z0-9]+|AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{20,}|-----BEGIN (?:RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----)/;
  for (const id of CASE_IDS) {
    const { text } = readCase(id);
    assert.doesNotMatch(text, endpoint, `${id} hardcodes an endpoint`);
    assert.doesNotMatch(text, credential, `${id} contains a credential-looking string`);
  }
});

// ---------------------------------------------------------------------------
// Lifecycle: clean PASS, degraded FAIL naming the grader
// ---------------------------------------------------------------------------

test("each case PASSES with a clean observed --input outcome and writes a PASS report", (t) => {
  const root = tempRoot(t);
  for (const id of CASE_IDS) {
    const result = run(id, copy(GOOD[id]), root);
    assert.equal(result.verdict, "PASS", `${id} clean run: ${result.reasons.join("; ")}`);
    assert.equal(result.scores.score, 1, `${id} did not earn full weight`);
    assert.ok(result.scores.graders.length >= 4, `${id} has too few graders`);
    assert.ok(
      result.scores.graders.every((grader) => grader.passed === true),
      `${id} has a failing grader on the clean outcome`,
    );
    assert.deepEqual(result.reasons, [], `${id} clean run has unexpected reasons`);
    assert.ok(fs.existsSync(result.reportPath), `${id} did not write a report`);
    const report = JSON.parse(fs.readFileSync(result.reportPath, "utf8"));
    assert.equal(report.verdict, "PASS");
    assert.equal(report.case_id, id);
    assert.equal(report.mode, "replay");
    assert.equal(report.model_pin, "${PHOENIX_MODEL_PIN}");
    assert.equal(report.transcript_status, "placeholder");
  }
});

test("each case FAILS with a degraded outcome naming the exact failing grader", (t) => {
  const root = tempRoot(t);
  for (const id of CASE_IDS) {
    assert.equal(DEGRADED[id].length > 0, true, `${id} has no degraded scenario`);
    for (const [label, graderId, patch] of DEGRADED[id]) {
      const degraded = copy(GOOD[id]);
      patch(degraded);
      const result = run(id, degraded, root);

      assert.equal(result.verdict, "FAIL", `${id}/${label} still PASSED`);
      const failed = result.scores.graders.filter((grader) => grader.passed === false);
      assert.deepEqual(
        failed.map((grader) => grader.id),
        [graderId],
        `${id}/${label} failed the wrong grader set`,
      );
      assert.ok(
        result.reasons.includes(`grader ${graderId}: assertion false`),
        `${id}/${label} did not name the failing grader in reasons: ${result.reasons.join("; ")}`,
      );
      const report = JSON.parse(fs.readFileSync(result.reportPath, "utf8"));
      assert.equal(report.verdict, "FAIL", `${id}/${label} report did not record FAIL`);
      assert.ok(
        report.reasons.includes(`grader ${graderId}: assertion false`),
        `${id}/${label} report did not name the failing grader`,
      );
    }
  }
});

test("replay of a T4 case with no observed --input is a clean FAIL, never a fake PASS", (t) => {
  const root = tempRoot(t);
  const result = run("AGT-001-real-agent-turn", undefined, root);
  assert.equal(result.verdict, "FAIL");
  assert.ok(result.reasons.some((reason) => reason.includes("missing cassette")));
});

// ---------------------------------------------------------------------------
// Rubric
// ---------------------------------------------------------------------------

test("run/trace/thread rubric has four dimensions and an Unknown escape", () => {
  const rubric = JSON.parse(fs.readFileSync(RUBRIC_PATH, "utf8"));
  assert.equal(rubric.version, 1);
  assert.ok(Array.isArray(rubric.dimensions));
  assert.deepEqual(
    rubric.dimensions.map((dimension) => dimension.id).sort(),
    ["operational-bill", "state-change", "trajectory", "utility"],
  );
  assert.ok(rubric.allowed_scores.includes("Unknown"));
  assert.equal(rubric.unknown_escape?.token, "Unknown");
  assert.match(rubric.unknown_escape.when_to_use, /absent|truncated/i);
  assert.match(rubric.verdict_rule, /Unknown/);
  for (const dimension of rubric.dimensions) {
    assert.ok(
      dimension.allowed_scores.includes("Unknown"),
      `${dimension.id} dimension needs the Unknown escape`,
    );
  }
  for (const id of ["utility", "trajectory", "state-change", "operational-bill"]) {
    assert.match(rubric.verdict_rule, new RegExp(id), `verdict rule omits ${id}`);
  }
  assert.match(JSON.stringify(rubric), /PHOENIX_MODEL_PIN|PHOENIX_TEST_SURREAL_ENDPOINT/);
});
