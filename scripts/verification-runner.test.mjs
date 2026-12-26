import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { buildPlan, parseOptions, runStep, summarize, terminateOwnedTree, testTotals } from "./verify-production.mjs";

const WORKFLOW = join(dirname(fileURLToPath(import.meta.url)), "..", ".github", "workflows", "production-verification.yml");

function workflowStep(name) {
  const workflow = readFileSync(WORKFLOW, "utf8");
  const marker = `      - name: ${name}`;
  const start = workflow.indexOf(marker);
  assert.notEqual(start, -1, `the production verification workflow must keep the step "${name}"`);
  const next = workflow.indexOf("\n      - name: ", start + marker.length);
  return { start, text: workflow.slice(start, next === -1 ? undefined : next) };
}

function directory(t) {
  const path = mkdtempSync(join(tmpdir(), "phoenix-verification-test-"));
  t.after(() => rmSync(path, { recursive: true, force: true }));
  return path;
}

test("options refuse unknown scopes, ambiguous flags, and unbounded timeouts", () => {
  assert.equal(parseOptions([]).scope, "inventory");
  assert.throws(() => parseOptions(["--scope", "all"]), /Scope/);
  assert.throws(() => parseOptions(["--timeout-seconds", "0"]), /Timeout/);
  assert.throws(() => parseOptions(["--timeout-seconds", "9000"]), /Timeout/);
  assert.throws(() => parseOptions(["--scope"]), /Missing/);
  assert.throws(() => parseOptions(["--scope", "core", "--scope", "inventory"]), /Duplicate/);
  assert.throws(() => parseOptions(["--shell", "unsafe"]), /Unknown/);
});

test("every Rust check has a single job and test binaries use one thread", () => {
  for (const scope of ["core", "recovery", "workspace"]) {
    for (const step of buildPlan({ scope }).filter((item) => item.program === "cargo")) {
      assert.deepEqual(step.args.slice(step.args.indexOf("-j"), step.args.indexOf("-j") + 2), ["-j", "1"]);
      assert.ok(step.args.includes("--locked"));
      if (step.args[0] === "test") assert.ok(step.args.includes("--test-threads=1"));
    }
  }
});

test("recovery verification lists its external storage regression targets", () => {
  const steps = buildPlan({ scope: "recovery" });
  assert.deepEqual(steps.filter((step) => step.program === "cargo").map((step) => step.id), [
    "isolated-storage-regressions",
    "isolated-backup-restore",
  ]);
  assert.ok(steps.every((step) => !step.args.includes("--features")));
});

test("frontend batches include nested/extra suites explicitly without a build or server", () => {
  const tests = ["src/lib/example.test.mjs", "src/lib/phoenix/phoenix.test.mjs", "tests/branding.test.mjs"];
  const plan = buildPlan({ scope: "frontend-unit", inventory: { frontend: { tests: tests.map((file) => ({ file })) } } });
  const frontend = plan.filter((item) => item.id.startsWith("frontend-unit"));
  assert.equal(frontend.length, 1);
  assert.ok(frontend[0].args.some((item) => item.endsWith(join("phoenix", "phoenix.test.mjs"))));
  assert.ok(frontend[0].args.includes("--test-concurrency=1"));
  assert.ok(plan.every((item) => !item.args.includes("serve") && !item.args.includes("build")));
  assert.throws(() => buildPlan({ scope: "frontend-unit", inventory: { frontend: { tests: [{ file: "../../outside.test.mjs" }] } } }), /boundary/);
});

test("compilation is not fabricated as a zero-test pass; ignored tests remain visible", () => {
  assert.equal(testTotals("Finished check profile"), null);
  assert.deepEqual(testTotals("test result: ok. 4 passed; 0 failed; 3 ignored; 0 measured;"), { passed: 4, failed: 0, skipped: 3 });
  assert.deepEqual(testTotals("# tests 5\n# pass 4\n# fail 0\n# cancelled 0\n# skipped 1\n"), { passed: 4, failed: 0, skipped: 1, cancelled: 0 });
});

test("a successful scope never certifies production and changed inputs invalidate evidence", () => {
  const before = { source_state: { head: "same" }, verification_input_fingerprint: "a", unverified_release_gates: ["E2E"] };
  const checks = [{ status: "passed" }];
  const passed = summarize({ before, after: before, checks, scope: "inventory" });
  assert.equal(passed.scope_passed, true);
  assert.equal(passed.production_ready, false);
  assert.deepEqual(passed.unverified_release_gates, ["E2E"]);
  assert.equal(summarize({ before, after: { ...before, verification_input_fingerprint: "b" }, checks }).scope_passed, false);
  assert.equal(summarize({ before, after: before, checks: [] }).scope_passed, false);
  assert.equal(summarize({ before: {}, after: {}, checks }).scope_passed, false);
});

