/** Changed-push Rust gates. Frontend gates remain in lefthook.yml. */
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, rmdirSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { randomUUID } from "node:crypto";
import { runStep } from "../verify-production.mjs";

const ROOT = resolve(import.meta.dirname, "../..");
const ZERO_OID = /^0+$/;
const OID = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i;

function git(args, { root = ROOT, allowFailure = false, binary = false } = {}) {
  try {
    return execFileSync("git", args, {
      cwd: root,
      encoding: binary ? undefined : "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      maxBuffer: 8 * 1024 * 1024,
    });
  } catch (error) {
    if (allowFailure) return binary ? Buffer.alloc(0) : "";
    const detail = error.stderr?.toString?.("utf8")?.trim();
    throw new Error(`git ${args.join(" ")} failed${detail ? `: ${detail}` : ""}`);
  }
}

export function parsePushInput(input) {
  const refs = [];
  for (const [index, line] of input.split(/\r?\n/).entries()) {
    if (!line.trim()) continue;
    const fields = line.trim().split(/\s+/);
    if (fields.length !== 4) throw new Error(`Invalid pre-push ref line ${index + 1}`);
    const [localRef, localOid, remoteRef, remoteOid] = fields;
    if ((!ZERO_OID.test(localOid) && !OID.test(localOid)) || (!ZERO_OID.test(remoteOid) && !OID.test(remoteOid))) {
      throw new Error(`Invalid object ID in pre-push ref line ${index + 1}`);
    }
    refs.push({ localRef, localOid, remoteRef, remoteOid });
  }
  return refs;
}

function resolveCommit(candidate, root) {
  if (!candidate) return null;
  const value = String(git(["rev-parse", "--verify", "--quiet", `${candidate}^{commit}`], { root, allowFailure: true })).trim();
  return OID.test(value) ? value : null;
}

function trackingCandidates(remoteName, remoteRef, root) {
  const candidates = [];
  if (remoteName && remoteRef.startsWith("refs/heads/")) {
    const branch = remoteRef.slice("refs/heads/".length);
    candidates.push(`refs/remotes/${remoteName}/${branch}`);
  }
  if (remoteName) {
    const defaultRef = String(git(["symbolic-ref", "--quiet", `refs/remotes/${remoteName}/HEAD`], { root, allowFailure: true })).trim();
    if (defaultRef) candidates.push(defaultRef);
    candidates.push(`refs/remotes/${remoteName}/main`, `refs/remotes/${remoteName}/master`);
  }
  return [...new Set(candidates)];
}

function mergeBase(head, candidates, root) {
  for (const item of candidates) {
    const candidate = resolveCommit(item, root);
    if (!candidate) continue;
    const result = String(git(["merge-base", candidate, head], { root, allowFailure: true })).trim();
    if (OID.test(result)) return result;
  }
  return null;
}

function changedPaths(base, head, root) {
  const output = git(["diff", "--name-only", "-z", base, head], { root, binary: true });
  return output.toString("utf8").split("\0").filter(Boolean);
}

/** Returns the pushed commit(s), changed paths, and whether a full fallback is needed. */
export function collectPushedChanges({ input, remoteName, root = ROOT }) {
  const refs = parsePushInput(input);
  const pushes = refs.length ? refs : [{ localRef: "HEAD", localOid: String(git(["rev-parse", "HEAD"], { root })).trim(), remoteRef: "", remoteOid: "0" }];
  const candidates = new Map();
  let fullFallback = false;

  for (const item of pushes) {
    if (ZERO_OID.test(item.localOid)) continue;
    const head = resolveCommit(item.localOid, root);
    if (!head) throw new Error(`Cannot resolve pushed commit ${item.localOid}`);
    const remoteCandidates = item.remoteOid && !ZERO_OID.test(item.remoteOid)
      ? [item.remoteOid]
      : trackingCandidates(remoteName, item.remoteRef, root);
    const base = mergeBase(head, remoteCandidates, root);
    if (!base) {
      fullFallback = true;
      candidates.set(head, []);
      continue;
    }
    const files = changedPaths(base, head, root);
    candidates.set(head, [...new Set([...(candidates.get(head) ?? []), ...files])]);
  }

  return {
    candidates: [...candidates].map(([head, files]) => ({ head, files })),
    fullFallback,
  };
}

