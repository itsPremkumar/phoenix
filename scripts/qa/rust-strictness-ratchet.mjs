#!/usr/bin/env node
/**
 * Monotonic ratchet for Rust strictness.
 *
 * Three properties are tracked for every workspace member:
 *   1. the manifest inherits `[workspace.lints]` (`[lints] workspace = true`);
 *   2. a crate with zero unsafe sites declares `#![forbid(unsafe_code)]`;
 *   3. neither count may regress.
 *
 * The inherited-lints count may only grow and the "zero unsafe but no forbid"
 * count may only shrink. Existing unsafe sites are already inventoried by
 * `scripts/qa/rust-bypass-check.mjs`; this script does not duplicate that
 * authority, it only decides whether a crate is eligible for `forbid`.
 *
 * Usage:
 *   node scripts/qa/rust-strictness-ratchet.mjs
 *   node scripts/qa/rust-strictness-ratchet.mjs --update
 *   node scripts/qa/rust-strictness-ratchet.mjs --force-baseline
 *
 * `--update` rewrites the baseline only when every metric stayed equal or
 * improved. `--force-baseline` is the reviewed reset escape hatch: it prints
 * the absorbed deltas and writes the current state.
 */
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const BASELINE = "scripts/qa/rust-strictness-baseline.json";
const BASELINE_NOTE =
  "Reviewed baseline for the Rust strictness ratchet. nonInheritors and cratesMissingForbid may only shrink.";
const UNSAFE_SITE = /\bunsafe\s+(?:\{|fn\b|impl\b|trait\b|extern\b)|#\s*\[\s*unsafe\s*\(|\bstatic\s+mut\b/g;
const FORBID_UNSAFE = /#!\[forbid\(unsafe_code\)\]/;

/**
 * True when the manifest has a `[lints]` table containing `workspace = true`.
 * `[lints.rust]` or `workspace = true` in another table do not count.
 */
export function manifestInheritsLints(source) {
  let inLints = false;
  for (const raw of source.split(/\r?\n/)) {
    const line = raw.trim();
    const header = line.replace(/\s+#.*$/, "");
    if (header.startsWith("[")) {
      inLints = header === "[lints]";
      continue;
    }
    if (inLints && /^workspace\s*=\s*true\b/.test(line)) return true;
  }
  return false;
}

function unsafeSiteCount(source) {
  return [...source.matchAll(UNSAFE_SITE)].length;
}

function hasForbidUnsafe(crateDir) {
  return ["src/lib.rs", "src/main.rs", "lib.rs", "mod.rs"].some((relative) => {
    const file = path.join(crateDir, relative);
    return fs.existsSync(file) && FORBID_UNSAFE.test(fs.readFileSync(file, "utf8"));
  });
}

/**
 * Every Rust source under a package, skipping build output and nested
 * packages (fixtures that carry their own Cargo.toml are not this crate).
 */
function rustFiles(dir, root = dir) {
  const files = [];
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return files;
  }
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "target" || entry.name === "node_modules") continue;
      if (full !== root && fs.existsSync(path.join(full, "Cargo.toml"))) continue;
      files.push(...rustFiles(full, root));
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      files.push(full);
    }
  }
  return files;
}

/** Per-member strictness metrics from workspace metadata. */
export function scanCrates(root, metadata) {
  const entries = [];
  for (const pkg of metadata.packages ?? []) {
    const crateDir = path.dirname(pkg.manifest_path);
    let unsafeSites = 0;
    for (const file of rustFiles(crateDir)) {
      unsafeSites += unsafeSiteCount(fs.readFileSync(file, "utf8"));
    }
    entries.push({
      name: pkg.name,
      manifest: path.relative(root, pkg.manifest_path).split(path.sep).join("/"),
      inheritsLints: manifestInheritsLints(fs.readFileSync(pkg.manifest_path, "utf8")),
      hasForbidUnsafe: hasForbidUnsafe(crateDir),
      unsafeSites,
    });
  }
  return entries.sort((left, right) => left.manifest.localeCompare(right.manifest));
}

