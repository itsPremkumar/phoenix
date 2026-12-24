#!/usr/bin/env node
/**
 * Coverage ratchet: fails when measured coverage drops below baseline.
 *
 * Usage:
 *   node scripts/qa/coverage-ratchet.mjs --check --summary coverage/coverage-summary.json --baseline config/coverage-baseline.json
 *   node scripts/qa/coverage-ratchet.mjs --write-baseline --summary coverage/coverage-summary.json --baseline config/coverage-baseline.json
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
function argValue(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}
function has(name) { return process.argv.includes(name); }

export function compare(summary, baseline, epsilon = 0.01) {
  const keys = ["lines", "statements", "functions", "branches"];
  const failures = [];
  for (const key of keys) {
    if (typeof baseline[key] !== "number") continue;
    const actual = Number(summary[key] ?? 0);
    if (actual + epsilon < baseline[key]) {
      failures.push(`${key}: ${actual} < baseline ${baseline[key]}`);
    }
  }
  return { ok: failures.length === 0, failures };
}

function readSummary(filePath) {
  const data = JSON.parse(fs.readFileSync(filePath, "utf8"));
  const total = data.total ?? data;
  const pick = (k) => {
    const v = total[k];
    if (typeof v === "number") return v;
    if (v && typeof v.pct === "number") return v.pct;
    return undefined;
  };
  return { lines: pick("lines"), statements: pick("statements"), functions: pick("functions"), branches: pick("branches") };
}

function main() {
  const summaryPath = path.resolve(ROOT, argValue("--summary") ?? "frontend/coverage/coverage-summary.json");
  const baselinePath = path.resolve(ROOT, argValue("--baseline") ?? "config/coverage-baseline.json");
  const epsilon = Number(argValue("--epsilon") ?? "0.01");
  const summary = readSummary(summaryPath);

  if (has("--write-baseline")) {
    if (fs.existsSync(baselinePath)) {
      const existing = JSON.parse(fs.readFileSync(baselinePath, "utf8"));
      const cmp = compare(summary, existing, epsilon);
      if (!cmp.ok) {
        console.error("Refusing to write coverage baseline: coverage regressed.");
        for (const f of cmp.failures) console.error(`- ${f}`);
        process.exit(1);
      }
    }
    fs.mkdirSync(path.dirname(baselinePath), { recursive: true });
    fs.writeFileSync(baselinePath, JSON.stringify({ measured: new Date().toISOString().slice(0, 10), ...summary }, null, 2) + "\n");
    console.log(`Wrote coverage baseline to ${path.relative(ROOT, baselinePath)}`);
    return;
  }

  if (!fs.existsSync(baselinePath)) {
    console.error(`Missing coverage baseline: ${path.relative(ROOT, baselinePath)}`);
    process.exit(2);
  }
  const baseline = JSON.parse(fs.readFileSync(baselinePath, "utf8"));
  const result = compare(summary, baseline, epsilon);
  console.log(`Coverage: lines=${summary.lines} statements=${summary.statements} functions=${summary.functions} branches=${summary.branches}`);
  if (!result.ok) {
    console.error("Coverage ratchet failed:");
    for (const f of result.failures) console.error(`- ${f}`);
    process.exit(1);
  }
  console.log("Coverage ratchet passed.");
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) main();