const FRONTEND_GATE_PATHS = ["frontend/", "scripts/api/", "config/api-endpoints.json", ".dependency-cruiser.cjs", "lefthook.yml"];

function isFrontendRelevant(file) {
  return FRONTEND_GATE_PATHS.some((prefix) => prefix.endsWith("/") ? file.startsWith(prefix) : file === prefix);
}

/** Existing frontend hook jobs run in the checkout, so refuse to test a different or dirty frontend tree. */
export function frontendGateProblem(candidates, { root = ROOT, fullFallback = false } = {}) {
  const needsFrontendGate = fullFallback || candidates.some((candidate) => candidate.files.some(isFrontendRelevant));
  if (!needsFrontendGate) return null;
  const currentHead = String(git(["rev-parse", "HEAD"], { root })).trim();
  if (candidates.some((candidate) => candidate.head !== currentHead)) {
    return "Frontend files are in the pushed commit, but that commit is not the checked-out HEAD. Check out the pushed commit and retry.";
  }
  const dirty = git(["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", ...FRONTEND_GATE_PATHS], { root, binary: true });
  if (dirty.length > 0) return "Frontend files have uncommitted changes, so the frontend hook cannot verify the pushed tree. Commit or revert those changes and retry.";
  return null;
}

function packageSection(manifest) {
  let inPackage = false;
  const values = {};
  for (const line of manifest.split(/\r?\n/)) {
    if (/^\s*\[/.test(line)) inPackage = line.trim() === "[package]";
    if (!inPackage) continue;
    const match = line.match(/^\s*(name|edition)\s*=\s*(?:"([^"]+)"|(true))\s*(?:#.*)?$/);
    if (match) values[match[1]] = match[2] ?? match[3];
  }
  return values;
}

export function packageFromManifest(manifest) {
  return packageSection(manifest).name ?? null;
}

function workspaceEdition(root) {
  const source = readFileSync(join(root, "Cargo.toml"), "utf8");
  let inWorkspacePackage = false;
  for (const line of source.split(/\r?\n/)) {
    if (/^\s*\[/.test(line)) inWorkspacePackage = line.trim() === "[workspace.package]";
    if (inWorkspacePackage) {
      const match = line.match(/^\s*edition\s*=\s*"([^"]+)"/);
      if (match) return match[1];
    }
  }
  return "2015";
}

function nearestManifest(file, root) {
  let directory = dirname(resolve(root, file));
  while (directory.startsWith(resolve(root))) {
    const manifest = join(directory, "Cargo.toml");
    if (existsSync(manifest)) return manifest;
    const parent = resolve(directory, "..");
    if (parent === directory) break;
    directory = parent;
  }
  return null;
}

function isRustRelevant(file) {
  return file.endsWith(".rs")
    || file === "Cargo.toml"
    || file === "Cargo.lock"
    || file === "rust-toolchain.toml"
    || file === "rustfmt.toml"
    || file === "clippy.toml"
    || file === "config/versions.json"
    || file.startsWith(".cargo/")
    || file.startsWith("crates/") && file.endsWith("Cargo.toml");
}

const RUST_WORKTREE_PATHS = [
  "crates/",
  "tests/",
  "apps/",
  "Cargo.toml",
  "Cargo.lock",
  "rust-toolchain.toml",
  "rustfmt.toml",
  "clippy.toml",
  "config/",
  ".cargo/",
  "powershell/tests/",
  "powershell/shared/",
];

/**
 * Reuse the main checkout when it already matches the exact pushed commit with
 * zero tracked or untracked changes across Rust, Cargo, config, and test runner
 * paths. Otherwise materialize a deterministic detached worktree under the
 * serialized Cargo target slot so uncommitted edits cannot leak into the gate.
 */
export function canReuseCheckout(head, { root = ROOT } = {}) {
  const currentHead = String(git(["rev-parse", "HEAD"], { root, allowFailure: true })).trim();
  if (!currentHead || currentHead !== head) return false;
  const dirty = git(
    ["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", ...RUST_WORKTREE_PATHS],
    { root, binary: true },
  );
  return dirty.length === 0;
}

function isWorkspaceWide(file) {
  return file === "Cargo.toml"
    || file === "Cargo.lock"
    || file === "rust-toolchain.toml"
    || file === "rustfmt.toml"
    || file === "clippy.toml"
    || file === "config/versions.json"
    || file.startsWith(".cargo/");
}

export function planRustChecks(files, { root = ROOT, fullFallback = false } = {}) {
  const rustRelevant = fullFallback || files.some(isRustRelevant);
  if (!rustRelevant) return { relevant: false, workspaceWide: false, packages: [], rustFiles: [], reason: "no Rust paths changed" };

  let workspaceWide = fullFallback || files.some(isWorkspaceWide);
  const packages = new Map();
  const rustFiles = [];
  const touched = fullFallback ? [] : files;

  for (const file of touched) {
    if (file.endsWith(".rs")) rustFiles.push(file);
    if (!isRustRelevant(file) || isWorkspaceWide(file)) continue;
    const manifest = nearestManifest(file, root);
    if (!manifest || manifest === join(root, "Cargo.toml")) {
      workspaceWide = true;
      continue;
    }
    const name = packageFromManifest(readFileSync(manifest, "utf8"));
    if (!name) {
      workspaceWide = true;
      continue;
    }
    packages.set(manifest, { name, manifest: relative(root, manifest).split(sep).join("/") });
  }

  if (workspaceWide && packages.size === 0) {
    return { relevant: true, workspaceWide: true, packages: [], rustFiles, reason: "workspace configuration or unknown base changed" };
  }
  return {
    relevant: true,
    workspaceWide,
    packages: [...packages.values()].sort((left, right) => left.name.localeCompare(right.name)),
    rustFiles: [...new Set(rustFiles)].sort(),
    reason: fullFallback ? "pushed range has no known merge base" : "Rust files or manifests changed",
  };
}

function powerShellProgram() {
  if (process.env.PHOENIX_POWERSHELL) return process.env.PHOENIX_POWERSHELL;
  return process.platform === "win32" ? "powershell.exe" : "pwsh";
}

export function cargoProcessProblem(pids) {
  const active = [...new Set(pids.map(String).filter((pid) => /^\d+$/.test(pid)))].sort(
    (left, right) => Number(left) - Number(right),
  );
  if (active.length === 0) return null;
  return `Cargo is already active in process(es) ${active.join(", ")}. Wait for them to finish before retrying this gate.`;
}

export function activeCargoPids() {
  let output;
  if (process.platform === "win32") {
    const command = "$ErrorActionPreference = 'Stop'; Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^(cargo|cargo-nextest)(\\.exe)?$' } | ForEach-Object { $_.ProcessId }";
    output = execFileSync(powerShellProgram(), ["-NoProfile", "-NonInteractive", "-Command", command], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      maxBuffer: 4 * 1024 * 1024,
    });
    return String(output).split(/\r?\n/).map((pid) => pid.trim()).filter((pid) => /^\d+$/.test(pid));
  }

  output = execFileSync("ps", ["-eo", "pid=,comm="], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    maxBuffer: 4 * 1024 * 1024,
  });
  const pids = [];
  for (const line of String(output).split(/\r?\n/)) {
    const match = line.trim().match(/^(\d+)\s+(.+)$/);
    if (match && /(?:^|[/\\])cargo(?:-nextest)?(?:\.exe)?$/i.test(match[2])) pids.push(match[1]);
  }
  return pids;
}

