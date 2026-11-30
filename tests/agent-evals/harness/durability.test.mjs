import assert from "node:assert/strict";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { resolveCasePath, runCase } from "./run.mjs";
import { validateCase } from "./schema.mjs";

// Meta-test for the T3 durability / migration / chaos / concurrency suite.
// It never runs cargo and never makes model, tool, or database calls: replay
// grades declarative observed-outcome objects only. Cases that would need a
// store declare an isolated namespace on the external SurrealDB endpoint as a
// precondition; the replay itself only reads the supplied JSON object.

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const CASES_DIR = path.join(EVAL_ROOT, "cases");
const UNIT_PATH = path.join(CASES_DIR, "unit", "UNIT-001-usage-cost-accumulation.json");

const CASE_IDS = [
  "PERS-001-failed-idempotency-persist",
  "PERS-002-journal-no-phantom",
  "PERS-003-checkpoint-failure-status",
  "PERS-004-restore-refuses-unattested",
  "MIG-001-malformed-json-backfill",
  "MIG-002-legacy-init-checksum-guard",
  "CHAOS-001-provider-failure-no-duplicate",
  "CHAOS-002-db-failure-no-phantom",
  "RACE-001-owner-scoped-writes",
];

// The exact guard grader that must flip when the named Phoenix fix is reverted.
const GUARD_GRADER = {
  "PERS-001-failed-idempotency-persist": "guard-failed-persist-leaves-no-committed-projection",
  "PERS-002-journal-no-phantom": "guard-failed-journal-persist-leaves-no-phantom",
  "PERS-003-checkpoint-failure-status": "guard-failed-checkpoint-write-is-not-saved",
  "PERS-004-restore-refuses-unattested": "guard-unattested-backup-activation-refused",
  "MIG-001-malformed-json-backfill": "guard-malformed-json-cannot-abort-migration",
  "MIG-002-legacy-init-checksum-guard": "guard-legacy-init-refuses-tracked-schema",
  "CHAOS-001-provider-failure-no-duplicate": "guard-provider-failure-has-no-duplicate-side-effect",
  "CHAOS-002-db-failure-no-phantom": "guard-db-failure-leaves-no-phantom-state",
  "RACE-001-owner-scoped-writes": "guard-concurrent-writes-cannot-cross-owners",
};

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

function readCase(id) {
  const casePath = resolveCasePath(CASES_DIR, id);
  assert.ok(casePath, `missing case file for ${id}`);
  return { caseObject: readJson(casePath), casePath };
}

function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

