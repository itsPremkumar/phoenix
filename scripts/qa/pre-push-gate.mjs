/** Changed-push Rust gates. Frontend gates remain in lefthook.yml. */
import { execFileSync } from "node:child_process";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, readSync, renameSync, rmSync, rmdirSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { randomUUID } from "node:crypto";
import { runStep } from "../verify-production.mjs";

const ROOT = resolve(import.meta.dirname, "../..");
const ZERO_OID = /^0+$/;
const OID = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i;

/**
 * Bounded rustfmt batch limits so large multi-commit pushes avoid O(N) process
 * spawning on Windows while staying comfortably under Win32's 32,767-character
 * CreateProcessW command-line limit.
 */
export const RUSTFMT_BATCH_MAX_FILES = 40;
export const RUSTFMT_BATCH_MAX_ARG_CHARS = 6000;
const STALE_LOCK_GRACE_MS = 5000;
const FAILURE_TAIL_MAX_LINES = 25;
const FAILURE_TAIL_MAX_BYTES = 16384;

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

/**
 * Strip PowerShell 7 / Codex runtime module directories from PSModulePath when
 * launching Windows PowerShell 5.1 (`powershell.exe`) so built-in CIM cmdlets
 * (`Get-CimInstance`) do not fail under inherited pwsh environments.
 */
export function sanitizedPowerShellEnv(env = process.env, { platform = process.platform, program = powerShellProgram() } = {}) {
  const next = { ...env };
  if (platform !== "win32") return next;
  if (/(?:^|[\\/])pwsh(?:\.exe)?$/i.test(String(program))) return next;
  const key = Object.keys(next).find((name) => name.toLowerCase() === "psmodulepath");
  if (!key || typeof next[key] !== "string") return next;
  const filtered = next[key]
    .split(";")
    .map((entry) => entry.trim())
    .filter((entry) => entry.length > 0 && !/(?:[\\/]+powershell[\\/]+7(?:[\\/]|$)|[\\/]+\.cache[\\/]+codex-runtimes[\\/]+.+[\\/]+powershell[\\/]+modules(?:[\\/]|$))/i.test(entry));
  next[key] = filtered.join(";");
  return next;
}

export function formatCargoProcessDetails(processes, { maxCommandLength = 160 } = {}) {
  if (!Array.isArray(processes) || processes.length === 0) return "";
  return processes
    .map((item) => {
      const parent = item.ppid ? `, parent ${item.ppid}` : "";
      const rawCmd = String(item.commandLine ?? "").replace(/\s+/g, " ").trim();
      const cmd = rawCmd.length > maxCommandLength ? `${rawCmd.slice(0, maxCommandLength)}...` : rawCmd;
      return `  - PID ${item.pid} (${item.name || "cargo"}${parent})${cmd ? `: ${cmd}` : ""}`;
    })
    .join("\n");
}

export function cargoProcessProblem(pids, details = null) {
  const active = [...new Set(pids.map(String).filter((pid) => /^\d+$/.test(pid)))].sort(
    (left, right) => Number(left) - Number(right),
  );
  if (active.length === 0) return null;
  const base = `Cargo is already active in process(es) ${active.join(", ")}. Wait for them to finish before retrying this gate.`;
  const detailLines = formatCargoProcessDetails(details);
  return detailLines ? `${base}\nActive Cargo process details:\n${detailLines}` : base;
}