function commandLabel(step) {
  return [step.program, ...step.args].join(" ");
}

export function formatElapsed(ms) {
  const totalSeconds = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

const PROGRESS_LINE_PATTERN = /^(?:\s*(?:Checking|Compiling|Documenting|Fresh|Finished|Running|Doc-tests|Blocking|Downloading|Updating|Packaging|Generated|test result:|failures:|error(?:\[|:)|warning(?:\[|:))|.*\bFAILED\b|.*Test store endpoint:|.*SurrealDB\b)/;

export function shouldStreamProgressLine(line) {
  return PROGRESS_LINE_PATTERN.test(line);
}

/**
 * Windows MSVC builds link against the dynamic CRT (`/MD`), so `sherpa-onnx-sys`
 * must use the pinned MD archive returned by `powershell/speech/Get-SherpaNativeLib.ps1`
 * instead of falling back to its default `/MT` archive.
 */
export function resolveSherpaLibDir({ root = ROOT, platform = process.platform, env = process.env } = {}) {
  if (env.SHERPA_ONNX_LIB_DIR && env.SHERPA_ONNX_LIB_DIR.trim()) {
    return env.SHERPA_ONNX_LIB_DIR.trim();
  }
  if (platform !== "win32") return null;
  const script = join(root, "powershell", "speech", "Get-SherpaNativeLib.ps1");
  if (!existsSync(script)) return null;
  const output = execFileSync(
    powerShellProgram(),
    ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
    { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1024 * 1024 },
  );
  const lines = String(output).split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  return lines.at(-1) ?? null;
}

/** Classifies a completed gate step; only reports zero-test discovery when the command itself exited cleanly. */
export function classifyStepOutcome(step, result) {
  const total = result.test_totals;
  const acceptedStatus = result.status === "passed" || result.status === "passed_with_skips";
  const noTests = acceptedStatus && step.kind === "test" && (!total || total.passed + total.failed === 0);
  if (!acceptedStatus) return { ok: false, noTests: false, status: result.status };
  if (noTests) return { ok: false, noTests: true, status: "no-tests-discovered" };
  return { ok: true, noTests: false, status: result.status };
}

function targetDirectory() {
  const selected = process.env.PHOENIX_TARGET_DIR
    ?? process.env.CARGO_TARGET_DIR
    ?? (process.platform === "win32" ? "C:\\phx-t" : "/tmp/phx-t");
  if (/\s/.test(selected)) throw new Error(`Cargo target directory must be short and space-free: ${selected}`);
  return resolve(selected);
}

async function acquireDirectoryLock(path, waitSeconds) {
  const token = randomUUID();
  const ownerPath = join(path, "owner.json");
  const deadline = Date.now() + waitSeconds * 1000;
  while (true) {
    try {
      mkdirSync(path);
    } catch (error) {
      if (error.code !== "EEXIST") throw error;
      if (Date.now() >= deadline) {
        throw new Error(`Cargo slot is busy at ${path}. Wait for the current Cargo command to finish, then retry.`);
      }
      await new Promise((done) => setTimeout(done, 2000));
      continue;
    }
    try {
      writeFileSync(ownerPath, JSON.stringify({ token, pid: process.pid, started_at: new Date().toISOString() }), { flag: "wx" });
      return () => {
        try {
          const owner = JSON.parse(readFileSync(ownerPath, "utf8"));
          if (owner.token === token) {
            unlinkSync(ownerPath);
            rmdirSync(path);
          }
        } catch (error) {
          if (error.code !== "ENOENT") throw error;
        }
      };
    } catch (error) {
      try { unlinkSync(ownerPath); } catch (unlinkError) { if (unlinkError.code !== "ENOENT") throw unlinkError; }
      rmdirSync(path);
      throw error;
    }
  }
}

function testCommand(root, packageInfo, workspaceWide) {
  const cargo = workspaceWide
    ? ["test", "--workspace", "--locked", "-j", "1"]
    : ["test", "--manifest-path", packageInfo.manifest, "--locked", "-j", "1"];
  const command = `cargo ${cargo.join(" ")}`;
  return {
    id: workspaceWide ? "rust-workspace-tests" : `rust-tests-${packageInfo.name.replace(/[^a-z0-9-]/gi, "-").toLowerCase()}`,
    program: powerShellProgram(),
    args: ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "powershell/tests/Run-IsolatedDbTests.ps1", "-Command", command],
    cwd: root,
    kind: "test",
  };
}

export function buildSteps(plan, root) {
  const steps = [];
  for (const file of plan.rustFiles) {
    const path = resolve(root, file);
    if (!existsSync(path)) continue;
    const manifest = nearestManifest(file, root);
    const edition = manifest ? packageSection(readFileSync(manifest, "utf8")).edition : null;
    steps.push({
      id: `rustfmt-${steps.length + 1}`,
      program: "rustfmt",
      args: ["--edition", edition === "true" || !edition ? workspaceEdition(root) : edition, "--check", "--config-path", join(root, "rustfmt.toml"), "--", file],
      cwd: root,
      kind: "check",
    });
  }
  steps.push({
    id: "rust-workspace-check",
    program: "cargo",
    args: ["check", "--workspace", "--all-targets", "--locked", "-j", "1"],
    cwd: root,
    kind: "check",
  });
  steps.push({
    id: "rust-workspace-clippy",
    program: "cargo",
    args: ["clippy", "--workspace", "--all-targets", "--locked", "-j", "1", "--", "-D", "warnings"],
    cwd: root,
    kind: "check",
  });
  steps.push({
    id: "rust-workspace-docs",
    program: "cargo",
    args: ["doc", "--workspace", "--no-deps", "--locked", "-j", "1"],
    cwd: root,
    kind: "check",
    environment: { RUSTDOCFLAGS: "-D warnings" },
  });
  steps.push({
    id: "rust-cli-no-default-features",
    program: "cargo",
    args: ["check", "-p", "phoenix-cli", "--no-default-features", "--locked", "-j", "1"],
    cwd: root,
    kind: "check",
  });
  if (plan.workspaceWide) {
    steps.push(testCommand(root, null, true));
  } else {
    for (const item of plan.packages) steps.push(testCommand(root, item, false));
  }
  return steps;
}

async function runGate({ refsInput, remoteName }) {
  const changeSet = collectPushedChanges({ input: refsInput, remoteName });
  if (changeSet.candidates.length === 0) {
    console.log("[pre-push] No new commit is being pushed; backend checks are not needed.");
    return 0;
  }
  const frontendProblem = frontendGateProblem(changeSet.candidates, { fullFallback: changeSet.fullFallback });
  if (frontendProblem) {
    console.error(`[pre-push] ${frontendProblem}`);
    return 1;
  }

  let exitCode = 0;
  for (const candidate of changeSet.candidates) {
    const plan = planRustChecks(candidate.files, { fullFallback: changeSet.fullFallback });
    if (!plan.relevant) {
      console.log(`[pre-push] ${candidate.head.slice(0, 12)}: ${plan.reason}.`);
      continue;
    }

    const target = targetDirectory();
    mkdirSync(target, { recursive: true });
    const waitSeconds = Number(process.env.PHOENIX_PRE_PUSH_SLOT_WAIT_SECONDS ?? 60);
    if (!Number.isInteger(waitSeconds) || waitSeconds < 0 || waitSeconds > 3600) {
      throw new Error("PHOENIX_PRE_PUSH_SLOT_WAIT_SECONDS must be an integer from 0 to 3600");
    }
    const timeoutSeconds = Number(process.env.PHOENIX_PRE_PUSH_TIMEOUT_SECONDS ?? 3600);
    if (!Number.isInteger(timeoutSeconds) || timeoutSeconds < 1 || timeoutSeconds > 7200) {
      throw new Error("PHOENIX_PRE_PUSH_TIMEOUT_SECONDS must be an integer from 1 to 7200");
    }
    const unlockCargo = await acquireDirectoryLock(join(target, ".cargo-slot"), waitSeconds);
    let unlockDb = null;
    const reuseCheckout = canReuseCheckout(candidate.head);
    // Use the clean checkout directly when it matches candidate.head verbatim
    // so Cargo fingerprints stay warm; otherwise use a deterministic space-free
    // detached worktree under the serialized Cargo slot.
    const worktree = reuseCheckout ? ROOT : join(target, "pre-push-wt");
    try {
      if (!reuseCheckout) {
        if (existsSync(worktree)) {
          git(["worktree", "remove", "--force", worktree], { allowFailure: true });
          rmSync(worktree, { recursive: true, force: true });
        }
        git(["worktree", "prune"], { allowFailure: true });
        git(["worktree", "add", "--detach", worktree, candidate.head]);
      }
      try {
        const steps = buildSteps(plan, worktree);
        const fmtCount = steps.filter((step) => step.id.startsWith("rustfmt-")).length;
        const majorSteps = steps.filter((step) => !step.id.startsWith("rustfmt-"));
        console.log(`[pre-push] ${candidate.head.slice(0, 12)}: ${plan.reason}; ${fmtCount} rustfmt file(s) + ${majorSteps.length} build/test stage(s) (${plan.workspaceWide ? "workspace tests" : `tests for ${plan.packages.map((item) => item.name).join(", ")}`})${reuseCheckout ? " [reusing clean checkout]" : ""}.`);
        const logDirectory = join(tmpdir(), `phoenix-pre-push-logs-${randomUUID()}`);
        mkdirSync(logDirectory, { recursive: true });
        console.log(`[pre-push] Live step logs directory: ${logDirectory}`);
        const sherpaLibDir = resolveSherpaLibDir({ root: worktree });
        const environment = {
          ...process.env,
          CARGO_TARGET_DIR: target,
          CARGO_BUILD_JOBS: "1",
          CARGO_BUILD_WARNINGS: "deny",
          ...(sherpaLibDir ? { SHERPA_ONNX_LIB_DIR: sherpaLibDir } : {}),
        };
        if (sherpaLibDir) console.log(`[pre-push] Using Windows MD sherpa-onnx native library: ${sherpaLibDir}`);
        let fmtDone = 0;
        let majorIndex = 0;
        const heartbeatMs = Number(process.env.PHOENIX_PRE_PUSH_HEARTBEAT_SECONDS ?? 30) * 1000;
        for (const step of steps) {
          const isRustfmt = step.id.startsWith("rustfmt-");
          if (step.program === "cargo" || step.kind === "test") {
            const problem = cargoProcessProblem(activeCargoPids());
            if (problem) {
              exitCode = 1;
              console.error(`[pre-push] ${problem}`);
              break;
            }
          }
          if (step.kind === "test" && !unlockDb) unlockDb = await acquireDirectoryLock(join(target, ".db-slot"), waitSeconds);
          if (!isRustfmt) {
            majorIndex += 1;
            console.log(`[pre-push] [${majorIndex}/${majorSteps.length}] Starting ${step.id}: ${commandLabel(step)}`);
          } else if (fmtDone === 0) {
            console.log(`[pre-push] [rustfmt] Checking formatting across ${fmtCount} changed Rust file(s)...`);
          }
          const result = await runStep(step, logDirectory, {
            timeoutSeconds,
            environment: { ...environment, ...step.environment },
            heartbeatMs,
            onProgress: isRustfmt
              ? null
              : (event) => {
                const elapsed = formatElapsed(event.elapsedMs);
                if (event.type === "line") {
                  if (shouldStreamProgressLine(event.line)) {
                    console.log(`[pre-push] [${step.id} +${elapsed}] ${event.line.trim()}`);
                  }
                } else if (event.type === "heartbeat") {
                  const last = event.lastLine ? `last: ${event.lastLine.slice(0, 120)}` : "starting...";
                  console.log(`[pre-push] [${step.id} +${elapsed}] still running (${last}; stdout=${event.stdoutBytes}B stderr=${event.stderrBytes}B)`);
                }
              },
          });
          const total = result.test_totals;
          const outcome = classifyStepOutcome(step, result);
          if (!outcome.ok) {
            exitCode = 1;
            console.error(`[pre-push] ${step.id} failed after ${formatElapsed(result.duration_ms)}: status=${outcome.status}, exit=${result.exit_code ?? "none"}.`);
            console.error(`[pre-push] Logs: ${result.stdout_log} and ${result.stderr_log}`);
            if (outcome.noTests) console.error("[pre-push] A targeted test command ran zero tests; add or select a real regression test before pushing.");
            break;
          }
          if (isRustfmt) {
            fmtDone += 1;
            if (fmtDone === fmtCount || fmtDone % 100 === 0) {
              console.log(`[pre-push] [rustfmt] ${fmtDone}/${fmtCount} file(s) passed.`);
            }
          } else {
            const count = total ? ` (${total.passed} passed, ${total.failed} failed, ${total.skipped} skipped)` : "";
            console.log(`[pre-push] [${majorIndex}/${majorSteps.length}] ${step.id} passed in ${formatElapsed(result.duration_ms)}${count}.`);
          }
        }
        if (exitCode === 0) rmSync(logDirectory, { recursive: true, force: true });
      } finally {
        if (!reuseCheckout) {
          try {
            git(["worktree", "remove", worktree]);
          } catch (error) {
            console.error(`[pre-push] Could not remove temporary worktree ${worktree}: ${error.message}`);
            exitCode = 1;
          }
        }
      }
    } finally {
      try { unlockDb?.(); } finally { unlockCargo(); }
    }
    if (exitCode !== 0) break;
  }
  return exitCode;
}

async function main() {
  let input = "";
  for await (const chunk of process.stdin) input += chunk;
  const remoteName = process.argv[2] ?? "origin";
  try {
    process.exitCode = await runGate({ refsInput: input, remoteName });
  } catch (error) {
    console.error(`[pre-push] ${error.message}`);
    process.exitCode = 1;
  }
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(import.meta.filename)) await main();