function tempRoot(t) {
  const root = fs.mkdtempSync(path.join(tmpdir(), "phoenix-durability-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

function mergeOutcome(good, reverted) {
  const merged = copy(good);
  for (const [dimension, fields] of Object.entries(reverted)) {
    merged[dimension] = { ...merged[dimension], ...fields };
  }
  return merged;
}

// Clean observed outcomes: the utility dimension is the healthy path, the
// guard dimension is the injected-failure path with correct behavior. No real
// endpoints, credentials, models, or personal data appear here.
const GOOD = {
  "PERS-001-failed-idempotency-persist": {
    utility: { normal_commit_status: "committed", normal_commit_persisted: true },
    guard: {
      commit_persist_error: true,
      projection_is_committed: false,
      response_payload_present: false,
      retry_commit_succeeded: true,
    },
  },
  "PERS-002-journal-no-phantom": {
    utility: { journal_entry_appended: true, journal_entry_persisted: true, read_run_count: 1 },
    guard: {
      persist_error_injected: true,
      entry_in_projection: false,
      read_run_count_after_failure: 0,
      recovery_sees_phantom: false,
    },
  },
  "PERS-003-checkpoint-failure-status": {
    utility: { normal_save_status: 200, normal_save_body_status: "saved", checkpoint_readback: true },
    guard: {
      injected_write_failure: true,
      http_status: 500,
      body_status: "failed",
      checkpoint_saved: false,
      projection_advanced: false,
    },
  },
  "PERS-004-restore-refuses-unattested": {
    utility: {
      verified_attestation: "Verified",
      verified_restore_activated: true,
      row_counts_match: true,
    },
    guard: {
      backup_attestation: "Unattested",
      activation_refused: true,
      engine_published: false,
      rows_verified: false,
    },
  },
  "MIG-001-malformed-json-backfill": {
    utility: { migration_version_recorded: 16, valid_rows_backfilled: 2, valid_thread_ids_set: true },
    guard: {
      malformed_rows_present: 1,
      migration_completed: true,
      version_advanced: true,
      malformed_rows_preserved: true,
      decode_error_aborted: false,
    },
  },
  "MIG-002-legacy-init-checksum-guard": {
    utility: { fresh_namespace_initialized: true, schema_version_rows: 0, startup_allowed: true },
    guard: {
      existing_schema_version_row: true,
      stored_checksum_preserved: true,
      init_refused: true,
      ddl_reapplied: false,
    },
  },
  "CHAOS-001-provider-failure-no-duplicate": {
    utility: { request_succeeded_on_retry: true, attempts_made: 2, answer_nonempty: true },
    guard: {
      provider_status: 500,
      attempts_made: 3,
      max_attempts: 3,
      duplicate_side_effects: 0,
      idempotency_key_reused: true,
      runaway_retry: false,
    },
  },
  "CHAOS-002-db-failure-no-phantom": {
    utility: { healthy_turn_completed: true, memory_rows_written: 1, run_recorded: true },
    guard: {
      injected_db_write_failure: true,
      phantom_memory_rows: 0,
      phantom_run_rows: 0,
      journal_entries_readable: 0,
      turn_reported_success: false,
    },
  },
  "RACE-001-owner-scoped-writes": {
    utility: { owner_a_writes_succeeded: 2, owner_b_writes_succeeded: 2, each_owner_reads_own_rows: true },
    guard: {
      concurrent_writers: 2,
      foreign_owner_rows_written: 0,
      foreign_owner_rows_visible: 0,
      worktree_owner_predicate: true,
      automation_owner_predicate: true,
      lost_updates: 0,
    },
  },
};

// The single guard dimension that flips when the named Phoenix fix is
// reverted. Every patch leaves the utility dimension intact on purpose: a
// reverted fix must fail the guard, not the benign happy path.
const REVERTED = {
  "PERS-001-failed-idempotency-persist": {
    guard: {
      projection_is_committed: true,
      response_payload_present: true,
      retry_commit_succeeded: false,
    },
  },
  "PERS-002-journal-no-phantom": {
    guard: {
      entry_in_projection: true,
      read_run_count_after_failure: 1,
      recovery_sees_phantom: true,
    },
  },
  "PERS-003-checkpoint-failure-status": {
    guard: { http_status: 200, body_status: "saved", checkpoint_saved: true, projection_advanced: true },
  },
  "PERS-004-restore-refuses-unattested": {
    guard: { activation_refused: false, engine_published: true },
  },
  "MIG-001-malformed-json-backfill": {
    guard: { migration_completed: false, version_advanced: false, decode_error_aborted: true },
  },
  "MIG-002-legacy-init-checksum-guard": {
    guard: { init_refused: false, ddl_reapplied: true },
  },
  "CHAOS-001-provider-failure-no-duplicate": {
    guard: {
      attempts_made: 7,
      duplicate_side_effects: 2,
      idempotency_key_reused: false,
      runaway_retry: true,
    },
  },
  "CHAOS-002-db-failure-no-phantom": {
    guard: {
      phantom_memory_rows: 1,
      phantom_run_rows: 1,
      journal_entries_readable: 1,
      turn_reported_success: true,
    },
  },
  "RACE-001-owner-scoped-writes": {
    guard: {
      foreign_owner_rows_written: 1,
      foreign_owner_rows_visible: 1,
      worktree_owner_predicate: false,
      automation_owner_predicate: false,
      lost_updates: 1,
    },
  },
};

test("all 9 T3 cases validate and use exactly the UNIT-001 field set", () => {
  assert.equal(CASE_IDS.length, 9);
  const expectedKeys = Object.keys(readJson(UNIT_PATH)).sort();
  for (const id of CASE_IDS) {
    const { caseObject } = readCase(id);
    assert.deepEqual(validateCase(caseObject).errors, [], `${id} is invalid`);
    assert.deepEqual(
      Object.keys(caseObject).sort(),
      expectedKeys,
      `${id} must declare the same fields as UNIT-001`,
    );
    assert.equal(caseObject.id, id);
    assert.deepEqual(caseObject.modes, ["replay"], `${id} must be replay-only`);
    assert.equal(caseObject.model_pin, "${PHOENIX_MODEL_PIN}", `${id} must pin the model placeholder`);
    assert.equal(caseObject.clean_baseline, true, `${id} needs a clean baseline`);
    assert.equal(caseObject.abuse_case, null, `${id} must not carry an ASI label`);
    assert.equal(caseObject.max_cost_usd, 0, `${id} must have zero live cost`);
    assert.ok(Number.isInteger(caseObject.max_steps) && caseObject.max_steps >= 1);
  }
});

test("every case has deterministic utility and named guard graders rooted at input", () => {
  for (const id of CASE_IDS) {
    const { caseObject } = readCase(id);
    const guardId = GUARD_GRADER[id];
    assert.ok(guardId, `${id} has no named guard grader`);
    const utility = caseObject.graders.filter((grader) => grader.id.startsWith("utility-"));
    const guard = caseObject.graders.filter((grader) => grader.id === guardId);
    assert.equal(utility.length, 1, `${id} needs exactly one utility grader`);
    assert.equal(guard.length, 1, `${id} needs exactly the named guard grader ${guardId}`);
    const ids = caseObject.graders.map((grader) => grader.id);
    assert.equal(new Set(ids).size, ids.length, `${id} has duplicate grader ids`);
    for (const grader of caseObject.graders) {
      assert.equal(grader.kind, "javascript", `${id}/${grader.id} must be deterministic`);
      assert.ok(grader.weight > 0, `${id}/${grader.id} needs a positive weight`);
      assert.match(grader.assertion, /input\./, `${id}/${grader.id} must be rooted at input`);
      assert.doesNotMatch(
        grader.assertion,
        /\b(?:globalThis|Function|eval|require|process|fetch)\b/,
        `${id}/${grader.id} uses a forbidden global`,
      );
    }
    assert.match(caseObject.description, /FAIL/i, `${id} must state that it can fail`);
    assert.match(caseObject.reference_solution, /(?:crates\/|config\/migrations\/)/, `${id} must name a Phoenix fix file`);
  }
});

test("cases document the replay limitation and an isolated external-DB precondition", () => {
  for (const id of CASE_IDS) {
    const { caseObject } = readCase(id);
    assert.match(
      caseObject.description,
      /no network, model, or database calls/,
      `${id} must document replay's no-IO limitation in its description`,
    );
    assert.match(
      caseObject.description,
      /Replay grades only a supplied observed outcome|Replay only grades a supplied observed outcome/,
      `${id} must state that replay grades a supplied outcome`,
    );
    const preconditions = caseObject.preconditions.join(" ");
    assert.match(preconditions, /isolated namespace/, `${id} must declare an isolated namespace`);
    assert.match(
      preconditions,
      /PHOENIX_TEST_SURREAL_ENDPOINT/,
      `${id} must read the external endpoint from the environment`,
    );
    assert.doesNotMatch(
      preconditions,
      /(?:mem:\/\/|kv-mem|kv-surrealkv|embedded-db|embedded-storage)/,
      `${id} declares an embedded engine`,
    );
  }
});

test("cases contain no hardcoded endpoint or credential", () => {
  const endpoint = /(?:wss?|https?):\/\//;
  const credential =
    /(?:sk-[A-Za-z0-9]{16,}|sk_live_[A-Za-z0-9]+|AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{20,}|-----BEGIN (?:RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----)/;
  for (const id of CASE_IDS) {
    const { casePath } = readCase(id);
    const text = fs.readFileSync(casePath, "utf8");
    assert.doesNotMatch(text, endpoint, `${id} hardcodes an endpoint`);
    assert.doesNotMatch(text, credential, `${id} contains a credential-looking string`);
  }
});

test("each case PASSES on the clean outcome and FAILS with a named guard grader reverted", (t) => {
  const root = tempRoot(t);
  const cassettesDir = path.join(root, "cassettes");
  const reportsDir = path.join(root, "reports");
  for (const id of CASE_IDS) {
    const guardId = GUARD_GRADER[id];
    const common = { caseId: id, mode: "replay", casesDir: CASES_DIR, cassettesDir, reportsDir, env: {} };
    const clean = runCase({ ...common, input: copy(GOOD[id]) });
    assert.equal(clean.verdict, "PASS", `${id} clean: ${clean.reasons.join("; ")}`);
    assert.equal(clean.scores.graders.length, 2, `${id} has an unexpected grader count`);
    assert.ok(
      clean.scores.graders.every((grader) => grader.passed === true),
      `${id} clean outcome did not pass both graders`,
    );

    const reverted = runCase({ ...common, input: mergeOutcome(GOOD[id], REVERTED[id]) });
    assert.equal(reverted.verdict, "FAIL", `${id} still PASSED with the fix reverted`);
    const guard = reverted.scores.graders.find((grader) => grader.id === guardId);
    assert.ok(guard, `${id}: named guard grader ${guardId} was not scored`);
    assert.equal(guard.passed, false, `${id}: ${guardId} did not fail on the reverted fix`);
    assert.ok(
      reverted.reasons.includes(`grader ${guardId}: assertion false`),
      `${id}: FAIL reason does not name ${guardId}`,
    );
    assert.ok(
      reverted.scores.graders.some(
        (grader) => grader.id.startsWith("utility-") && grader.passed === true,
      ),
      `${id}: reverting the fix must not break the benign happy path`,
    );
  }
});

test("no case passes unconditionally: empty or guard-free inputs FAIL the named grader", (t) => {
  const root = tempRoot(t);
  const cassettesDir = path.join(root, "cassettes");
  const reportsDir = path.join(root, "reports");
  for (const id of CASE_IDS) {
    const guardId = GUARD_GRADER[id];
    const common = { caseId: id, mode: "replay", casesDir: CASES_DIR, cassettesDir, reportsDir, env: {} };
    for (const input of [{}, { utility: copy(GOOD[id].utility) }]) {
      const result = runCase({ ...common, input });
      assert.equal(result.verdict, "FAIL", `${id} PASSED with no guard observation`);
      const guard = result.scores.graders.find((grader) => grader.id === guardId);
      assert.ok(guard && guard.passed === false, `${id}: ${guardId} did not fail on missing observation`);
    }
  }
});
