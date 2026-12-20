#!/usr/bin/env node
/**
 * Aggregate rustc/Clippy diagnostics from a Cargo JSON stream.
 *
 * Usage:
 *   node scripts/qa/rust-diagnostics-summary.mjs
 *
 * Spawns `cargo check --workspace --all-targets --locked -j 1
 * --message-format=json-diagnostic-rendered-ansi`, keeps every
 * `reason == "compiler-message"` entry, and writes one grouped inventory to
 * `target/qa/rust-diagnostics.json`:
 *
 *   - byLevel: count per rustc message level (error, warning, ...);
 *   - byCode: count per diagnostic code (`E0599`) or lint
 *     (`unused_variables`, `clippy::needless_return`);
 *   - byCrate: count per `crates/<group>/<crate>` taken from the first span,
 *     or `<workspace>` when the message has no workspace span;
 *   - diagnostics: every finding in stream order with its file, message and
 *     code explanation.
 *
 * The Cargo exit code is forwarded, so a failing check still fails after the
 * report is written. Child diagnostics (`message.children`, e.g. notes) are
 * not counted separately; only top-level compiler messages are.
 */
import fs from "node:fs";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const REPORT_PATH = path.join("target", "qa", "rust-diagnostics.json");

/** Group used for messages that do not point into a workspace crate. */
export const WORKSPACE_GROUP = "<workspace>";
/** Code bucket for messages rustc emitted without a code or lint name. */
const NO_CODE = "<none>";

const CARGO_ARGS = [
  "check",
  "--workspace",
  "--all-targets",
  "--locked",
  "-j",
  "1",
  "--message-format=json-diagnostic-rendered-ansi",
];

function codeOf(message) {
  const code = message.code;
  if (!code) return null;
  if (typeof code === "string") return code;
  return typeof code.code === "string" ? code.code : null;
}

function explanationOf(message) {
  const code = message.code;
  if (!code || typeof code !== "object") return null;
  return typeof code.explanation === "string" ? code.explanation : null;
}

/**
 * `crates/<group>/<crate>` for a workspace source path, else `<workspace>`.
 * Windows separators are normalized so a rustc path groups the same on every
 * host.
 */
export function crateFromFileName(fileName) {
  if (typeof fileName !== "string" || fileName === "") return WORKSPACE_GROUP;
  const segments = fileName
    .replaceAll("\\", "/")
    .split("/")
    .filter((segment) => segment !== "" && segment !== ".");
  if (segments.length >= 3 && segments[0] === "crates") {
    return `${segments[0]}/${segments[1]}/${segments[2]}`;
  }
  return WORKSPACE_GROUP;
}

/**
 * The rustc message inside one Cargo JSON line, or null for anything that is
 * not a `compiler-message` entry (progress lines, build-script events, ...).
 */
export function parseDiagnostic(line) {
  if (typeof line !== "string" || line.trim() === "") return null;
  let entry;
  try {
    entry = JSON.parse(line);
  } catch {
    return null;
  }
  if (entry === null || typeof entry !== "object" || entry.reason !== "compiler-message") {
    return null;
  }
  return entry.message && typeof entry.message === "object" ? entry.message : null;
}

/** Every compiler message in a full JSON stream, in stream order. */
export function parseStream(text) {
  const messages = [];
  for (const line of String(text).split(/\r?\n/)) {
    const message = parseDiagnostic(line);
    if (message) messages.push(message);
  }
  return messages;
}

function increment(counts, key) {
  counts.set(key, (counts.get(key) ?? 0) + 1);
}

function sortedCounts(counts) {
  const entries = [...counts.entries()].sort(([left], [right]) =>
    left < right ? -1 : left > right ? 1 : 0,
  );
  return Object.fromEntries(entries);
}

/**
 * Group compiler messages by level, code/lint and crate. Pure: no filesystem,
 * no process, no ordering surprises beyond the documented stream order.
 */
