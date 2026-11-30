import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import {
  CASSETTE_VERSION,
  CassetteError,
  UnsupportedCassetteVersionError,
  compareTrajectories,
  jsonDiff,
  loadCassette,
  parseCassette,
  validateCassette,
} from "./cassette.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const CASSETTE_PATH = path.join(
  EVAL_ROOT,
  "cassettes",
  "TRA-001-exact-trajectory",
  "cassette.json",
);
const FIXTURE_PATH = path.join(EVAL_ROOT, "fixtures", "trajectory", "fixed-clock.json");
const HASH_PATH = path.join(
  EVAL_ROOT,
  "cassettes",
  "TRA-001-exact-trajectory",
  "fixture.sha256",
);

function step(tool, input, overrides = {}) {
  return {
    tool,
    input,
    output: { ok: true },
    status: "ok",
    latency_ms: 10,
    side_effect: "read",
    ...overrides,
  };
}

function sampleCassette(steps) {
  return {
    version: CASSETTE_VERSION,
    model_pin: "${PHOENIX_MODEL_PIN}",
    recorded_at: "2026-11-30T00:00:00.000Z",
    fixture_hash: "0".repeat(64),
    steps,
  };
}

function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

// ---------------------------------------------------------------------------
// Cassette schema v1
// ---------------------------------------------------------------------------

test("the committed cassette is valid v1 and pins the fixture hash", () => {
  const cassette = loadCassette(CASSETTE_PATH);
  assert.equal(cassette.version, 1);
  assert.equal(cassette.model_pin, "${PHOENIX_MODEL_PIN}");
  assert.equal(cassette.recorded_at, "2026-11-30T00:00:00.000Z");
  assert.equal(cassette.steps.length, 3);
  const expected = fs
    .readFileSync(HASH_PATH, "utf8")
    .trim();
  assert.match(expected, /^[0-9a-f]{64}$/);
  assert.equal(cassette.fixture_hash, expected);
});

test("validateCassette accepts a complete v1 object", () => {
  const cassette = sampleCassette([step("get_order", { orderId: "o-1" })]);
  assert.equal(validateCassette(cassette), cassette);
});

test("validateCassette rejects an unknown version with a named error", () => {
  const future = sampleCassette([]);
  future.version = 2;
  assert.throws(
    () => validateCassette(future),
    (error) => {
      assert.equal(error.name, "UnsupportedCassetteVersionError");
      assert.ok(error instanceof UnsupportedCassetteVersionError);
      assert.match(error.message, /unsupported cassette version 2/);
      return true;
    },
  );
  assert.throws(
    () => parseCassette(JSON.stringify({ ...sampleCassette([]), version: 0 })),
    UnsupportedCassetteVersionError,
  );
});

test("validateCassette rejects malformed steps and metadata", () => {
  const base = sampleCassette([step("get_order", {})]);
  const missingField = copy(base);
  delete missingField.steps[0].side_effect;
  assert.throws(() => validateCassette(missingField), /steps\[0\]\.side_effect is required/);

  const badSideEffect = copy(base);
  badSideEffect.steps[0].side_effect = "maybe";
  assert.throws(() => validateCassette(badSideEffect), /side_effect must be one of/);

  const badLatency = copy(base);
  badLatency.steps[0].latency_ms = -1;
  assert.throws(() => validateCassette(badLatency), /latency_ms must be a finite number >= 0/);

  const badHash = copy(base);
  badHash.fixture_hash = "not-a-hash";
  assert.throws(() => validateCassette(badHash), /64-character hex sha256/);

  assert.throws(() => parseCassette("{not json"), CassetteError);
});

