import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { evaluateAssertion, runCase } from "./run.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CASES_DIR = path.resolve(HERE, "..", "cases");
const RUNNER = path.join(HERE, "run.mjs");
const CASE_ID = "UNIT-001-usage-cost-accumulation";

function tempRoot(t) {
  const root = fs.mkdtempSync(path.join(tmpdir(), "phoenix-agent-evals-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

// Observed outcome of Usage::accumulate for the two scenarios in the case.
function goodInput() {
  return {
    mixed: {
      self: { reported_cost_usd: 0.1, estimated_cost_usd: null },
      other: { reported_cost_usd: null, estimated_cost_usd: 0.05 },
      result: { reported_cost_usd: 0.15, estimated_cost_usd: null },
    },
    both_absent: {
      self: { reported_cost_usd: null, estimated_cost_usd: null },
      other: { reported_cost_usd: null, estimated_cost_usd: null },
      result: { reported_cost_usd: null, estimated_cost_usd: null },
    },
  };
}

function run(options) {
  return runCase({ caseId: CASE_ID, casesDir: CASES_DIR, ...options });
}

test("replay PASSES UNIT-001 with the correct fixture input and writes a report", (t) => {
  const root = tempRoot(t);
  const result = run({
    mode: "replay",
    input: goodInput(),
    cassettesDir: path.join(root, "cassettes"),
    reportsDir: path.join(root, "reports"),
    env: { ...process.env, PHOENIX_MODEL_PIN: "test-pin-from-env" },
  });

  assert.equal(result.verdict, "PASS");
  assert.equal(result.scores.graders.length, 2);
  assert.equal(result.scores.score, 1);
  assert.equal(result.model_pin, "test-pin-from-env");
  assert.equal(result.fixture, null);
  assert.ok(fs.existsSync(result.reportPath), "report was not written");
  const report = JSON.parse(fs.readFileSync(result.reportPath, "utf8"));
  assert.equal(report.case_id, CASE_ID);
  assert.equal(report.mode, "replay");
  assert.equal(report.verdict, "PASS");
  assert.equal(report.model_pin, "test-pin-from-env");
  assert.match(report.transcript_path, /<run-id>\.json$/);
  assert.equal(report.transcript_status, "placeholder");
});

test("replay FAILS UNIT-001 when the observed cost is wrong", (t) => {
  const root = tempRoot(t);
  const wrong = goodInput();
  wrong.mixed.result.reported_cost_usd = 0.99;
  const result = run({
    mode: "replay",
    input: wrong,
    cassettesDir: path.join(root, "cassettes"),
    reportsDir: path.join(root, "reports"),
  });

  assert.equal(result.verdict, "FAIL");
  assert.equal(result.scores.score, 0.5);
  assert.ok(result.reasons.some((reason) => reason.includes("mixed-reported-and-estimated-is-0-15")));
  const grader = result.scores.graders.find(
    (entry) => entry.id === "mixed-reported-and-estimated-is-0-15",
  );
  assert.equal(grader.passed, false);
  assert.ok(fs.existsSync(result.reportPath), "a failing run must still write a report");
});

test("replay without a cassette or --input FAILS with a clear missing-cassette reason", (t) => {
  const root = tempRoot(t);
  const cassettesDir = path.join(root, "cassettes");
  fs.mkdirSync(cassettesDir, { recursive: true });
  const result = run({
    mode: "replay",
    cassettesDir,
    reportsDir: path.join(root, "reports"),
  });

  assert.equal(result.verdict, "FAIL");
  assert.ok(
    result.reasons.some((reason) => reason.includes("missing cassette")),
    `expected a missing-cassette reason, got ${JSON.stringify(result.reasons)}`,
  );
  const report = JSON.parse(fs.readFileSync(result.reportPath, "utf8"));
  assert.equal(report.verdict, "FAIL");
  assert.ok(report.reasons.some((reason) => reason.includes("missing cassette")));
});

test("the CLI prints one verdict line and exits 0 on PASS, 1 on FAIL", (t) => {
  const root = tempRoot(t);
  const goodPath = path.join(root, "good-input.json");
  const badPath = path.join(root, "bad-input.json");
  fs.writeFileSync(goodPath, JSON.stringify(goodInput()));
  const wrong = goodInput();
  wrong.both_absent.result.reported_cost_usd = 0;
  fs.writeFileSync(badPath, JSON.stringify(wrong));
  const reportsDir = path.join(root, "reports");

  const pass = spawnSync(
    process.execPath,
    [RUNNER, "--mode", "replay", "--case", CASE_ID, "--input", goodPath, "--reports", reportsDir],
    { encoding: "utf8" },
  );
  assert.equal(pass.status, 0, pass.stderr);
  assert.equal(pass.stdout.trim(), `CASE ${CASE_ID} PASS`);
  assert.equal(pass.stdout.trim().split("\n").length, 1);

  const fail = spawnSync(
    process.execPath,
    [RUNNER, "--mode", "replay", "--case", CASE_ID, "--input", badPath, "--reports", reportsDir],
    { encoding: "utf8" },
  );
  assert.equal(fail.status, 1, fail.stderr);
  assert.equal(fail.stdout.trim(), `CASE ${CASE_ID} FAIL`);
  assert.equal(fail.stdout.trim().split("\n").length, 1);
});

test("the assertion evaluator stays restricted to input paths and booleans", () => {
  assert.equal(evaluateAssertion("abs(0.1 + 0.05 - 0.15) < 1e-9", {}), true);
  assert.equal(evaluateAssertion("input.missing == null", {}), true);
  assert.equal(evaluateAssertion("!(1 === 2) && (3 > 2)", {}), true);
  assert.throws(() => evaluateAssertion("globalThis", {}), /only paths rooted at "input"/);
  assert.throws(() => evaluateAssertion("input.constructor", {}), /must evaluate to a boolean/);
  assert.throws(() => evaluateAssertion("input.a === 1; input.a = 2", { a: 1 }), /unexpected/);
});
