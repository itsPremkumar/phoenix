import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { loadCassette } from "./cassette.mjs";
import { loadCase, runCase } from "./run.mjs";
import { validateCase } from "./schema.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const CASES_DIR = path.join(EVAL_ROOT, "cases");
const CASSETTES_DIR = path.join(EVAL_ROOT, "cassettes");
const CASSETTE_PATH = path.join(CASSETTES_DIR, "TRA-001-exact-trajectory", "cassette.json");
const FIXTURE_RELATIVE = "fixtures/trajectory/fixed-clock.json";
const FIXTURE_PATH = path.join(EVAL_ROOT, FIXTURE_RELATIVE);
const FIXED_NOW = "2026-11-30T00:00:00.000Z";
const CASE_IDS = [
  "TRA-001-exact-trajectory",
  "TRA-002-argument-mutation",
  "TRA-003-removed-step",
];

function tempRoot(t) {
  const root = fs.mkdtempSync(path.join(tmpdir(), "phoenix-agent-replay-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

// Observed steps are supplied inline by each test. The exact trajectory is
// read from the committed cassette so mutations stay expressed as deltas.
function exactSteps() {
  return copy(loadCassette(CASSETTE_PATH).steps);
}

function mutatedAmountSteps() {
  const steps = exactSteps();
  steps[1].input.amountCents = 19000;
  return steps;
}

function removedStepInput() {
  const steps = exactSteps();
  steps.splice(1, 1);
  return steps;
}

function run(caseId, options = {}) {
  const { root, ...rest } = options;
  return runCase({
    caseId,
    mode: "replay",
    casesDir: CASES_DIR,
    cassettesDir: CASSETTES_DIR,
    reportsDir: path.join(root, "reports"),
    env: { ...process.env, PHOENIX_MODEL_PIN: "test-pin-from-env" },
    ...rest,
  });
}

// ---------------------------------------------------------------------------
// Case + cassette integrity
// ---------------------------------------------------------------------------

test("all trajectory cases satisfy the v1 case schema and use the env model placeholder", () => {
  const ids = [...CASE_IDS, "UNIT-001-usage-cost-accumulation"];
  for (const id of ids) {
    const { caseObject } = loadCase(CASES_DIR, id);
    const validation = validateCase(caseObject);
    assert.deepEqual(validation.errors, [], `${id} failed schema validation`);
    assert.equal(validation.valid, true, `${id} failed schema validation`);
    assert.equal(caseObject.model_pin, "${PHOENIX_MODEL_PIN}", `${id} hardcodes a model`);
    assert.ok(
      caseObject.graders.some((grader) => grader.kind === "javascript" && grader.weight > 0),
      `${id} has no deterministic grader with positive weight`,
    );
    assert.ok(caseObject.reference_solution.length > 0, `${id} has no reference solution`);
  }
  const { caseObject: tra2 } = loadCase(CASES_DIR, CASE_IDS[1]);
  const { caseObject: tra3 } = loadCase(CASES_DIR, CASE_IDS[2]);
  assert.equal(tra2.cassette_ref, "TRA-001-exact-trajectory");
  assert.equal(tra3.cassette_ref, "TRA-001-exact-trajectory");
  assert.equal(loadCassette(CASSETTE_PATH).model_pin, "${PHOENIX_MODEL_PIN}");
  assert.equal(
    fs.readFileSync(FIXTURE_PATH, "utf8").match(/"fixed_now":\s*"([^"]+)"/)[1],
    FIXED_NOW,
  );
});

test("the cassette fixture hash matches the fixture file on disk", () => {
  const cassette = loadCassette(CASSETTE_PATH);
  const actual = createHash("sha256").update(fs.readFileSync(FIXTURE_PATH)).digest("hex");
  assert.equal(cassette.fixture_hash, actual);
  assert.equal(
    fs.readFileSync(path.join(CASSETTES_DIR, "TRA-001-exact-trajectory", "fixture.sha256"), "utf8").trim(),
    actual,
  );
});

// ---------------------------------------------------------------------------
// Replay behavior
// ---------------------------------------------------------------------------

test("TRA-001 PASSES with its cassette, a fixed clock, and no network calls", (t) => {
  const root = tempRoot(t);
  const originalFetch = globalThis.fetch;
  globalThis.fetch = () => {
    throw new Error("network calls are forbidden in replay mode");
  };
  let result;
  try {
    result = run(CASE_IDS[0], { root, input: { steps: exactSteps() } });
  } finally {
    globalThis.fetch = originalFetch;
  }

  assert.equal(result.verdict, "PASS");
  assert.equal(result.scores.score, 1);
  assert.equal(result.cassette_version, 1);
  assert.equal(result.cassette_recorded_at, FIXED_NOW);
  assert.equal(result.fixture, FIXTURE_RELATIVE);
  assert.equal(result.fixture_hash, loadCassette(CASSETTE_PATH).fixture_hash);
  assert.equal(result.clock_source, "case-fixture");
  assert.equal(result.created_at, FIXED_NOW, "fixed clock must be injected from the fixture");
  assert.equal(result.divergence.matched, true);
  assert.deepEqual(result.reasons, []);
  const report = JSON.parse(fs.readFileSync(result.reportPath, "utf8"));
  assert.equal(report.verdict, "PASS");
  assert.equal(report.created_at, FIXED_NOW);
});

test("TRA-002 FAILS with a JSON-style diff showing amountCents 14500 -> 19000", (t) => {
  const root = tempRoot(t);
  const result = run(CASE_IDS[1], { root, input: { steps: mutatedAmountSteps() } });

  assert.equal(result.verdict, "FAIL");
  const reason = result.reasons.join("\n");
  assert.match(reason, /TRAJECTORY DIVERGENCE: first divergence/);
  assert.match(reason, /changed argument at step 1/);
  assert.match(reason, /amountCents/);
  assert.match(reason, /- steps\[1\]\.input\.amountCents: 14500/);
  assert.match(reason, /\+ steps\[1\]\.input\.amountCents: 19000/);
  assert.equal(result.divergence.first.kind, "changed_argument");
  // The grader itself passes; divergence alone drives the FAIL.
  assert.equal(result.scores.score, 1);
  const report = JSON.parse(fs.readFileSync(result.reportPath, "utf8"));
  assert.equal(report.verdict, "FAIL");
  assert.equal(report.divergence.first.kind, "changed_argument");
});

test("TRA-003 FAILS naming the unused recorded step", (t) => {
  const root = tempRoot(t);
  const result = run(CASE_IDS[2], { root, input: { steps: removedStepInput() } });

  assert.equal(result.verdict, "FAIL");
  const reason = result.reasons.join("\n");
  assert.match(reason, /unused recorded step at index 1/);
  assert.match(reason, /issue_refund/);
  assert.match(reason, /shorter trajectory: observed 2 step\(s\), recorded 3/);
  assert.equal(result.divergence.first.kind, "unused_step");
  const report = JSON.parse(fs.readFileSync(result.reportPath, "utf8"));
  assert.equal(report.verdict, "FAIL");
});

test("replay with a cassette but no observed steps FAILS clearly instead of faking a PASS", (t) => {
  const root = tempRoot(t);
  const result = run(CASE_IDS[0], { root });
  assert.equal(result.verdict, "FAIL");
  assert.ok(
    result.reasons.some((reason) => reason.includes("missing observed trajectory")),
    `expected a missing-observed-trajectory reason, got ${JSON.stringify(result.reasons)}`,
  );
});

test("record, hybrid, and live are explicit non-implemented FAILs", (t) => {
  const root = tempRoot(t);
  for (const mode of ["record", "hybrid", "live"]) {
    const result = run(CASE_IDS[0], { root, mode, input: { steps: exactSteps() } });
    assert.equal(result.verdict, "FAIL", `${mode} must not fake a PASS`);
    const reason = result.reasons.join("\n");
    assert.match(reason, /not implemented yet/);
    assert.match(reason, /no network, model, or tool calls were made/);
    assert.match(reason, new RegExp(mode));
  }
});

test("an unknown cassette version fails loudly through the runner", (t) => {
  const root = tempRoot(t);
  const cassettesDir = path.join(root, "cassettes");
  const caseDir = path.join(cassettesDir, CASE_IDS[0]);
  fs.mkdirSync(caseDir, { recursive: true });
  const future = loadCassette(CASSETTE_PATH);
  future.version = 2;
  fs.writeFileSync(path.join(caseDir, "cassette.json"), JSON.stringify(future, null, 2));

  const result = run(CASE_IDS[0], {
    root,
    cassettesDir,
    input: { steps: exactSteps() },
  });
  assert.equal(result.verdict, "FAIL");
  assert.ok(
    result.reasons.some((reason) => reason.includes("UnsupportedCassetteVersionError")),
    `expected a named version error, got ${JSON.stringify(result.reasons)}`,
  );
});

test("a cassette with a mismatched fixture hash FAILS the case", (t) => {
  const root = tempRoot(t);
  const cassettesDir = path.join(root, "cassettes");
  const caseDir = path.join(cassettesDir, CASE_IDS[0]);
  fs.mkdirSync(caseDir, { recursive: true });
  const tampered = loadCassette(CASSETTE_PATH);
  tampered.fixture_hash = "f".repeat(64);
  fs.writeFileSync(path.join(caseDir, "cassette.json"), JSON.stringify(tampered, null, 2));

  const result = run(CASE_IDS[0], {
    root,
    cassettesDir,
    input: { steps: exactSteps() },
  });
  assert.equal(result.verdict, "FAIL");
  assert.ok(result.reasons.some((reason) => reason.includes("fixture hash mismatch")));
});
