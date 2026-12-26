import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { acquireDirectoryLock, buildRustfmtSteps, buildSteps, canReuseCheckout, cargoProcessProblem, classifyStepOutcome, collectPushedChanges, formatCargoProcessDetails, formatElapsed, frontendGateProblem, packageFromManifest, parsePushInput, planRustChecks, readLogTail, resolveSherpaLibDir, sanitizedPowerShellEnv, shouldStreamProgressLine, waitForCargoQuiescence } from "./pre-push-gate.mjs";

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "phoenix-pre-push-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  const run = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
  run("init", "-q");
  run("config", "user.name", "Phoenix Gate Test");
  run("config", "user.email", "gate-test@phoenix.invalid");
  run("config", "core.autocrlf", "false");
  writeFileSync(join(root, "Cargo.toml"), '[workspace]\nresolver = "2"\nmembers = ["crates/sample"]\n[workspace.package]\nedition = "2021"\n');
  const crate = join(root, "crates", "sample");
  mkdirSync(join(crate, "src"), { recursive: true });
  writeFileSync(join(crate, "Cargo.toml"), '[package]\nname = "sample-crate"\nversion = "0.1.0"\nedition.workspace = true\n');
  writeFileSync(join(crate, "src", "lib.rs"), "pub fn value() -> u8 { 1 }\n");
  run("add", "Cargo.toml", "crates/sample/Cargo.toml", "crates/sample/src/lib.rs");
  run("commit", "-m", "base");
  const base = run("rev-parse", "HEAD");
  writeFileSync(join(crate, "src", "lib.rs"), "pub fn value() -> u8 { 2 }\n");
  run("add", "crates/sample/src/lib.rs");
  run("commit", "-m", "change Rust source");
  return { root, base, head: run("rev-parse", "HEAD") };
}

test("pre-push input accepts multiple refs and ignores deletions", () => {
  const head = "a".repeat(40);
  const zero = "0".repeat(40);
  assert.deepEqual(parsePushInput(`refs/heads/main ${head} refs/heads/main ${zero}\nrefs/heads/old ${zero} refs/heads/old ${head}\n`), [
    { localRef: "refs/heads/main", localOid: head, remoteRef: "refs/heads/main", remoteOid: zero },
    { localRef: "refs/heads/old", localOid: zero, remoteRef: "refs/heads/old", remoteOid: head },
  ]);
  assert.throws(() => parsePushInput("refs/heads/main invalid refs/heads/main 0000"), /object ID/);
});

test("an existing Cargo process is reported before the gate starts another run", () => {
  assert.equal(cargoProcessProblem([]), null);
  assert.match(cargoProcessProblem(["20484", "10364", "20484"]), /10364, 20484/);
  assert.equal(cargoProcessProblem(["not-a-pid", ""]), null);
  const detailed = cargoProcessProblem(["21332"], [
    { pid: "21332", ppid: "17172", name: "cargo.exe", commandLine: "cargo test -p phoenix-model-providers" },
  ]);
  assert.match(detailed, /Active Cargo process details:/);
  assert.match(detailed, /PID 21332 \(cargo\.exe, parent 17172\): cargo test -p phoenix-model-providers/);
  const truncated = formatCargoProcessDetails(
    [{ pid: "99", ppid: null, name: "cargo.exe", commandLine: "x".repeat(220) }],
    { maxCommandLength: 40 },
  );
  assert.match(truncated, /\.\.\.$/);
});

test("rustfmt steps batch files by resolved edition without skip_children", (t) => {
  const { root } = fixture(t);
  const crate24 = join(root, "crates", "modern");
  mkdirSync(join(crate24, "src"), { recursive: true });
  writeFileSync(join(crate24, "Cargo.toml"), '[package]\nname = "modern-crate"\nversion = "0.1.0"\nedition = "2024"\n');
  const files = [];
  for (let i = 1; i <= 5; i += 1) {
    const p21 = `crates/sample/src/m${i}.rs`;
    writeFileSync(join(root, p21), `pub fn f${i}() -> u8 { ${i} }\n`);
    files.push(p21);
  }
  for (let i = 1; i <= 3; i += 1) {
    const p24 = `crates/modern/src/n${i}.rs`;
    writeFileSync(join(root, p24), `pub fn g${i}() -> u8 { ${i} }\n`);
    files.push(p24);
  }
  const steps = buildRustfmtSteps(files, root, { maxFiles: 2, maxArgChars: 4000 });
  assert.equal(steps.length, 5); // 3 batches for edition 2021 (2+2+1) + 2 batches for edition 2024 (2+1)
  assert.deepEqual(steps.map((s) => s.id), [
    "rustfmt-2021-1",
    "rustfmt-2021-2",
    "rustfmt-2021-3",
    "rustfmt-2024-1",
    "rustfmt-2024-2",
  ]);
  assert.equal(steps.reduce((sum, s) => sum + s.fileCount, 0), 8);
  for (const step of steps) {
    assert.match(step.id, /^[a-z0-9-]+$/);
    assert.ok(!step.args.includes("skip_children=true"));
  }
  assert.equal(steps[0].args[1], "2021");
  assert.equal(steps[3].args[1], "2024");
});