export function summarizeDiagnostics(messages) {
  const byLevel = new Map();
  const byCode = new Map();
  const byCrate = new Map();
  const diagnostics = [];

  for (const message of messages ?? []) {
    const level = typeof message.level === "string" ? message.level : "unknown";
    const code = codeOf(message);
    const firstSpan = Array.isArray(message.spans) ? message.spans[0] : undefined;
    const file = typeof firstSpan?.file_name === "string" ? firstSpan.file_name : null;
    const crate = crateFromFileName(file ?? undefined);

    increment(byLevel, level);
    increment(byCode, code ?? NO_CODE);
    increment(byCrate, crate);
    diagnostics.push({
      level,
      code,
      crate,
      file,
      message: typeof message.message === "string" ? message.message : "",
      explanation: explanationOf(message),
    });
  }

  return {
    schemaVersion: 1,
    total: diagnostics.length,
    byLevel: sortedCounts(byLevel),
    byCode: sortedCounts(byCode),
    byCrate: sortedCounts(byCrate),
    diagnostics,
  };
}

function table(title, counts) {
  const entries = Object.entries(counts);
  const width = entries.reduce((max, [key]) => Math.max(max, key.length), 0);
  return [
    `${title}:`,
    ...entries.map(([key, count]) => `  ${key.padEnd(width)}  ${count}`),
  ].join("\n");
}

/** Human-readable form of a summary, one table per grouping. */
export function renderSummary(summary) {
  return [
    `Rust diagnostics: total: ${summary.total}`,
    table("By level", summary.byLevel),
    table("By code / lint", summary.byCode),
    table("By crate", summary.byCrate),
  ].join("\n\n");
}

/** Read a child stream line by line, keeping only compiler messages. */
async function collectMessages(stream) {
  const messages = [];
  if (!stream) return messages;
  let pending = "";
  for await (const chunk of stream) {
    pending += chunk.toString("utf8");
    const lines = pending.split(/\r?\n/);
    pending = lines.pop() ?? "";
    for (const line of lines) {
      const message = parseDiagnostic(line);
      if (message) messages.push(message);
    }
  }
  const message = parseDiagnostic(pending);
  if (message) messages.push(message);
  return messages;
}

/**
 * Run the aggregator. `spawnImpl` is injectable so tests never invoke Cargo.
 * Returns the process exit code: Cargo's own code, or 2 when the check could
 * not be started or its output could not be read.
 */
export async function run({
  root,
  spawnImpl = spawn,
  log = console.log,
  error = console.error,
} = {}) {
  const child = spawnImpl("cargo", CARGO_ARGS, {
    cwd: root,
    stdio: ["ignore", "pipe", "inherit"],
  });

  let spawnError = null;
  const exit = new Promise((resolve) => {
    child.on("error", (cause) => {
      spawnError = cause;
      resolve(null);
    });
    child.on("close", (code) => resolve(code));
  });

  let messages;
  try {
    messages = await collectMessages(child.stdout);
  } catch (cause) {
    child.kill?.();
    error(`could not read cargo output: ${cause.message}`);
    return 2;
  }

  const exitCode = await exit;
  if (spawnError) {
    error(`cargo check failed to start: ${spawnError.message}`);
    return 2;
  }

  const summary = summarizeDiagnostics(messages);
  const reportFile = path.join(root, REPORT_PATH);
  fs.mkdirSync(path.dirname(reportFile), { recursive: true });
  fs.writeFileSync(reportFile, `${JSON.stringify(summary, null, 2)}\n`);
  log(renderSummary(summary));
  log(`\nWrote ${path.relative(root, reportFile).split(path.sep).join("/")}`);

  if (typeof exitCode !== "number") return 1;
  return exitCode;
}

async function main() {
  try {
    process.exitCode = await run({ root: ROOT });
  } catch (cause) {
    console.error(`rust-diagnostics-summary failed: ${cause.message}`);
    process.exitCode = 2;
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