export function activeCargoProcesses({ platform = process.platform, env = process.env } = {}) {
  let output;
  if (platform === "win32") {
    const program = powerShellProgram();
    const command = "$ErrorActionPreference = 'Stop'; $items = @(Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^(cargo|cargo-nextest)(\\.exe)?$' } | Select-Object ProcessId, ParentProcessId, Name, CommandLine); if ($items.Count -eq 0) { '[]' } else { $items | ConvertTo-Json -Compress }";
    output = execFileSync(program, ["-NoProfile", "-NonInteractive", "-Command", command], {
      encoding: "utf8",
      env: sanitizedPowerShellEnv(env, { platform, program }),
      stdio: ["ignore", "pipe", "pipe"],
      maxBuffer: 4 * 1024 * 1024,
    });
    const trimmed = String(output).trim();
    if (!trimmed) return [];
    const parsed = JSON.parse(trimmed);
    const list = Array.isArray(parsed) ? parsed : [parsed];
    const byPid = new Map();
    for (const item of list) {
      const pid = String(item?.ProcessId ?? "").trim();
      if (!/^\d+$/.test(pid)) continue;
      const ppid = String(item?.ParentProcessId ?? "").trim();
      byPid.set(pid, {
        pid,
        ppid: /^\d+$/.test(ppid) ? ppid : null,
        name: String(item?.Name ?? "cargo.exe").trim(),
        commandLine: String(item?.CommandLine ?? "").trim(),
      });
    }
    return [...byPid.values()].sort((left, right) => Number(left.pid) - Number(right.pid));
  }

  output = execFileSync("ps", ["-eo", "pid=,ppid=,comm=,args="], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    maxBuffer: 4 * 1024 * 1024,
  });
  const byPid = new Map();
  for (const line of String(output).split(/\r?\n/)) {
    const match = line.trim().match(/^(\d+)\s+(\d+)\s+(\S+)\s*(.*)$/);
    if (!match) continue;
    const [, pid, ppid, comm, args] = match;
    if (/(?:^|[/\\])cargo(?:-nextest)?(?:\.exe)?$/i.test(comm)) {
      byPid.set(pid, { pid, ppid, name: comm, commandLine: args.trim() });
    }
  }
  return [...byPid.values()].sort((left, right) => Number(left.pid) - Number(right.pid));
}

export function activeCargoPids() {
  return activeCargoProcesses().map((item) => item.pid);
}

/** Immediate one-shot Cargo contention check kept for contract compatibility. */
export function currentCargoProblem() {
  return cargoProcessProblem(activeCargoPids());
}

/**
 * Wait up to `waitSeconds` for external Cargo processes to exit before failing.
 * Prevents brief sibling-worktree or IDE Cargo overlaps from aborting a push
 * after minutes of verification work.
 */