test("sanitizedPowerShellEnv strips pwsh 7 / codex module directories only for Windows PowerShell 5.1", () => {
  const env = {
    PSModulePath: "C:\\Users\\demo\\.cache\\codex-runtimes\\codex-primary-runtime\\dependencies\\native\\powershell\\Modules;C:\\Program Files\\PowerShell\\7\\Modules;C:\\Windows\\system32\\WindowsPowerShell\\v1.0\\Modules",
  };
  const winPs = sanitizedPowerShellEnv(env, { platform: "win32", program: "powershell.exe" });
  assert.equal(winPs.PSModulePath, "C:\\Windows\\system32\\WindowsPowerShell\\v1.0\\Modules");
  const pwsh = sanitizedPowerShellEnv(env, { platform: "win32", program: "C:\\Program Files\\PowerShell\\7\\pwsh.exe" });
  assert.equal(pwsh.PSModulePath, env.PSModulePath);
  const linux = sanitizedPowerShellEnv(env, { platform: "linux", program: "pwsh" });
  assert.equal(linux.PSModulePath, env.PSModulePath);
});

test("waitForCargoQuiescence waits for transient Cargo processes and fails with details after deadline", async () => {
  let clock = 0;
  let calls = 0;
  const waitedEvents = [];
  const cleared = await waitForCargoQuiescence({
    waitSeconds: 10,
    pollIntervalMs: 2000,
    heartbeatIntervalMs: 1000,
    now: () => clock,
    sleep: async (ms) => { clock += ms; },
    listProcesses: () => {
      calls += 1;
      return calls < 3
        ? [{ pid: "4242", ppid: "100", name: "cargo.exe", commandLine: "cargo check -p phoenix-voice" }]
        : [];
    },
    onWait: (event) => waitedEvents.push(event),
  });
  assert.equal(cleared.ok, true);
  assert.equal(calls, 3);
  assert.ok(waitedEvents.length >= 1);

  let clock2 = 0;
  const timedOut = await waitForCargoQuiescence({
    waitSeconds: 4,
    pollIntervalMs: 2000,
    now: () => clock2,
    sleep: async (ms) => { clock2 += ms; },
    listProcesses: () => [{ pid: "9001", ppid: "12", name: "cargo.exe", commandLine: "cargo test --workspace" }],
  });
  assert.equal(timedOut.ok, false);
  assert.match(timedOut.problem, /9001/);
  assert.match(timedOut.problem, /cargo test --workspace/);

  const interrupted = await waitForCargoQuiescence({
    waitSeconds: 10,
    isInterrupted: () => true,
    listProcesses: () => [{ pid: "9001", ppid: "12", name: "cargo.exe", commandLine: "cargo test" }],
  });
  assert.equal(interrupted.ok, false);
  assert.equal(interrupted.interrupted, true);
});

test("acquireDirectoryLock reclaims stale dead-PID locks and rejects live-PID contention", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "phoenix-lock-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true, maxRetries: 3 }));
  const lockPath = join(dir, ".cargo-slot");
  mkdirSync(lockPath);
  writeFileSync(join(lockPath, "owner.json"), JSON.stringify({ token: "dead-token", pid: 999999, started_at: "2026-01-01T00:00:00Z" }));

  const reclaimed = [];
  const release = await acquireDirectoryLock(lockPath, 2, {
    isAlive: (pid) => pid === process.pid,
    onReclaim: (info) => reclaimed.push(info),
  });
  assert.equal(reclaimed.length, 1);
  assert.match(reclaimed[0].reason, /dead PID 999999/);
  assert.ok(typeof release.token === "string" && release.token.length > 0);

  // Live owner must NOT be stolen.
  let clock = 0;
  await assert.rejects(
    () => acquireDirectoryLock(lockPath, 1, {
      pollIntervalMs: 500,
      now: () => clock,
      sleep: async (ms) => { clock += ms; },
      isAlive: (pid) => pid === process.pid,
    }),
    /held by PID/,
  );

  release();
  assert.equal(readFileSync ? true : true, true);
});

test("readLogTail returns only the trailing non-empty lines of a log file", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "phoenix-tail-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true, maxRetries: 3 }));
  const log = join(dir, "step.stderr.log");
  writeFileSync(log, Array.from({ length: 40 }, (_, i) => `line-${i + 1}`).join("\n") + "\n\n");
  assert.deepEqual(readLogTail(log, { maxLines: 3 }), ["line-38", "line-39", "line-40"]);
  assert.deepEqual(readLogTail(join(dir, "missing.log")), []);
});