/** The ratcheted totals for one scan. */
export function summarize(entries) {
  return {
    members: entries.length,
    nonInheritors: entries.filter((entry) => !entry.inheritsLints).length,
    cratesMissingForbid: entries.filter((entry) => entry.unsafeSites === 0 && !entry.hasForbidUnsafe)
      .length,
    cratesWithUnsafe: entries.filter((entry) => entry.unsafeSites > 0).length,
    unsafeSites: entries.reduce((total, entry) => total + entry.unsafeSites, 0),
  };
}

/** Compare a scan with the baseline. Regressions block; improvements ratchet. */
export function compareToBaseline(current, baseline) {
  const violations = [];
  if (current.nonInheritors > baseline.nonInheritors) {
    violations.push(
      `non-inheriting crates grew: ${baseline.nonInheritors} -> ${current.nonInheritors}`,
    );
  }
  if (current.cratesMissingForbid > baseline.cratesMissingForbid) {
    violations.push(
      `crates missing forbid(unsafe_code) grew: ${baseline.cratesMissingForbid} -> ${current.cratesMissingForbid}`,
    );
  }
  const tightened =
    current.nonInheritors < baseline.nonInheritors ||
    current.cratesMissingForbid < baseline.cratesMissingForbid;
  return { regressed: violations.length > 0, tightened, violations };
}

function baselineDocument(summary) {
  return {
    schema_version: 1,
    note: BASELINE_NOTE,
    nonInheritors: summary.nonInheritors,
    cratesMissingForbid: summary.cratesMissingForbid,
  };
}

export function writeBaseline(file, summary) {
  fs.writeFileSync(file, `${JSON.stringify(baselineDocument(summary), null, 2)}\n`);
}

function describe(summary) {
  return `members=${summary.members} lint-inheritors=${summary.members - summary.nonInheritors} non-inheritors=${summary.nonInheritors} missing-forbid=${summary.cratesMissingForbid} crates-with-unsafe=${summary.cratesWithUnsafe} unsafe-sites=${summary.unsafeSites}`;
}

/** Run one check or update. Returns the process exit code. */
export function run({ root, metadata, update = false, force = false, log = console.log, error = console.error }) {
  if (update && force) {
    error("Use either --update or --force-baseline, not both.");
    return 2;
  }
  const baselinePath = path.join(root, BASELINE);
  const summary = summarize(scanCrates(root, metadata));
  const baseline = fs.existsSync(baselinePath)
    ? JSON.parse(fs.readFileSync(baselinePath, "utf8"))
    : null;

  if (force) {
    if (baseline) {
      log(
        `Absorbed: non-inheritors ${baseline.nonInheritors} -> ${summary.nonInheritors}, missing forbids ${baseline.cratesMissingForbid} -> ${summary.cratesMissingForbid}`,
      );
    }
    writeBaseline(baselinePath, summary);
    log(`Wrote strictness baseline: ${describe(summary)}`);
    return 0;
  }

  if (!baseline) {
    error(`Missing ${BASELINE}; create it with --force-baseline after review.`);
    return 2;
  }

  const comparison = compareToBaseline(summary, baseline);
  if (comparison.regressed) {
    error(`Strictness ratchet failed (${comparison.violations.length} regression(s)):`);
    for (const violation of comparison.violations) error(`  - ${violation}`);
    return 1;
  }

  if (update) {
    if (comparison.tightened) {
      writeBaseline(baselinePath, summary);
      log(`Tightened strictness baseline: ${describe(summary)}`);
    } else {
      log(`Strictness ratchet unchanged (${describe(summary)}); baseline not rewritten.`);
    }
    return 0;
  }

  log(`Strictness ratchet passed: ${describe(summary)}`);
  return 0;
}

function loadMetadata() {
  return JSON.parse(
    execFileSync("cargo", ["metadata", "--locked", "--format-version", "1", "--no-deps"], {
      cwd: ROOT,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    }),
  );
}

function main() {
  const args = process.argv.slice(2);
  let metadata;
  try {
    metadata = loadMetadata();
  } catch (cause) {
    console.error(`cargo metadata failed: ${cause.message}`);
    process.exitCode = 2;
    return;
  }
  process.exitCode = run({
    root: ROOT,
    metadata,
    update: args.includes("--update"),
    force: args.includes("--force-baseline"),
  });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
