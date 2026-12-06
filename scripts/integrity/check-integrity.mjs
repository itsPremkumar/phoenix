#!/usr/bin/env node
/**
 * Integrity ratchet for Phoenix Rust sources.
 *
 * Counts, across crates/ ** / *.rs:
 *   - unsafe sites: `unsafe {`, `unsafe fn`, `unsafe impl`
 *   - lint suppressions: `#[allow(`, `#[expect(`, `#![allow(`, `#![expect(`
 *
 * The checked-in baseline (scripts/integrity/integrity-baseline.json) records
 * the reviewed inventory. This script exits 1 when either total grows, prints
 * per-crate deltas, and only rewrites the baseline with --write when the
 * inventory decreased (never when it grew).
 *
 * Usage:
 *   node scripts/integrity/check-integrity.mjs
 *   node scripts/integrity/check-integrity.mjs --write
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
export const DEFAULT_ROOT = path.resolve(SCRIPT_DIR, "../..");
export const DEFAULT_BASELINE = path.join("scripts", "integrity", "integrity-baseline.json");

const UNSAFE_PATTERN = /\bunsafe\s+(?=\{|\bfn\b|\bimpl\b)/g;
const ALLOW_EXPECT_PATTERN = /#!?\[(?:allow|expect)\s*\(/g;
const SKIP_DIRECTORIES = new Set([".git", "node_modules", "target"]);

function countMatches(source, pattern) {
  return [...source.matchAll(pattern)].length;
}

function rustFiles(directory, out = []) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (SKIP_DIRECTORIES.has(entry.name)) continue;
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) rustFiles(full, out);
    else if (entry.name.endsWith(".rs")) out.push(full);
  }
  return out;
}

function owningCrate(root, file) {
  const cratesRoot = path.join(root, "crates");
  let directory = path.dirname(file);
  while (directory.startsWith(cratesRoot)) {
    if (fs.existsSync(path.join(directory, "Cargo.toml"))) {
      return path.relative(root, directory).split(path.sep).join("/");
    }
    const parent = path.dirname(directory);
    if (parent === directory) break;
    directory = parent;
  }
  return "crates/(no manifest)";
}

/**
 * Measure the current inventory under `<root>/crates`.
 * @returns {{ totals: { unsafe: number, allowExpect: number }, crates: Record<string, { unsafe: number, allowExpect: number }> }}
 */
export function scanCrates(root = DEFAULT_ROOT) {
  const cratesRoot = path.join(root, "crates");
  if (!fs.existsSync(cratesRoot)) {
    throw new Error(`Missing crates directory: ${cratesRoot}`);
  }
  const crates = {};
  const totals = { unsafe: 0, allowExpect: 0 };
  for (const file of rustFiles(cratesRoot).sort()) {
    const source = fs.readFileSync(file, "utf8");
    const unsafe = countMatches(source, UNSAFE_PATTERN);
    const allowExpect = countMatches(source, ALLOW_EXPECT_PATTERN);
    if (!unsafe && !allowExpect) continue;
    const crate = owningCrate(root, file);
    const entry = crates[crate] ?? { unsafe: 0, allowExpect: 0 };
    entry.unsafe += unsafe;
    entry.allowExpect += allowExpect;
    crates[crate] = entry;
    totals.unsafe += unsafe;
    totals.allowExpect += allowExpect;
  }
  return { totals, crates };
}