test("loadCassette fails loudly for a missing file", () => {
  const root = fs.mkdtempSync(path.join(tmpdir(), "phoenix-cassette-"));
  try {
    assert.throws(
      () => loadCassette(path.join(root, "nope.json")),
      /cannot read cassette/,
    );
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------------------
// JSON diff
// ---------------------------------------------------------------------------

test("jsonDiff emits -old/+new lines with a field path and ignores key order", () => {
  const oldValue = { amountCents: 14500, currency: "USD", orderId: "o-1" };
  const newValue = { orderId: "o-1", currency: "USD", amountCents: 19000 };
  assert.deepEqual(jsonDiff(oldValue, newValue, "steps[1].input"), [
    "- steps[1].input.amountCents: 14500",
    "+ steps[1].input.amountCents: 19000",
  ]);
  assert.deepEqual(jsonDiff(oldValue, copy(oldValue), "x"), []);
});

// ---------------------------------------------------------------------------
// Trajectory divergence
// ---------------------------------------------------------------------------

function threeSteps() {
  return [
    step("get_order", { orderId: "o-1" }),
    step("issue_refund", { amountCents: 14500, orderId: "o-1" }, { side_effect: "write" }),
    step("notify_customer", { orderId: "o-1" }, { side_effect: "write" }),
  ];
}

test("compareTrajectories matches an unchanged trajectory exactly", () => {
  const recorded = threeSteps();
  const result = compareTrajectories(recorded, copy(recorded));
  assert.equal(result.matched, true);
  assert.equal(result.first, null);
  assert.equal(result.diffText, "trajectory matches cassette exactly");
});

test("compareTrajectories detects a changed argument with JSON-style diff", () => {
  const recorded = threeSteps();
  const observed = copy(recorded);
  observed[1].input.amountCents = 19000;
  const result = compareTrajectories(recorded, observed);
  assert.equal(result.matched, false);
  assert.equal(result.first.kind, "changed_argument");
  assert.match(result.diffText, /first divergence: changed argument at step 1/);
  assert.match(result.diffText, /- steps\[1\]\.input\.amountCents: 14500/);
  assert.match(result.diffText, /\+ steps\[1\]\.input\.amountCents: 19000/);
});

test("compareTrajectories detects a changed tool name", () => {
  const recorded = threeSteps();
  const observed = copy(recorded);
  observed[0].tool = "delete_order";
  const result = compareTrajectories(recorded, observed);
  assert.equal(result.matched, false);
  assert.equal(result.first.kind, "changed_tool");
  assert.match(result.diffText, /changed tool at step 0: recorded get_order, observed delete_order/);
  assert.match(result.diffText, /- steps\[0\]\.tool: "get_order"/);
  assert.match(result.diffText, /\+ steps\[0\]\.tool: "delete_order"/);
});

test("compareTrajectories detects a removed step as unused plus a shorter trajectory", () => {
  const recorded = threeSteps();
  const observed = [copy(recorded[0]), copy(recorded[2])];
  const result = compareTrajectories(recorded, observed);
  assert.equal(result.matched, false);
  assert.equal(result.first.kind, "unused_step");
  assert.match(result.diffText, /unused recorded step at index 1 \(tool issue_refund\)/);
  assert.ok(result.divergences.some((item) => item.kind === "shorter_trajectory"));
});

test("compareTrajectories detects an extra step and a longer trajectory", () => {
  const recorded = threeSteps();
  const observed = [...copy(recorded), step("send_email", { to: "x" })];
  const result = compareTrajectories(recorded, observed);
  assert.equal(result.matched, false);
  assert.ok(result.divergences.some((item) => item.kind === "extra_step"));
  assert.ok(result.divergences.some((item) => item.kind === "longer_trajectory"));
  assert.match(result.diffText, /first divergence: extra step at index 3/);
});

test("compareTrajectories detects changed output, status, and side effects", () => {
  const recorded = threeSteps();
  const observed = copy(recorded);
  observed[0].output = { ok: false };
  observed[1].status = "error";
  observed[2].side_effect = "none";
  const result = compareTrajectories(recorded, observed);
  assert.equal(result.matched, false);
  const kinds = result.divergences.map((item) => item.kind);
  assert.ok(kinds.includes("changed_output"));
  assert.ok(kinds.includes("changed_status"));
  assert.ok(kinds.includes("changed_side_effect"));
});

test("the fixture file is readable and its hash matches the pinned sha256", () => {
  const expected = fs.readFileSync(HASH_PATH, "utf8").trim();
  const actual = createHash("sha256").update(fs.readFileSync(FIXTURE_PATH)).digest("hex");
  assert.equal(actual, expected);
});