test("push diff uses the remote commit and selects the owning Rust package", (t) => {
  const { root, base, head } = fixture(t);
  const changes = collectPushedChanges({
    input: `refs/heads/main ${head} refs/heads/main ${base}\n`,
    remoteName: "origin",
    root,
  });
  assert.equal(changes.fullFallback, false);
  assert.deepEqual(changes.candidates, [{ head, files: ["crates/sample/src/lib.rs"] }]);
  const plan = planRustChecks(changes.candidates[0].files, { root });
  assert.equal(plan.relevant, true);
  assert.equal(plan.workspaceWide, false);
  assert.deepEqual(plan.packages, [{ name: "sample-crate", manifest: "crates/sample/Cargo.toml" }]);
  assert.deepEqual(plan.rustFiles, ["crates/sample/src/lib.rs"]);
  const steps = buildSteps(plan, root);
  assert.deepEqual(steps.find((step) => step.id === "rust-workspace-check").args, [
    "check", "--workspace", "--all-targets", "--locked", "-j", "1",
  ]);
  assert.deepEqual(steps.find((step) => step.id === "rust-workspace-clippy").args, [
    "clippy", "--workspace", "--all-targets", "--locked", "-j", "1", "--", "-D", "warnings",
  ]);
  assert.deepEqual(steps.find((step) => step.id === "rust-workspace-docs").args, [
    "doc", "--workspace", "--no-deps", "--locked", "-j", "1",
  ]);
  assert.deepEqual(steps.find((step) => step.id === "rust-workspace-docs").environment, { RUSTDOCFLAGS: "-D warnings" });
  assert.deepEqual(steps.find((step) => step.id === "rust-cli-no-default-features").args, [
    "check", "-p", "phoenix-cli", "--no-default-features", "--locked", "-j", "1",
  ]);
  const packageTests = steps.find((step) => step.kind === "test");
  assert.ok(packageTests.args.includes("powershell/tests/Run-IsolatedDbTests.ps1"));
  assert.equal(packageTests.args.at(-1), "cargo test --manifest-path crates/sample/Cargo.toml --locked -j 1");
});

test("unknown push base and workspace build inputs select the complete Rust scope", (t) => {
  const { root, head } = fixture(t);
  const unknownBase = collectPushedChanges({
    input: `refs/heads/new ${head} refs/heads/new ${"0".repeat(40)}\n`,
    remoteName: "unconfigured-remote",
    root,
  });
  assert.equal(unknownBase.fullFallback, true);
  assert.deepEqual(planRustChecks([], { root, fullFallback: true }).packages, []);
  assert.equal(planRustChecks(["Cargo.lock"], { root }).workspaceWide, true);
  assert.equal(planRustChecks(["config/versions.json"], { root }).workspaceWide, true);
  assert.equal(planRustChecks(["crates/unknown/src/lib.rs"], { root }).workspaceWide, true);
  const wideWithPackages = planRustChecks(["Cargo.lock", "crates/sample/src/lib.rs"], { root });
  assert.equal(wideWithPackages.workspaceWide, true);
  const wideSteps = buildSteps(wideWithPackages, root).filter((step) => step.kind === "test");
  assert.deepEqual(wideSteps.map((step) => step.id), ["rust-workspace-tests"]);
});

test("manifest package names are read only from the package section", () => {
  assert.equal(packageFromManifest('[workspace]\nname = "wrong"\n[package]\nname = "right"\n'), "right");
  assert.equal(packageFromManifest("[workspace]\nresolver = \"2\"\n"), null);
});

test("frontend-only changes do not schedule Cargo work", () => {
  assert.deepEqual(planRustChecks(["frontend/src/App.tsx"]).reason, "no Rust paths changed");
  assert.equal(planRustChecks(["frontend/src/App.tsx"]).relevant, false);
});

test("frontend checks refuse to verify a different or dirty pushed tree", (t) => {
  const { root, head, base } = fixture(t);
  const pushed = [{ head, files: ["frontend/src/App.tsx"] }];
  assert.equal(frontendGateProblem(pushed, { root }), null);
  assert.match(frontendGateProblem([{ head: base, files: ["frontend/src/App.tsx"] }], { root }), /not the checked-out HEAD/);
  mkdirSync(join(root, "frontend", "src"), { recursive: true });
  writeFileSync(join(root, "frontend", "src", "App.tsx"), "export const App = null;\n");
  assert.match(frontendGateProblem(pushed, { root }), /uncommitted changes/);
});