test("a failing child returns a recorded failure and preserves separate logs", async (t) => {
  const path = directory(t);
  const result = await runStep({ id: "failing-child", program: process.execPath,
    args: ["-e", "console.log('fixture stdout'); console.error('fixture stderr'); process.exitCode = 7"], cwd: path }, path);
  assert.equal(result.status, "failed");
  assert.equal(result.exit_code, 7);
  assert.match(readFileSync(result.stdout_log, "utf8"), /fixture stdout/);
  assert.match(readFileSync(result.stderr_log, "utf8"), /fixture stderr/);
});

test("a missing executable cannot be reported as successful", async (t) => {
  const path = directory(t);
  const result = await runStep({ id: "missing-child", program: join(path, "not-an-executable"), args: [], cwd: path }, path);
  assert.equal(result.status, "failed");
  assert.equal(result.spawn_error, "ENOENT");
});

test("a zero-exit test command without recognizable results stays unverified", async (t) => {
  const path = directory(t);
  const result = await runStep({ id: "unknown-results", kind: "test", program: process.execPath,
    args: ["-e", "console.log('no test summary')"], cwd: path }, path);
  assert.equal(result.exit_code, 0);
  assert.equal(result.status, "output_unverified");
  assert.equal(result.test_totals, null);
});

test("a timeout terminates only the owned test child and cannot earn a pass", async (t) => {
  const path = directory(t);
  const result = await runStep({ id: "timed-child", program: process.execPath,
    args: ["-e", "setInterval(() => {}, 1000)"], cwd: path }, path, { timeoutSeconds: 1 });
  assert.equal(result.status, "timed_out");
  assert.equal(result.timed_out, true);
  assert.equal(result.cleanup_succeeded, true);
});

test("runStep streams live progress lines and periodic heartbeats when onProgress is provided", async (t) => {
  const path = directory(t);
  const events = [];
  const result = await runStep(
    {
      id: "progress-child",
      program: process.execPath,
      args: ["-e", "console.error('Documenting sample v0.1.0'); setTimeout(() => { console.log('Finished dev profile'); }, 180);"],
      cwd: path,
    },
    path,
    { heartbeatMs: 60, onProgress: (event) => events.push(event) },
  );
  assert.equal(result.status, "passed");
  assert.ok(events.some((event) => event.type === "line" && event.stream === "stderr" && event.line.includes("Documenting sample")));
  assert.ok(events.some((event) => event.type === "line" && event.stream === "stdout" && event.line.includes("Finished dev profile")));
  assert.ok(events.some((event) => event.type === "heartbeat"));
});

test("a missing step log marks log_write_failed and fails cleanly instead of throwing ENOENT", async (t) => {
  const path = directory(t);
  const removed = join(path, "vanishing-log.stdout.log");
  const result = await runStep(
    {
      id: "vanishing-log",
      program: process.execPath,
      args: ["-e", `const fs = require('node:fs'); try { fs.unlinkSync(${JSON.stringify(removed)}); } catch {} console.error('step failed'); process.exitCode = 1;`],
      cwd: path,
    },
    path,
  );
  assert.equal(result.status, "failed");
  assert.equal(result.exit_code, 1);
  assert.equal(result.log_write_failed, true);
  assert.equal(result.log_summaries_inspected, false);
});

test("an exited child PID is never reused as a tree-termination target", () => {
  let killed = false;
  const child = { pid: 123, exitCode: 0, signalCode: null, kill: () => { killed = true; } };
  assert.equal(terminateOwnedTree(child, { platform: "win32", windowsKill: () => { killed = true; } }), false);
  assert.equal(killed, false);
});

test("parent-only fallback termination does not claim descendant cleanup", () => {
  let parentStopped = false;
  const child = { pid: 123, exitCode: null, signalCode: null, kill: () => { parentStopped = true; return true; } };
  assert.equal(terminateOwnedTree(child, { platform: "win32", windowsKill: () => { throw new Error("tree stop unavailable"); } }), false);
  assert.equal(parentStopped, true);
});

test("db_tests_run_after_the_server_is_ready: SurrealDB readiness precedes nextest and the DB command is isolated", () => {
  const nextest = workflowStep("Complete declared workspace tests with nextest");
  for (const name of ["Install pinned SurrealDB (Linux)", "Install pinned SurrealDB (Windows)", "Verify the pinned SurrealDB starts and reports ready"]) {
    assert.ok(workflowStep(name).start < nextest.start, `${name} must run before the nextest step`);
  }
  // The gate and every flag stay intact.
  assert.match(nextest.text, /cargo nextest run --profile ci --workspace --locked -j 1/);
  // Windows: the DB-backed run goes through the isolated test-store wrapper.
  assert.match(nextest.text, /powershell\/tests\/Run-IsolatedDbTests\.ps1 -Command "cargo nextest run --profile ci --workspace --locked -j 1"/);
  // Non-Windows: the installed server is exported as the isolated test endpoint.
  assert.match(nextest.text, /PHOENIX_TEST_SURREAL_ENDPOINT/);
  assert.doesNotMatch(nextest.text, /continue-on-error|\|\| true/);
});
