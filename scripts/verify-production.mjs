/** Sequential, bounded verification. A passing scope is not a production certificate. */
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { createWriteStream, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join, relative, resolve, sep } from "node:path";
import { finished } from "node:stream/promises";
import { pathToFileURL } from "node:url";
import { inspectRepository, renderMarkdown, ROOT } from "./inventory/production-inventory.mjs";

export const SCOPES = ["inventory", "core", "recovery", "frontend-unit", "workspace"];
const TOOL_TESTS = ["production-inventory.test.mjs", "verification-runner.test.mjs", "storage-architecture.test.mjs", "surrealdb-audit.test.mjs"];
const MAX_SUMMARY_LOG_BYTES = 4 * 1024 * 1024;

function inside(root, path) {
  const value = relative(root, path);
  return value === "" || (!isAbsolute(value) && value !== ".." && !value.startsWith(`..${sep}`));
}

export function parseOptions(args) {
  const options = { scope: "inventory", outputRoot: null, timeoutSeconds: 3600, list: false, requireReleaseReady: false };
  const seen = new Set();
  for (let index = 0; index < args.length; index++) {
    const argument = args[index];
    if (seen.has(argument)) throw new Error(`Duplicate verification option ${argument}`);
    seen.add(argument);
    if (argument === "--list") options.list = true;
    else if (argument === "--require-release-ready") options.requireReleaseReady = true;
    else if (["--scope", "--output-root", "--timeout-seconds"].includes(argument)) {
      const value = args[++index];
      if (!value || value.startsWith("--")) throw new Error(`Missing value for ${argument}`);
      if (argument === "--scope") options.scope = value;
      if (argument === "--output-root") options.outputRoot = resolve(value);
      if (argument === "--timeout-seconds") {
        if (!/^\d+$/.test(value) || Number(value) < 1 || Number(value) > 7200) throw new Error("Timeout must be 1..7200 seconds");
        options.timeoutSeconds = Number(value);
      }
    } else throw new Error(`Unknown verification option ${argument}`);
  }
  if (!SCOPES.includes(options.scope)) throw new Error(`Scope must be one of: ${SCOPES.join(", ")}`);
  return options;
}

export function buildPlan({ scope, root = ROOT, inventory, node = process.execPath }) {
  if (!SCOPES.includes(scope)) throw new Error("Unknown verification scope");
  const steps = [];
  const add = (id, program, args, cwd = root) => steps.push({ id, program, args, cwd,
    kind: args[0] === "test" || args.includes("--test") ? "test" : "check" });
  add("verification-tooling", node, ["--test", "--test-concurrency=1", "--test-reporter=tap", ...TOOL_TESTS.map((file) => join(root, "scripts", file))]);
  if (scope === "core") {
    // Unify this bounded package set once rather than rebuilding the SDK for each feature set.
    const packages = ["phoenix-plugin-sdk", "phoenix-plugins", "phoenix-config", "phoenix-storage-surrealdb",
      "phoenix-attachment-store", "phoenix-agent-graph-store"];
    add("core-contracts-and-helpers", "cargo", ["test", ...packages.flatMap((name) => ["-p", name]),
      "--locked", "-j", "1", "--", "--test-threads=1"]);
    add("cli-build-graph", "cargo", ["check", "-p", "phoenix-cli", "--locked", "-j", "1"]);
  }
  if (scope === "recovery") {
    // Storage regression tests use the configured external SurrealDB service.
    add("isolated-storage-regressions", "cargo", ["test", "-p", "phoenix-storage-surrealdb", "--test", "storage_facade_regressions", "--locked", "-j", "1", "--", "--test-threads=1"]);
    add("isolated-backup-restore", "cargo", ["test", "-p", "phoenix-storage-surrealdb", "--test", "backup_restore", "--locked", "-j", "1", "--", "--test-threads=1"]);
  }
  if (scope === "workspace") {
    add("workspace-build-graph", "cargo", ["check", "--workspace", "--locked", "-j", "1"]);
    add("workspace-tests", "cargo", ["test", "--workspace", "--locked", "-j", "1", "--", "--test-threads=1"]);
  }
  if (scope === "frontend-unit") {
    const frontend = join(root, "frontend");
    if (!Array.isArray(inventory?.frontend?.tests) || inventory.frontend.tests.length === 0) throw new Error("No frontend suites were discovered");
    const tests = inventory.frontend.tests.map((item) => {
      const path = resolve(frontend, item.file);
      if (!inside(frontend, path) || !path.endsWith(".test.mjs")) throw new Error("Frontend suite is outside the inspected test boundary");
      return path;
    }).sort();
    // Explicit filenames include the relay/extra suites and avoid Windows command-line limits.
    for (let offset = 0; offset < tests.length; offset += 16) {
      add(`frontend-unit-${String(offset / 16 + 1).padStart(2, "0")}`, node,
        ["--test", "--test-concurrency=1", "--test-reporter=tap", ...tests.slice(offset, offset + 16)], frontend);
    }
  }
  return steps;
}