export async function waitForCargoQuiescence({
  waitSeconds = 60,
  pollIntervalMs = 2000,
  heartbeatIntervalMs = 10000,
  listProcesses = activeCargoProcesses,
  now = () => Date.now(),
  sleep = (ms) => new Promise((done) => setTimeout(done, ms)),
  isInterrupted = () => false,
  onWait = null,
} = {}) {
  const started = now();
  const deadline = started + waitSeconds * 1000;
  let lastLogAt = -Infinity;
  while (true) {
    if (isInterrupted()) return { ok: false, interrupted: true, problem: "Pre-push gate interrupted while waiting for active Cargo process(es)." };
    const processes = listProcesses();
    if (!Array.isArray(processes) || processes.length === 0) {
      return { ok: true, interrupted: false, problem: null, waitedMs: now() - started };
    }
    const currentTime = now();
    const elapsedMs = currentTime - started;
    if (currentTime >= deadline) {
      return {
        ok: false,
        interrupted: false,
        problem: cargoProcessProblem(processes.map((item) => item.pid), processes),
        processes,
        waitedMs: elapsedMs,
      };
    }
    if (currentTime - lastLogAt >= heartbeatIntervalMs) {
      lastLogAt = currentTime;
      onWait?.({ processes, elapsedMs, waitSeconds });
    }
    const remainingMs = Math.max(0, deadline - currentTime);
    await sleep(Math.min(pollIntervalMs, remainingMs));
  }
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

/** Reads only the tail of a step log so GUI clients and terminals see the exact root error. */
export function readLogTail(filePath, { maxLines = FAILURE_TAIL_MAX_LINES, maxBytes = FAILURE_TAIL_MAX_BYTES } = {}) {
  if (!filePath || !existsSync(filePath)) return [];
  try {
    const size = statSync(filePath).size;
    if (size === 0) return [];
    const bytesToRead = Math.min(size, maxBytes);
    const buffer = Buffer.alloc(bytesToRead);
    const fd = openSync(filePath, "r");
    try {
      readSync(fd, buffer, 0, bytesToRead, size - bytesToRead);
    } finally {
      closeSync(fd);
    }
    const lines = buffer
      .toString("utf8")
      .split(/\r?\n/)
      .map((line) => line.replace(/\r$/, ""))
      .filter((line) => line.trim().length > 0);
    return lines.slice(-maxLines);
  } catch {
    return [];
  }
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
  const program = powerShellProgram();
  try {
    const output = execFileSync(
      program,
      ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
      {
        cwd: root,
        env: sanitizedPowerShellEnv(env, { platform, program }),
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
        maxBuffer: 1024 * 1024,
      },
    );
    const lines = String(output).split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
    return lines.at(-1) ?? null;
  } catch (error) {
    const detail = error.stderr?.toString?.("utf8")?.trim() || error.stdout?.toString?.("utf8")?.trim() || error.message;
    throw new Error(`Failed to resolve Windows MD sherpa-onnx native library via ${script}: ${detail}`);
  }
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

/** Returns true when `pid` refers to a live OS process; false only when definitively absent. */
export function isProcessAlive(pid) {
  const numeric = Number(pid);
  if (!Number.isInteger(numeric) || numeric <= 0) return false;
  try {
    process.kill(numeric, 0);
    return true;
  } catch (error) {
    if (error?.code === "ESRCH") return false;
    // EPERM means the process exists under another privilege context; any other
    // unexpected error fails safe by treating the owner as alive.
    return true;
  }
}

function tryReclaimStaleLock(path, ownerPath, { isAlive = isProcessAlive, staleGraceMs = STALE_LOCK_GRACE_MS, now = () => Date.now(), onReclaim = null } = {}) {
  let owner = null;
  try {
    owner = JSON.parse(readFileSync(ownerPath, "utf8"));
  } catch {
    owner = null;
  }
  let reason = null;
  if (owner && Number.isInteger(Number(owner.pid)) && Number(owner.pid) > 0) {
    if (isAlive(Number(owner.pid))) {
      return { reclaimed: false, owner };
    }
    reason = `dead PID ${owner.pid}`;
  } else {
    // Missing or unreadable owner.json: only reclaim after the creation grace window
    // so we never race an owner that just called mkdirSync() before writeFileSync().
    try {
      const stats = statSync(path);
      if (now() - stats.mtimeMs >= staleGraceMs) {
        reason = "missing or corrupt owner metadata";
      }
    } catch (error) {
      if (error.code === "ENOENT") return { reclaimed: true, owner: null };
    }
  }
  if (!reason) return { reclaimed: false, owner };

  // Atomically move the lock directory aside so concurrent reclaimers cannot
  // unlink a brand-new owner's metadata created right after reclamation.
  const quarantine = `${path}.reclaiming-${randomUUID()}`;
  try {
    renameSync(path, quarantine);
  } catch (error) {
    if (error.code === "ENOENT") return { reclaimed: true, owner: null };
    return { reclaimed: false, owner };
  }
  try {
    const movedOwner = JSON.parse(readFileSync(join(quarantine, "owner.json"), "utf8"));
    if (
      movedOwner?.token
      && movedOwner.token !== owner?.token
      && Number.isInteger(Number(movedOwner.pid))
      && isAlive(Number(movedOwner.pid))
    ) {
      // A live process replaced the lock before our rename; restore it safely.
      try { renameSync(quarantine, path); } catch { /* Another owner took the path. */ }
      return { reclaimed: false, owner: movedOwner };
    }
  } catch {
    // Expected for missing/corrupt metadata; proceed with removing the quarantined stale dir.
  }
  try {
    rmSync(quarantine, { recursive: true, force: true });
  } catch {
    // The primary lock path is already free; ignore transient cleanup errors on the quarantine dir.
  }
  onReclaim?.({ path, reason, owner });
  return { reclaimed: true, owner };
}

export async function acquireDirectoryLock(
  path,
  waitSeconds,
  {
    pollIntervalMs = 2000,
    staleGraceMs = STALE_LOCK_GRACE_MS,
    isAlive = isProcessAlive,
    now = () => Date.now(),
    sleep = (ms) => new Promise((done) => setTimeout(done, ms)),
    isInterrupted = () => false,
    onReclaim = null,
  } = {},
) {
  const token = randomUUID();
  const ownerPath = join(path, "owner.json");
  const deadline = now() + waitSeconds * 1000;
  while (true) {
    if (isInterrupted()) {
      throw new Error(`Pre-push gate interrupted while waiting for slot lock at ${path}.`);
    }
    try {
      mkdirSync(path);
    } catch (error) {
      if (error.code !== "EEXIST") throw error;
      const stale = tryReclaimStaleLock(path, ownerPath, { isAlive, staleGraceMs, now, onReclaim });
      if (stale.reclaimed) continue;
      if (now() >= deadline) {
        const ownerDetail = stale.owner?.pid
          ? ` (held by PID ${stale.owner.pid}${stale.owner.started_at ? ` since ${stale.owner.started_at}` : ""})`
          : "";
        throw new Error(`Cargo slot is busy at ${path}${ownerDetail}. Wait for the current Cargo command to finish, then retry.`);
      }
      await sleep(Math.min(pollIntervalMs, Math.max(0, deadline - now())));
      continue;
    }
    try {
      writeFileSync(ownerPath, JSON.stringify({ token, pid: process.pid, started_at: new Date().toISOString() }), { flag: "wx" });
      const release = () => {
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
      release.token = token;
      return release;
    } catch (error) {
      try { unlinkSync(ownerPath); } catch (unlinkError) { if (unlinkError.code !== "ENOENT") throw unlinkError; }
      try { rmdirSync(path); } catch (rmdirError) { if (rmdirError.code !== "ENOENT") throw rmdirError; }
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

/**
 * Group existing changed Rust files by resolved crate edition and chunk into
 * Windows-safe batches while preserving full module-tree formatting checks.
 */
export function buildRustfmtSteps(
  rustFiles,
  root,
  { maxFiles = RUSTFMT_BATCH_MAX_FILES, maxArgChars = RUSTFMT_BATCH_MAX_ARG_CHARS } = {},
) {
  const defaultEdition = workspaceEdition(root);
  const byEdition = new Map();
  const manifestEditionCache = new Map();

  for (const file of rustFiles) {
    const path = resolve(root, file);
    if (!existsSync(path)) continue;
    const manifest = nearestManifest(file, root);
    let edition = defaultEdition;
    if (manifest) {
      if (!manifestEditionCache.has(manifest)) {
        const raw = packageSection(readFileSync(manifest, "utf8")).edition;
        manifestEditionCache.set(manifest, raw === "true" || !raw ? defaultEdition : raw);
      }
      edition = manifestEditionCache.get(manifest);
    }
    if (!byEdition.has(edition)) byEdition.set(edition, []);
    byEdition.get(edition).push(file);
  }

  const steps = [];
  const configPath = join(root, "rustfmt.toml");
  for (const edition of [...byEdition.keys()].sort()) {
    const files = byEdition.get(edition);
    let batch = [];
    let batchChars = 0;
    let batchIndex = 0;
    const flush = () => {
      if (batch.length === 0) return;
      batchIndex += 1;
      steps.push({
        id: `rustfmt-${edition}-${batchIndex}`,
        program: "rustfmt",
        args: ["--edition", edition, "--check", "--config-path", configPath, "--", ...batch],
        cwd: root,
        kind: "check",
        fileCount: batch.length,
      });
      batch = [];
      batchChars = 0;
    };

    for (const file of files) {
      const entryCost = file.length + 3; // path + quotes + space
      if (batch.length > 0 && (batch.length >= maxFiles || batchChars + entryCost > maxArgChars)) {
        flush();
      }
      batch.push(file);
      batchChars += entryCost;
    }
    flush();
  }
  return steps;
}

export function buildSteps(plan, root) {
  const steps = buildRustfmtSteps(plan.rustFiles, root);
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

function logFailureTail(step, result) {
  const stderrTail = readLogTail(result.stderr_log);
  const stdoutTail = (stderrTail.length === 0 || step.kind === "test") ? readLogTail(result.stdout_log) : [];
  if (stderrTail.length > 0) {
    console.error(`[pre-push] Last ${stderrTail.length} stderr line(s) from ${step.id}:`);
    for (const line of stderrTail) console.error(`[pre-push] | ${line}`);
  }
  if (stdoutTail.length > 0) {
    console.error(`[pre-push] Last ${stdoutTail.length} stdout line(s) from ${step.id}:`);
    for (const line of stdoutTail) console.error(`[pre-push] | ${line}`);
  }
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

  let interrupted = false;
  let stopChild = null;
  const onSignal = (signal) => {
    if (interrupted) return;
    interrupted = true;
    console.error(`[pre-push] Received ${signal}; terminating active verification step and releasing locks...`);
    stopChild?.();
  };
  process.on("SIGINT", onSignal);
  process.on("SIGTERM", onSignal);

  let exitCode = 0;
  try {
    for (const candidate of changeSet.candidates) {
      if (interrupted) {
        exitCode = 1;
        break;
      }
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
      const unlockCargo = await acquireDirectoryLock(join(target, ".cargo-slot"), waitSeconds, {
        isInterrupted: () => interrupted,
        onReclaim: ({ path, reason }) => console.warn(`[pre-push] Reclaimed stale lock at ${path} (${reason}).`),
      });
      let unlockDb = null;
      const reuseCheckout = canReuseCheckout(candidate.head);
      // Use the clean checkout directly when it matches candidate.head verbatim
      // so Cargo fingerprints stay warm; otherwise use a deterministic space-free
      // detached worktree under the serialized Cargo slot.
      const worktree = reuseCheckout ? ROOT : join(target, "pre-push-wt");
      try {
        // Check for external Cargo contention BEFORE worktree setup or rustfmt so
        // pushes never waste time before reporting an active background build.
        const initialQuiescence = await waitForCargoQuiescence({
          waitSeconds,
          isInterrupted: () => interrupted,
          onWait: ({ processes, elapsedMs }) => {
            const summary = processes.map((item) => `PID ${item.pid}`).join(", ");
            console.log(`[pre-push] Waiting for active Cargo process(es) (${summary}) to finish [${formatElapsed(elapsedMs)}/${formatElapsed(waitSeconds * 1000)}]...`);
          },
        });
        if (!initialQuiescence.ok) {
          exitCode = 1;
          console.error(`[pre-push] ${initialQuiescence.problem}`);
          break;
        }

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
          const fmtSteps = steps.filter((step) => step.id.startsWith("rustfmt-"));
          const fmtFileTotal = fmtSteps.reduce((sum, step) => sum + (step.fileCount ?? 1), 0);
          const majorSteps = steps.filter((step) => !step.id.startsWith("rustfmt-"));
          console.log(`[pre-push] ${candidate.head.slice(0, 12)}: ${plan.reason}; ${fmtFileTotal} rustfmt file(s) (${fmtSteps.length} batch(es)) + ${majorSteps.length} build/test stage(s) (${plan.workspaceWide ? "workspace tests" : `tests for ${plan.packages.map((item) => item.name).join(", ")}`})${reuseCheckout ? " [reusing clean checkout]" : ""}.`);
          const logDirectory = join(target, "pre-push-logs", `run-${randomUUID()}`);
          mkdirSync(logDirectory, { recursive: true });
          console.log(`[pre-push] Live step logs directory: ${logDirectory}`);
          const sherpaLibDir = resolveSherpaLibDir({ root: worktree });
          const environment = {
            ...sanitizedPowerShellEnv(process.env),
            CARGO_TARGET_DIR: target,
            CARGO_BUILD_JOBS: "1",
            CARGO_BUILD_WARNINGS: "deny",
            PHOENIX_CARGO_SLOT_HELD: unlockCargo.token,
            ...(sherpaLibDir ? { SHERPA_ONNX_LIB_DIR: sherpaLibDir } : {}),
          };
          if (sherpaLibDir) console.log(`[pre-push] Using Windows MD sherpa-onnx native library: ${sherpaLibDir}`);
          let fmtBatchesDone = 0;
          let fmtFilesDone = 0;
          let majorIndex = 0;
          const heartbeatMs = Number(process.env.PHOENIX_PRE_PUSH_HEARTBEAT_SECONDS ?? 30) * 1000;
          for (const step of steps) {
            if (interrupted) {
              exitCode = 1;
              break;
            }
            const isRustfmt = step.id.startsWith("rustfmt-");
            if (step.program === "cargo" || step.kind === "test") {
              const quiescence = await waitForCargoQuiescence({
                waitSeconds,
                isInterrupted: () => interrupted,
                onWait: ({ processes, elapsedMs }) => {
                  const summary = processes.map((item) => `PID ${item.pid}`).join(", ");
                  console.log(`[pre-push] Waiting for active Cargo process(es) (${summary}) before ${step.id} [${formatElapsed(elapsedMs)}/${formatElapsed(waitSeconds * 1000)}]...`);
                },
              });
              if (!quiescence.ok) {
                exitCode = 1;
                console.error(`[pre-push] ${quiescence.problem}`);
                break;
              }
            }
            if (step.kind === "test" && !unlockDb) {
              unlockDb = await acquireDirectoryLock(join(target, ".db-slot"), waitSeconds, {
                isInterrupted: () => interrupted,
                onReclaim: ({ path, reason }) => console.warn(`[pre-push] Reclaimed stale DB slot lock at ${path} (${reason}).`),
              });
            }
            if (!isRustfmt) {
              majorIndex += 1;
              console.log(`[pre-push] [${majorIndex}/${majorSteps.length}] Starting ${step.id}: ${commandLabel(step)}`);
            } else if (fmtBatchesDone === 0) {
              console.log(`[pre-push] [rustfmt] Checking formatting across ${fmtFileTotal} changed Rust file(s) in ${fmtSteps.length} batch(es)...`);
            }
            const result = await runStep(step, logDirectory, {
              timeoutSeconds,
              environment: { ...environment, ...step.environment },
              heartbeatMs,
              onChild: (stop) => { stopChild = stop; },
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
              logFailureTail(step, result);
              if (reuseCheckout && !canReuseCheckout(candidate.head)) {
                console.error(`[pre-push] Working tree changed while reusing checkout for ${candidate.head.slice(0, 12)}. Another editor or agent may have edited files mid-gate; inspect \`git status --short\` and retry.`);
              }
              if (outcome.noTests) console.error("[pre-push] A targeted test command ran zero tests; add or select a real regression test before pushing.");
              break;
            }
            if (isRustfmt) {
              fmtBatchesDone += 1;
              fmtFilesDone += step.fileCount ?? 1;
              if (fmtBatchesDone === fmtSteps.length || fmtBatchesDone % 10 === 0) {
                console.log(`[pre-push] [rustfmt] ${fmtFilesDone}/${fmtFileTotal} file(s) passed (${fmtBatchesDone}/${fmtSteps.length} batch(es)).`);
              }
            } else {
              const count = total ? ` (${total.passed} passed, ${total.failed} failed, ${total.skipped} skipped)` : "";
              console.log(`[pre-push] [${majorIndex}/${majorSteps.length}] ${step.id} passed in ${formatElapsed(result.duration_ms)}${count}.`);
            }
          }
          if (exitCode === 0) rmSync(logDirectory, { recursive: true, force: true });
        } finally {
          if (!reuseCheckout && existsSync(worktree)) {
            try {
              git(["worktree", "remove", "--force", worktree]);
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
  } finally {
    process.off("SIGINT", onSignal);
    process.off("SIGTERM", onSignal);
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
