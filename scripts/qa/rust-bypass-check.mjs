#!/usr/bin/env node
/**
 * Reject unreviewed growth in Rust unsafe code and diagnostic suppressions.
 *
 * Existing platform FFI and legacy lint allowances are inventoried in the
 * baseline. Any new site requires an explicit baseline diff for review. Broad
 * warning/Clippy suppressions and compiler lint-cap overrides are always
 * forbidden. This is a guardrail; it does not prove unsafe code is sound.
 *
 * Usage:
 *   node scripts/qa/rust-bypass-check.mjs
 *   node scripts/qa/rust-bypass-check.mjs --update-baseline
 *   node scripts/qa/rust-bypass-check.mjs --force-baseline
 *
 * --update-baseline writes the inventory only when it is equal to or smaller
 * than the reviewed baseline. It runs the normal policy checks first and
 * refuses (non-zero exit, no write) when any file, unsafe-site, or suppression
 * count would grow, or when entries are replaced rather than simply removed
 * (for example a new suppression in a file that also dropped another).
 * --force-baseline is the intentional-reset escape hatch: it writes the
 * current tree after printing every per-file delta it absorbs, but still
 * refuses broad diagnostic suppressions and compiler lint-cap overrides.
 */
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const BASELINE_PATH = path.join(ROOT, "scripts/qa/rust-bypass-baseline.json");
const BASELINE_NOTE = "Reviewed inventory of pre-existing Rust unsafe sites and lint suppressions. New sites require safety/lint review and a visible baseline diff.";
const args = process.argv.slice(2);
const updateBaseline = args.includes("--update-baseline");
const forceBaseline = args.includes("--force-baseline");
const violations = [];

if (updateBaseline && forceBaseline) {
  console.error("Use either --update-baseline or --force-baseline, not both.");
  process.exit(2);
}

const repositoryFiles = execFileSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], {
    cwd: ROOT,
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
  });
const allFiles = [...new Set(repositoryFiles.split("\0").filter(Boolean))];
function trackedFiles(extension) {
  return allFiles.filter((file) => file.toLowerCase().endsWith(extension));
}

