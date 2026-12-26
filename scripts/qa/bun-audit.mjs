#!/usr/bin/env node
/**
 * Frontend dependency audit gate.
 * Runs `bun audit --json` in frontend/ and fails on unallowlisted vulnerabilities.
 *
 * Usage:
 *   node scripts/qa/bun-audit.mjs
 *   node scripts/qa/bun-audit.mjs --report path/to/bun-audit.json --allowlist config/bun-audit-allowlist.json
 */
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const FRONTEND = path.join(ROOT, "frontend");

function argValue(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

function loadAllowlist(filePath) {
  if (!filePath || !fs.existsSync(filePath)) return [];
  const data = JSON.parse(fs.readFileSync(filePath, "utf8"));
  const entries = Array.isArray(data.advisories) ? data.advisories : [];
  const now = new Date().toISOString().slice(0, 10);
  return entries.map((entry) => {
    if (!entry.id || !entry.package || !entry.expires || !entry.reason) {
      throw new Error(`Invalid allowlist entry in ${filePath}: ${JSON.stringify(entry)}`);
    }
    if (entry.expires < now) {
      throw new Error(`Expired bun audit allowlist entry ${entry.id} (${entry.package}) expired ${entry.expires}`);
    }
    return entry;
  });
}

export function evaluateAudit(report, allowlist = []) {
  let advisories = [];
  if (Array.isArray(report?.advisories)) {
    advisories = report.advisories;
  } else if (Array.isArray(report?.vulnerabilities)) {
    advisories = report.vulnerabilities;
  } else if (report?.advisories && typeof report.advisories === "object" && Object.values(report.advisories).length) {
    advisories = Object.values(report.advisories);
  } else if (report && typeof report === "object") {
    // Bun 1.x `bun audit --json` returns `{ "<package>": [ { id, url, title, severity, ... } ] }`.
    for (const [pkg, entries] of Object.entries(report)) {
      if (!Array.isArray(entries)) continue;
      for (const item of entries) {
        if (item && typeof item === "object") {
          advisories.push({ module_name: pkg, ...item });
        }
      }
    }
  }

  const normalized = advisories.map((item) => ({
    id: String(item.id ?? item.url ?? item.name ?? "unknown"),
    package: String(item.module_name ?? item.package ?? item.name ?? "unknown"),
    severity: String(item.severity ?? item.level ?? "unknown").toLowerCase(),
    title: String(item.title ?? item.description ?? ""),
    url: String(item.url ?? item.advisory ?? ""),
  }));

  const allowed = new Set(allowlist.map((entry) => `${entry.id}::${entry.package}`));
  const failures = normalized.filter((item) => !allowed.has(`${item.id}::${item.package}`));
  return { advisories: normalized, failures };
}

function runBunAudit() {
  const result = spawnSync("bun", ["audit", "--json"], {
    cwd: FRONTEND,
    encoding: "utf8",
    shell: process.platform === "win32",
    env: process.env,
    maxBuffer: 32 * 1024 * 1024,
  });
  if (result.error) throw result.error;
  const output = `${result.stdout ?? ""}\n${result.stderr ?? ""}`.trim();
  if (!output) {
    return { status: result.status ?? 1, report: { advisories: [] } };
  }
  try {
    return { status: result.status ?? 0, report: JSON.parse(output) };
  } catch {
    // bun audit may emit non-JSON preamble; try to find JSON object.
    const start = output.indexOf("{");
    const end = output.lastIndexOf("}");
    if (start >= 0 && end > start) {
      return { status: result.status ?? 0, report: JSON.parse(output.slice(start, end + 1)) };
    }
    throw new Error(`bun audit did not return JSON. Output:\n${output.slice(0, 4000)}`);
  }
}

function main() {
  const reportPath = argValue("--report");
  const allowlistPath = path.resolve(ROOT, argValue("--allowlist") ?? "config/bun-audit-allowlist.json");
  const allowlist = loadAllowlist(allowlistPath);
  const { status, report } = reportPath
    ? { status: 0, report: JSON.parse(fs.readFileSync(path.resolve(ROOT, reportPath), "utf8")) }
    : runBunAudit();

  const { advisories, failures } = evaluateAudit(report, allowlist);
  console.log(`Frontend dependency audit: ${advisories.length} advisories, ${failures.length} unallowlisted.`);
  if (failures.length) {
    for (const item of failures) {
      console.error(`- [${item.severity}] ${item.package}: ${item.title} (${item.id}) ${item.url}`.trim());
    }
    process.exit(1);
  }
  if (status !== 0 && advisories.length === 0) {
    console.error(`bun audit exited ${status} but no advisories were parsed; failing closed.`);
    process.exit(status || 1);
  }
  console.log("Frontend dependency audit passed.");
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) main();
