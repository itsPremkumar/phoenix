import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { buildSteps, canReuseCheckout, cargoProcessProblem, classifyStepOutcome, collectPushedChanges, formatElapsed, frontendGateProblem, packageFromManifest, parsePushInput, planRustChecks, resolveSherpaLibDir, shouldStreamProgressLine } from "./pre-push-gate.mjs";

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