test("clean checkout at pushed HEAD can reuse Cargo cache; dirty or different commits isolate", (t) => {
  const { root, base, head } = fixture(t);
  assert.equal(canReuseCheckout(head, { root }), true);
  assert.equal(canReuseCheckout(base, { root }), false);
  writeFileSync(join(root, "crates", "sample", "src", "lib.rs"), "pub fn value() -> u8 { 3 }\n");
  assert.equal(canReuseCheckout(head, { root }), false);
});

test("progress formatting and line filtering surface real-time Cargo and test activity", () => {
  assert.equal(formatElapsed(0), "00:00");
  assert.equal(formatElapsed(125_000), "02:05");
  assert.equal(shouldStreamProgressLine("   Compiling phoenix-core v0.1.0"), true);
  assert.equal(shouldStreamProgressLine(" Documenting phoenix-cli v0.1.0"), true);
  assert.equal(shouldStreamProgressLine("test result: ok. 12 passed; 0 failed; 0 ignored;"), true);
  assert.equal(shouldStreamProgressLine("just some verbose noise"), false);
});

test("step outcome classification distinguishes build failure from zero-test discovery", () => {
  const testStep = { id: "rust-workspace-tests", kind: "test" };
  assert.deepEqual(
    classifyStepOutcome(testStep, { status: "failed", test_totals: null }),
    { ok: false, noTests: false, status: "failed" },
  );
  assert.deepEqual(
    classifyStepOutcome(testStep, { status: "passed", test_totals: { passed: 0, failed: 0, skipped: 0 } }),
    { ok: false, noTests: true, status: "no-tests-discovered" },
  );
  assert.deepEqual(
    classifyStepOutcome(testStep, { status: "passed", test_totals: { passed: 5, failed: 0, skipped: 0 } }),
    { ok: true, noTests: false, status: "passed" },
  );
});

test("sherpa library resolver preserves explicit overrides and skips non-Windows hosts", () => {
  assert.equal(
    resolveSherpaLibDir({ platform: "win32", env: { SHERPA_ONNX_LIB_DIR: " C:\\custom\\lib " } }),
    "C:\\custom\\lib",
  );
  assert.equal(resolveSherpaLibDir({ platform: "linux", env: {} }), null);
});

test("installed pre-push config consumes Git refs and keeps backend checks one-shot", () => {
  const root = new URL("../../", import.meta.url);
  const path = (file) => new URL(file, root);
  const hook = readFileSync(path("lefthook.yml"), "utf8");
  const prePushGate = readFileSync(path("scripts/qa/pre-push-gate.mjs"), "utf8");
  const packageJson = JSON.parse(readFileSync(path("frontend/package.json"), "utf8"));
  const workflow = readFileSync(path(".github/workflows/production-verification.yml"), "utf8");
  const hardcodeWorkflow = readFileSync(path(".github/workflows/hardcode-check.yml"), "utf8");
  const docsWorkflow = readFileSync(path(".github/workflows/docs-check.yml"), "utf8");

  assert.match(hook, /name: changed-scope-rust[\s\S]*?use_stdin: true/);
  assert.match(hook, /pre-push:[\s\S]*?follow: true/);
  assert.match(hook, /name: architecture-boundaries[\s\S]*?bun x depcruise src/);
  assert.match(hook, /name: powershell-contract-tests[\s\S]*?Run-PowerShellTests\.ps1/);
  assert.match(hook, /name: surrealql-static-validation[\s\S]*?check-surrealql\.ps1/);
  assert.match(hook, /name: generated-documentation-facts[\s\S]*?generate-facts\.mjs --check/);
  assert.match(prePushGate, /cargoProcessProblem\(activeCargoPids\(\)\)/);
  assert.match(prePushGate, /process\.on\("SIGINT"/);
  assert.match(prePushGate, /onChild:\s*\(stop\)/);
  assert.doesNotMatch(prePushGate, /skip_children\s*=\s*true/);
  assert.match(packageJson.scripts["verify:pre-push"], /bun run test:vitest/);
  assert.match(packageJson.scripts["verify:pre-push"], /bun run check:bundle/);
  assert.doesNotMatch(packageJson.scripts["verify:pre-push"], /check:backend/);
  assert.doesNotMatch(hook, /name: backend-failure-codes/);
  assert.match(packageJson.scripts["check:backend"], /pwsh .* -Mode check -Once/);
  assert.match(packageJson.scripts.verify, /bun run check:backend/);
  assert.match(workflow, /Enforce frontend architecture boundaries/);
  assert.match(hardcodeWorkflow, /PowerShell contract tests \(blocking\)/);
  assert.match(hardcodeWorkflow, /Check generated model config artifacts \(blocking\)/);
  assert.doesNotMatch(docsWorkflow, /paths:/);
  assert.match(workflow, /scripts\/qa\/pre-push-gate\.test\.mjs/);
  assert.match(workflow, /Get-SherpaNativeLib\.ps1/);
  assert.match(workflow, /run: bun run verify/);
});
