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
 */
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const BASELINE_PATH = path.join(ROOT, "scripts/qa/rust-bypass-baseline.json");
const updateBaseline = process.argv.includes("--update-baseline");
const violations = [];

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
  const unsafeSites = [...source.matchAll(/\bunsafe\s+(?:\{|fn\b|impl\b|trait\b|extern\b)/g)]
    .map((match) => source.slice(0, match.index).split("\n").length)
    .map((line) => source.split("\n")[line - 1].trim());
  return { unsafeSites, suppressions };
}

function unreviewedEntries(currentEntries, approvedEntries) {
  const remaining = new Map();
  for (const entry of approvedEntries) remaining.set(entry, (remaining.get(entry) ?? 0) + 1);
  const added = [];
  for (const entry of currentEntries) {
    const count = remaining.get(entry) ?? 0;
    if (count === 0) added.push(entry);
    else remaining.set(entry, count - 1);
  }
  return added;
}

const rustFiles = trackedFiles(".rs").sort();
const current = Object.fromEntries(rustFiles.map((file) => [file, rustMetrics(file)]));

if (updateBaseline) {
  fs.writeFileSync(BASELINE_PATH, `${JSON.stringify({
    schema_version: 1,
    note: "Reviewed inventory of pre-existing Rust unsafe sites and lint suppressions. New sites require safety/lint review and a visible baseline diff.",
    files: current,
  }, null, 2)}\n`);
  console.log(`Updated Rust bypass inventory: ${rustFiles.length} Rust files → ${path.relative(ROOT, BASELINE_PATH)}`);
  process.exit(0);
}

if (!fs.existsSync(BASELINE_PATH)) {
  console.error(`Missing ${path.relative(ROOT, BASELINE_PATH)}; create and review the initial inventory.`);
  process.exit(2);
}

const baseline = JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"));
for (const [file, metrics] of Object.entries(current)) {
  const prior = baseline.files[file] ?? { unsafeSites: 0, suppressions: [] };
  const approvedUnsafe = Array.isArray(prior.unsafeSites) ? prior.unsafeSites : [];
  const addedUnsafe = unreviewedEntries(metrics.unsafeSites, approvedUnsafe);
  if (addedUnsafe.length) {
    violations.push(`${file}: ${addedUnsafe.length} unreviewed unsafe site(s); document/review the safety boundary and update the baseline`);
  }
  const addedSuppressions = unreviewedEntries(metrics.suppressions, prior.suppressions);
  if (addedSuppressions.length) {
    violations.push(`${file}: ${addedSuppressions.length} unreviewed lint suppression(s); fix the diagnostic or document a narrow reviewed exception`);
  }
}
for (const file of Object.keys(baseline.files)) {
  if (!current[file]) console.log(`Inventory note: removed Rust file ${file}`);
}

const configFiles = [
  ...trackedFiles(".toml"),
  ...trackedFiles(".yml"),
  ...trackedFiles(".yaml"),
  ...trackedFiles(".ps1"),
  ...trackedFiles(".sh"),
  ...trackedFiles(".cmd"),
  ...trackedFiles(".bat"),
];
const compilerBypass = /(?:\b(?:RUSTFLAGS|rustflags)\s*[:=][\s\S]{0,200}?(?:-A\s*(?:warnings|clippy::(?:all|pedantic|nursery|restriction))|--cap-lints(?:=|\s+)allow)|(?:^|\s)-A\s*warnings\b|--cap-lints(?:=|\s+)allow|\b(?:warnings|clippy::(?:all|pedantic|nursery|restriction))\s*=\s*["']?allow\b)/im;
for (const file of [...new Set(configFiles)]) {
  const source = fs.readFileSync(path.join(ROOT, file), "utf8");
  const match = compilerBypass.exec(source);
  if (match) {
    const line = source.slice(0, match.index).split("\n").length;
    violations.push(`${file}:${line}: compiler lint suppression/cap override is forbidden`);
  }
}

if (violations.length) {
  console.error(`Rust bypass policy failed (${violations.length} finding(s)):`);
  for (const violation of violations) console.error(`  - ${violation}`);
  process.exit(1);
}

const unsafeCount = Object.values(current).reduce((total, item) => total + item.unsafeSites.length, 0);
const suppressionCount = Object.values(current).reduce((total, item) => total + item.suppressions.length, 0);
console.log(`Rust bypass policy passed: ${rustFiles.length} Rust files; ${unsafeCount} inventoried unsafe sites; ${suppressionCount} inventoried lint-suppression attributes; no unreviewed growth or broad compiler bypasses.`);