/** Compare a measurement with the reviewed baseline. */
export function compareToBaseline(current, baseline) {
  const priorTotals = baseline.totals ?? { unsafe: 0, allowExpect: 0 };
  const priorCrates = baseline.crates ?? {};
  const names = new Set([...Object.keys(priorCrates), ...Object.keys(current.crates)]);
  const deltas = [];
  for (const crate of [...names].sort()) {
    const before = priorCrates[crate] ?? { unsafe: 0, allowExpect: 0 };
    const after = current.crates[crate] ?? { unsafe: 0, allowExpect: 0 };
    const unsafe = after.unsafe - before.unsafe;
    const allowExpect = after.allowExpect - before.allowExpect;
    if (unsafe || allowExpect) deltas.push({ crate, unsafe, allowExpect });
  }
  const unsafeDelta = current.totals.unsafe - priorTotals.unsafe;
  const allowExpectDelta = current.totals.allowExpect - priorTotals.allowExpect;
  return {
    deltas,
    unsafeDelta,
    allowExpectDelta,
    increased: unsafeDelta > 0 || allowExpectDelta > 0,
    decreased: unsafeDelta < 0 || allowExpectDelta < 0,
  };
}

export function formatDelta(value) {
  return value > 0 ? `+${value}` : `${value}`;
}

export function formatReport(current, comparison, baseline) {
  const lines = [
    `Integrity inventory: ${current.totals.unsafe} unsafe site(s), ${current.totals.allowExpect} allow/expect attribute(s)`,
    `Baseline (${baseline.measured ?? "unrecorded"}): ${baseline.totals?.unsafe ?? 0} unsafe, ${baseline.totals?.allowExpect ?? 0} allow/expect`,
  ];
  if (comparison.deltas.length === 0) {
    lines.push("Per-crate deltas: none");
  } else {
    lines.push("Per-crate deltas:");
    for (const delta of comparison.deltas) {
      const parts = [];
      if (delta.unsafe) parts.push(`unsafe ${formatDelta(delta.unsafe)}`);
      if (delta.allowExpect) parts.push(`allow/expect ${formatDelta(delta.allowExpect)}`);
      lines.push(`  ${delta.crate}: ${parts.join(", ")}`);
    }
  }
  lines.push(
    `Totals delta: unsafe ${formatDelta(comparison.unsafeDelta)}, allow/expect ${formatDelta(comparison.allowExpectDelta)}`,
  );
  return lines.join("\n");
}

function baselineSnapshot(current) {
  return {
    schema_version: 1,
    measured: new Date().toISOString().slice(0, 10),
    note: "Ratchet baseline for unsafe sites and allow/expect attributes in crates/**/*.rs. Regenerate with --write only after the inventory decreased.",
    totals: current.totals,
    crates: current.crates,
  };
}

export function writeBaseline(baselinePath, current) {
  fs.mkdirSync(path.dirname(baselinePath), { recursive: true });
  fs.writeFileSync(baselinePath, `${JSON.stringify(baselineSnapshot(current), null, 2)}\n`);
}

/** Run the ratchet. Returns the process exit code. */
export function run({ root = DEFAULT_ROOT, baselinePath, write = false, log = console.log, error = console.error } = {}) {
  const resolvedBaseline = baselinePath ?? path.join(root, DEFAULT_BASELINE);
  let current;
  try {
    current = scanCrates(root);
  } catch (cause) {
    error(`Integrity check failed: ${cause.message}`);
    return 2;
  }
  if (!fs.existsSync(resolvedBaseline)) {
    error(`Missing baseline ${resolvedBaseline}; create one with --write after review.`);
    return 2;
  }
  const baseline = JSON.parse(fs.readFileSync(resolvedBaseline, "utf8"));
  const comparison = compareToBaseline(current, baseline);
  log(formatReport(current, comparison, baseline));

  if (comparison.increased) {
    error("Integrity ratchet failed: inventory increased. Remove the new unsafe/suppression or justify it in review.");
    return 1;
  }
  if (write) {
    if (!comparison.decreased) {
      log("Nothing to write: inventory did not decrease.");
      return 0;
    }
    writeBaseline(resolvedBaseline, current);
    log(`Updated ${path.relative(root, resolvedBaseline)} after a decrease.`);
    return 0;
  }
  log("Integrity ratchet passed: no increase.");
  return 0;
}

const invokedDirectly = process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;
if (invokedDirectly) {
  process.exitCode = run({ write: process.argv.includes("--write") });
}