function rustMetrics(relativePath) {
  const source = fs.readFileSync(path.join(ROOT, relativePath), "utf8");
  const suppressions = [];
  const attrs = [
    /#!?\s*\[(?:allow|expect)\s*\(([^)]*)\)\s*\]/gs,
    /#\s*\[cfg_attr\([^\r\n]*?\b(?:allow|expect)\s*\(([^)]*)\)[^\r\n]*?\)\s*\]/g,
  ];
  for (const attr of attrs) {
    for (const match of source.matchAll(attr)) {
      const body = match[1];
      if (/\b(?:warnings|clippy::(?:all|pedantic|nursery|restriction))\b/.test(body)) {
        const line = source.slice(0, match.index).split("\n").length;
        violations.push(`${relativePath}:${line}: broad diagnostic suppression is forbidden (${body.trim()})`);
      }
      suppressions.push(body.replace(/\s+/g, " ").trim());
    }
  }
  const unsafeSites = [
    ...source.matchAll(/\bunsafe\s+(?:\{|fn\b|impl\b|trait\b|extern\b)|#\s*\[\s*unsafe\s*\(|\bstatic\s+mut\b/g),
  ]
    .map((match) => source.slice(0, match.index).split("\n").length)
    .map((line) => source.split("\n")[line - 1].trim());
  return { unsafeSites, suppressions };
}

function multisetDelta(candidateEntries, approvedEntries) {
  const remaining = new Map();
  for (const entry of approvedEntries) remaining.set(entry, (remaining.get(entry) ?? 0) + 1);
  const added = [];
  for (const entry of candidateEntries) {
    const count = remaining.get(entry) ?? 0;
    if (count === 0) added.push(entry);
    else remaining.set(entry, count - 1);
  }
  const removed = [];
  for (const [entry, count] of remaining) {
    for (let index = 0; index < count; index += 1) removed.push(entry);
  }
  return { added, removed };
}

const rustFiles = trackedFiles(".rs").sort();
const current = Object.fromEntries(rustFiles.map((file) => [file, rustMetrics(file)]));

function readBaseline() {
  if (!fs.existsSync(BASELINE_PATH)) return null;
  return JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"));
}

function writeBaseline() {
  fs.writeFileSync(BASELINE_PATH, `${JSON.stringify({
    schema_version: 1,
    note: BASELINE_NOTE,
    files: current,
  }, null, 2)}\n`);
}

function baselineDelta(baseline) {
  const entries = [];
  let addedFiles = 0;
  let removedFiles = 0;
  for (const [file, metrics] of Object.entries(current)) {
    const prior = baseline.files[file];
    const approvedUnsafe = Array.isArray(prior?.unsafeSites) ? prior.unsafeSites : [];
    const approvedSuppressions = Array.isArray(prior?.suppressions) ? prior.suppressions : [];
    const unsafe = multisetDelta(metrics.unsafeSites, approvedUnsafe);
    const suppressions = multisetDelta(metrics.suppressions, approvedSuppressions);
    if (!prior) addedFiles += 1;
    const changed = !prior
      || unsafe.added.length || unsafe.removed.length
      || suppressions.added.length || suppressions.removed.length;
    if (changed) {
      entries.push({
        file,
        isNew: !prior,
        unsafe: { prior: approvedUnsafe.length, next: metrics.unsafeSites.length, ...unsafe },
        suppressions: { prior: approvedSuppressions.length, next: metrics.suppressions.length, ...suppressions },
      });
    }
  }
  for (const file of Object.keys(baseline.files)) {
    if (!current[file]) {
      removedFiles += 1;
      entries.push({ file, isRemoved: true });
    }
  }
  return { entries, addedFiles, removedFiles };
}

function describeDelta(entry) {
  if (entry.isRemoved) return `${entry.file}: removed from inventory`;
  const parts = [];
  if (entry.isNew) parts.push("new file");
  for (const [label, delta] of [["unsafe sites", entry.unsafe], ["lint suppressions", entry.suppressions]]) {
    const change = delta.next - delta.prior;
    if (change !== 0) {
      parts.push(`${label} ${delta.prior} -> ${delta.next} (${change > 0 ? "+" : ""}${change})`);
    } else if (delta.added.length || delta.removed.length) {
      parts.push(`${label} replaced (${delta.next})`);
    }
  }
  if (!parts.length) parts.push("unchanged");
  return `${entry.file}: ${parts.join(", ")}`;
}

function deltaDetails(entry) {
  if (entry.isRemoved) return [];
  return [
    ...entry.unsafe.added.map((site) => `+ unsafe: ${site}`),
    ...entry.unsafe.removed.map((site) => `- unsafe: ${site}`),
    ...entry.suppressions.added.map((suppression) => `+ suppression: ${suppression}`),
    ...entry.suppressions.removed.map((suppression) => `- suppression: ${suppression}`),
  ];
}

function increaseReasons(delta) {
  const reasons = [];
  if (delta.addedFiles) reasons.push(`${delta.addedFiles} new Rust file(s) would be added to the inventory`);
  for (const entry of delta.entries) {
    if (entry.isRemoved) continue;
    if (entry.unsafe.added.length) {
      reasons.push(`${entry.file}: ${entry.unsafe.added.length} new unsafe site(s) (${entry.unsafe.prior} -> ${entry.unsafe.next})`);
    }
    if (entry.suppressions.added.length) {
      reasons.push(`${entry.file}: ${entry.suppressions.added.length} new lint suppression(s) (${entry.suppressions.prior} -> ${entry.suppressions.next})`);
    }
  }
  return reasons;
}

function checkBaseline(baseline) {
  const delta = baselineDelta(baseline);
  for (const entry of delta.entries) {
    if (entry.isRemoved) {
      console.log(`Inventory note: removed Rust file ${entry.file}`);
      continue;
    }
    if (entry.unsafe.added.length) {
      violations.push(`${entry.file}: ${entry.unsafe.added.length} unreviewed unsafe site(s); document/review the safety boundary and update the baseline`);
    }
    if (entry.suppressions.added.length) {
      violations.push(`${entry.file}: ${entry.suppressions.added.length} unreviewed lint suppression(s); fix the diagnostic or document a narrow reviewed exception`);
    }
  }
  return delta;
}

function checkConfigBypasses() {
  const configFiles = [
    ...trackedFiles(".toml"),
    ...trackedFiles(".yml"),
    ...trackedFiles(".yaml"),
    ...trackedFiles(".ps1"),
    ...trackedFiles(".sh"),
    ...trackedFiles(".cmd"),
    ...trackedFiles(".bat"),
  ];
  for (const file of [...new Set(configFiles)]) {
    const fullPath = path.join(ROOT, file);
    if (!fs.existsSync(fullPath)) continue;
    const source = fs.readFileSync(fullPath, "utf8");
    const lines = source.split(/\r?\n/);
    let findingLine = null;
    for (let index = 0; index < lines.length && findingLine === null; index += 1) {
      const line = lines[index];
      const setting = /\b(?:CARGO_BUILD_WARNINGS|build\.warnings|warnings)\s*[:=]\s*["']?(?:allow|warn)\b|\b(?:clippy::(?:all|pedantic|nursery|restriction)|unsafe_code)\s*=\s*["']?(?:allow|warn)\b|\bRUSTC_BOOTSTRAP\s*[:=]\s*["']?(?:1|true)\b/i.test(line);
      const rustFlagsAssignment = /\b(?:RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|rustflags)\s*[:=]/i.test(line);
      let compilerArgs = rustFlagsAssignment ? line : "";
      if (rustFlagsAssignment && /\[/.test(line) && !/\]/.test(line)) {
        let end = index + 1;
        while (end < lines.length && !/\]/.test(lines[end])) {
          compilerArgs += `\n${lines[end]}`;
          end += 1;
        }
        if (end < lines.length) compilerArgs += `\n${lines[end]}`;
      }
      const rustcInvocation = /(?:^|[;|&:]\s*)(?:&\s*)?rustc(?:\.exe)?\b/i.test(line);
      const cargoRustcArguments = /\bcargo(?:\.exe)?\s+(?:rustc|clippy|check|build|test)\b/i.test(line)
        && /(?:^|\s)--(?:\s|$)/.test(line);
      if (!rustFlagsAssignment && (rustcInvocation || cargoRustcArguments)) compilerArgs = line;
      const bypassFlag = /(?:^|[\s,"'])-A(?:\s*["']?\s*,\s*["']?\s*|\s+|)[\w:-]+|--cap-lints(?:=|\s+)(?:allow|warn)\b|--force-warn\b/i.test(compilerArgs);
      if (setting || bypassFlag) findingLine = index + 1;
    }
    if (findingLine !== null) {
      violations.push(`${file}:${findingLine}: compiler lint suppression/cap override is forbidden`);
    }
  }
}

const baseline = readBaseline();

if (updateBaseline) {
  if (!baseline) {
    console.error(`Missing ${path.relative(ROOT, BASELINE_PATH)}; --update-baseline needs an existing inventory. Use --force-baseline for an intentional initial or reset write.`);
    process.exit(2);
  }
  const delta = checkBaseline(baseline);
  checkConfigBypasses();
  const reasons = increaseReasons(delta);
  if (reasons.length || violations.length) {
    console.error(`Refusing to update Rust bypass inventory (${reasons.length} increase(s), ${violations.length} policy finding(s)); baseline not written.`);
    for (const reason of reasons) console.error(`  - ${reason}`);
    for (const violation of violations) console.error(`  - ${violation}`);
    console.error("Use --force-baseline to intentionally reset the inventory after review.");
    process.exit(1);
  }
  writeBaseline();
  console.log(`Updated Rust bypass inventory: ${rustFiles.length} Rust files -> ${path.relative(ROOT, BASELINE_PATH)}`);
  for (const entry of delta.entries) {
    if (entry.isRemoved) continue;
    if (entry.unsafe.removed.length || entry.suppressions.removed.length) console.log(`  - ${describeDelta(entry)}`);
  }
  process.exit(0);
}

if (forceBaseline) {
  const delta = baseline ? baselineDelta(baseline) : null;
  checkConfigBypasses();
  if (violations.length) {
    console.error(`Rust bypass policy failed (${violations.length} finding(s)); baseline not written:`);
    for (const violation of violations) console.error(`  - ${violation}`);
    process.exit(1);
  }
  writeBaseline();
  console.log(`Forced Rust bypass inventory update: ${rustFiles.length} Rust files -> ${path.relative(ROOT, BASELINE_PATH)}`);
  if (!delta) {
    console.log("  - initial inventory written (no prior baseline to diff)");
  } else {
    const changed = delta.entries.filter((entry) => entry.isRemoved
      || (entry.isNew && (entry.unsafe.next > 0 || entry.suppressions.next > 0))
      || entry.unsafe.added.length || entry.unsafe.removed.length
      || entry.suppressions.added.length || entry.suppressions.removed.length);
    const summary = ["unsafe", "suppressions"].map((field) => {
      const added = delta.entries.reduce((total, entry) => total + (entry.isRemoved ? 0 : entry[field].added.length), 0);
      const removed = delta.entries.reduce((total, entry) => total + (entry.isRemoved ? 0 : entry[field].removed.length), 0);
      return `${field} +${added}/-${removed}`;
    });
    console.log(`  - absorbed: ${summary.join(", ")}, files +${delta.addedFiles}/-${delta.removedFiles}`);
    for (const entry of changed) {
      console.log(`  - ${describeDelta(entry)}`);
      for (const detail of deltaDetails(entry)) console.log(`      ${detail}`);
    }
    if (!changed.length) console.log("  - no per-file deltas");
  }
  process.exit(0);
}

if (!baseline) {
  console.error(`Missing ${path.relative(ROOT, BASELINE_PATH)}; create and review the initial inventory.`);
  process.exit(2);
}

checkBaseline(baseline);
checkConfigBypasses();

if (violations.length) {
  console.error(`Rust bypass policy failed (${violations.length} finding(s)):`);
  for (const violation of violations) console.error(`  - ${violation}`);
  process.exit(1);
}

const unsafeCount = Object.values(current).reduce((total, item) => total + item.unsafeSites.length, 0);
const suppressionCount = Object.values(current).reduce((total, item) => total + item.suppressions.length, 0);
console.log(`Rust bypass policy passed: ${rustFiles.length} Rust files; ${unsafeCount} inventoried unsafe sites; ${suppressionCount} inventoried lint-suppression attributes; no unreviewed growth or broad compiler bypasses.`);