export function testTotals(text) {
  const rust = [...text.matchAll(/test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;/g)];
  if (rust.length) return rust.reduce((total, item) => ({
    passed: total.passed + Number(item[1]), failed: total.failed + Number(item[2]), skipped: total.skipped + Number(item[3]),
  }), { passed: 0, failed: 0, skipped: 0 });
  const read = (name) => [...text.matchAll(new RegExp(`^# ${name} (\\d+)\\r?$`, "gm"))].reduce((sum, item) => sum + Number(item[1]), 0);
  if (/^# tests \d+\r?$/m.test(text)) return { passed: read("pass"), failed: read("fail"), skipped: read("skipped"), cancelled: read("cancelled") };
  return null; // Compilation and unrecognized output are not fabricated zero-test passes.
}

export function terminateOwnedTree(child, {
  platform = process.platform,
  windowsKill = (pid) => execFileSync("taskkill.exe", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore", timeout: 10000 }),
  groupKill = (pid) => process.kill(-pid, "SIGKILL"),
} = {}) {
  // An exited PID may already identify another process. Never target it by numeric PID.
  if (!Number.isInteger(child.pid) || child.pid <= 0 || child.exitCode !== null || child.signalCode !== null) return false;
  try {
    if (platform === "win32") windowsKill(child.pid);
    else groupKill(child.pid);
    return true;
  } catch {
    try { child.kill("SIGKILL"); } catch { /* Preserve unconfirmed cleanup. */ }
    return false; // Killing only the parent does not confirm descendant cleanup.
  }
}

export async function runStep(step, directory, { timeoutSeconds = 3600, environment = process.env, onChild = () => {}, onProgress = null, heartbeatMs = 30000 } = {}) {
  if (!/^[a-z0-9-]+$/.test(step.id)) throw new Error("Invalid check ID");
  const stdoutPath = join(directory, `${step.id}.stdout.log`);
  const stderrPath = join(directory, `${step.id}.stderr.log`);
  const stdout = createWriteStream(stdoutPath, { flags: "wx" });
  const stderr = createWriteStream(stderrPath, { flags: "wx" });
  // Register stream-error handlers before launching a process so a write failure cannot look successful.
  const written = Promise.allSettled([finished(stdout), finished(stderr)]);
  const started = new Date().toISOString();
  const began = Date.now();
  const result = await new Promise((done) => {
    const child = spawn(step.program, step.args, {
      cwd: step.cwd, env: environment, shell: false, windowsHide: true,
      detached: process.platform !== "win32", stdio: ["ignore", "pipe", "pipe"],
    });
    let spawnError = null;
    let timedOut = false;
    let cancelled = false;
    let cleanupSucceeded = null;
    let forcedFinish = null;
    let complete = false;
    let stdoutBytes = 0;
    let stderrBytes = 0;
    let lastLine = "";
    const buffers = { stdout: "", stderr: "" };
    const emitLine = (stream, raw) => {
      const line = raw.replace(/\r$/, "");
      if (!line.trim()) return;
      lastLine = line.trim();
      onProgress?.({ type: "line", stream, line, elapsedMs: Date.now() - began, stdoutBytes, stderrBytes });
    };
    const attachProgress = (streamName, readable) => {
      if (!onProgress || !readable) return;
      readable.on("data", (chunk) => {
        if (streamName === "stdout") stdoutBytes += chunk.length;
        else stderrBytes += chunk.length;
        const text = buffers[streamName] + chunk.toString("utf8");
        const parts = text.split("\n");
        buffers[streamName] = parts.pop() ?? "";
        for (const part of parts) emitLine(streamName, part);
      });
    };
    const heartbeat = onProgress && Number.isFinite(heartbeatMs) && heartbeatMs > 0
      ? setInterval(() => {
        if (!complete) {
          onProgress({ type: "heartbeat", lastLine, elapsedMs: Date.now() - began, stdoutBytes, stderrBytes });
        }
      }, heartbeatMs)
      : null;
    heartbeat?.unref?.();
    const finish = (code, signal) => {
      if (complete) return;
      complete = true;
      clearTimeout(timeout);
      if (heartbeat) clearInterval(heartbeat);
      if (forcedFinish) clearTimeout(forcedFinish);
      if (onProgress) {
        if (buffers.stdout) emitLine("stdout", buffers.stdout);
        if (buffers.stderr) emitLine("stderr", buffers.stderr);
      }
      child.stdout?.unpipe(stdout);
      child.stderr?.unpipe(stderr);
      stdout.end();
      stderr.end();
      onChild(null);
      done({ exit_code: code, signal, spawn_error: spawnError, timed_out: timedOut, cancelled,
        cleanup_succeeded: cleanupSucceeded });
    };
    const stop = (reason) => {
      if (complete) return;
      timedOut = reason === "timeout";
      cancelled = reason === "cancelled";
      cleanupSucceeded = terminateOwnedTree(child);
      forcedFinish = setTimeout(() => {
        cleanupSucceeded = false;
        child.unref();
        finish(null, null);
      }, 5000);
    };
    child.stdout?.pipe(stdout, { end: false });
    child.stderr?.pipe(stderr, { end: false });
    attachProgress("stdout", child.stdout);
    attachProgress("stderr", child.stderr);
    child.on("error", (error) => { spawnError = error.code ?? "SPAWN_ERROR"; });
    child.on("close", finish);
    const timeout = setTimeout(() => stop("timeout"), timeoutSeconds * 1000);
    onChild(() => stop("cancelled"));
  });
  const streams = await written;
  let logWriteFailed = streams.some((item) => item.status === "rejected");
  let totals = null;
  let logSummariesInspected = false;
  if (!logWriteFailed) {
    try {
      if (statSync(stdoutPath).size + statSync(stderrPath).size <= MAX_SUMMARY_LOG_BYTES) {
        totals = testTotals(readFileSync(stdoutPath, "utf8") + "\n" + readFileSync(stderrPath, "utf8"));
        logSummariesInspected = true;
      }
    } catch {
      logWriteFailed = true;
    }
  }
  let status = "passed";
  if (result.cancelled) status = "cancelled";
  else if (result.timed_out) status = "timed_out";
  else if (result.spawn_error || result.exit_code !== 0 || logWriteFailed || totals?.failed || totals?.cancelled) status = "failed";
  else if (step.kind === "test" && totals === null) status = "output_unverified";
  else if (totals?.skipped) status = "passed_with_skips";
  return { ...step, ...result, status, test_totals: totals, log_write_failed: logWriteFailed,
    started_at: started, ended_at: new Date().toISOString(), duration_ms: Date.now() - began,
    stdout_log: stdoutPath, stderr_log: stderrPath, log_summaries_inspected: logSummariesInspected };
}

export function summarize({ checks, before, after, scope, interrupted = false }) {
  const sourceUnchanged = Boolean(before && after
    && typeof before.source_state?.head === "string" && before.source_state.head.length > 0
    && typeof before.verification_input_fingerprint === "string" && before.verification_input_fingerprint.length > 0
    && before.source_state?.head === after.source_state?.head
    && before.verification_input_fingerprint === after.verification_input_fingerprint);
  const scopePassed = !interrupted && sourceUnchanged && checks.length > 0
    && checks.every((item) => ["passed", "passed_with_skips"].includes(item.status));
  return {
    scope, scope_passed: scopePassed, source_unchanged: sourceUnchanged,
    production_ready: false,
    skipped_tests: checks.reduce((sum, item) => sum + (item.test_totals?.skipped ?? 0), 0),
    unverified_release_gates: before?.unverified_release_gates ?? ["inventory unavailable"],
    reason: "Only the selected scope was checked. Runtime/E2E, complete persistence parity, populated upgrades, and deployment are separate gates.",
  };
}

function defaultOutputRoot() {
  return process.platform === "win32" && process.env.LOCALAPPDATA
    ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : join(tmpdir(), "opencode");
}

export async function verify(options) {
  const outputRoot = options.outputRoot ?? defaultOutputRoot();
  mkdirSync(outputRoot, { recursive: true });
  const directory = join(outputRoot, `phoenix-verification-${new Date().toISOString().replaceAll(/[:.]/g, "-")}-${randomUUID()}`);
  mkdirSync(directory); // Exclusive new report directory; previous evidence is never overwritten.
  const temporary = join(directory, "tmp");
  mkdirSync(temporary);
  const home = join(directory, "isolated-home");
  mkdirSync(home);
  const version = (program) => execFileSync(program, ["--version"], { cwd: ROOT, encoding: "utf8", maxBuffer: 64 * 1024 }).trim();
  const toolVersions = () => ({ node: process.version, cargo: version("cargo"), rustc: version("rustc") });
  const report = { schema_version: 1, started_at: new Date().toISOString(), node_version: process.version,
    platform: process.platform, architecture: process.arch, tool_versions: null,
    output_directory: directory, scope: options.scope, concurrency: { cargo_jobs: 1, rust_test_threads: 1, node_test_concurrency: 1 },
    checks: [], summary: null, diagnostic: null };
  const reportPath = join(directory, "verification.json");
  const save = () => writeFileSync(reportPath, JSON.stringify(report, null, 2) + "\n");
  save();
  let before = null;
  let after = null;
  let interrupted = false;
  let stopChild = null;
  const interrupt = () => { interrupted = true; stopChild?.(); };
  process.on("SIGINT", interrupt);
  process.on("SIGTERM", interrupt);
  try {
    report.tool_versions = toolVersions();
    before = inspectRepository();
    writeFileSync(join(directory, "inventory.json"), JSON.stringify(before, null, 2) + "\n", { flag: "wx" });
    writeFileSync(join(directory, "inventory.md"), renderMarkdown(before), { flag: "wx" });
    report.source_state = before.source_state;
    report.verification_input_fingerprint = before.verification_input_fingerprint;
    const environment = { ...process.env, CARGO_BUILD_JOBS: "1", TEMP: temporary, TMP: temporary,
      PHOENIX_HOME: home, PHOENIX_LOW_MEMORY: "1", RUST_BACKTRACE: "0", NO_COLOR: "1" };
    environment.CARGO_TERM_COLOR = "never";
    // Withhold known credential-shaped keys; this is not a sandbox or detection of arbitrary secret aliases.
    for (const name of Object.keys(environment)) {
      if (/(?:API_?KEY|TOKEN|PASSWORD|SECRET|CREDENTIAL)/i.test(name) && !name.startsWith("CARGO_")) delete environment[name];
    }
    delete environment.PHOENIX_CONFIG;
    delete environment.PHOENIX_CONFIG_FILE;
    delete environment.PHOENIX_API_URL;
    for (const step of buildPlan({ scope: options.scope, inventory: before })) {
      if (interrupted) break;
      console.log(JSON.stringify({ check: step.id, status: "started", output_directory: directory }));
      const result = await runStep(step, directory, {
        timeoutSeconds: options.timeoutSeconds,
        environment,
        onChild: (stop) => { stopChild = stop; },
        onProgress: (event) => {
          if (event.type === "heartbeat") {
            const sec = Math.floor(event.elapsedMs / 1000);
            const tail = event.lastLine ? ` | last: ${event.lastLine.slice(0, 120)}` : "";
            console.error(`[verify] ${step.id} running (+${sec}s, stdout=${event.stdoutBytes}B, stderr=${event.stderrBytes}B${tail})`);
          }
        },
      });
      report.checks.push(result);
      save();
      console.log(JSON.stringify({ check: step.id, status: result.status, test_totals: result.test_totals }));
      if (result.cleanup_succeeded === false) {
        interrupted = true;
        report.diagnostic = "Owned test-process cleanup was not confirmed; remaining checks were not launched";
        break;
      }
    }
    after = inspectRepository();
    report.tool_versions_after = toolVersions();
    if (JSON.stringify(report.tool_versions) !== JSON.stringify(report.tool_versions_after)) {
      report.diagnostic = "The compiler/tool versions changed during verification";
    }
    writeFileSync(join(directory, "inventory.after.json"), JSON.stringify(after, null, 2) + "\n", { flag: "wx" });
  } catch (error) {
    report.diagnostic = error.code ?? error.message;
  } finally {
    process.off("SIGINT", interrupt);
    process.off("SIGTERM", interrupt);
    report.ended_at = new Date().toISOString();
    report.summary = summarize({ checks: report.checks, before, after, scope: options.scope, interrupted });
    if (report.diagnostic) report.summary.scope_passed = false;
    save();
  }
  console.log(JSON.stringify({ report: reportPath, ...report.summary }));
  return report.summary.scope_passed && (!options.requireReleaseReady || report.summary.production_ready) ? 0 : 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const options = parseOptions(process.argv.slice(2));
  if (options.list) {
    console.log(JSON.stringify({ scope: options.scope, concurrency: 1, production_ready: false,
      scopes: SCOPES, note: "frontend-unit includes nested suites; it does not run a build or browser E2E" }, null, 2));
  } else process.exitCode = await verify(options);
}
