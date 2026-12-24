#!/usr/bin/env node
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  REQUIRED_CHECKS,
  compareChecks,
  extractRequiredChecks,
  main,
  parseArgs,
} from "./verify-required-checks.mjs";

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "verify-required-checks.mjs");

test("required check list includes security scan jobs", () => {
  assert.ok(REQUIRED_CHECKS.includes("Secret leak scan"));
  assert.ok(REQUIRED_CHECKS.includes("CodeQL (JavaScript/TypeScript)"));
});

test("required check list includes existing blocking workflow jobs", () => {
  for (const name of [
    "Repository safety and type checks",
    "Documentation consistency",
    "Rust, frontend and isolated E2E (ubuntu-latest)",
    "Rust, frontend and isolated E2E (windows-latest)",
    "Rust dependency security audit",
    "Rust formatting checks",
  ]) {
    assert.ok(REQUIRED_CHECKS.includes(name), `missing ${name}`);
  }
});

test("parseArgs accepts repo and branch", () => {
  assert.deepEqual(parseArgs(["--repo", "owner/name", "--branch", "main"]), {
    repo: "owner/name",
    branch: "main",
  });
  assert.deepEqual(parseArgs(["--repo=owner/name"]), { repo: "owner/name", branch: "main" });
});

test("extractRequiredChecks reads contexts from branch protection payload", () => {
  const names = extractRequiredChecks({
    required_status_checks: { contexts: ["Secret leak scan", "CodeQL (JavaScript/TypeScript)"] },
  });
  assert.deepEqual(names, ["Secret leak scan", "CodeQL (JavaScript/TypeScript)"]);
});

test("compareChecks reports missing and unexpected checks", () => {
  const result = compareChecks(["a", "b"], ["b", "c"]);
  assert.equal(result.ok, false);
  assert.deepEqual(result.missing, ["a"]);
  assert.deepEqual(result.extra, ["c"]);
});

test("main returns 2 when repo is missing (not verified / usage error)", () => {
  const messages = [];
  const originalError = console.error;
  console.error = (msg) => messages.push(String(msg));
  try {
    assert.equal(main([]), 2);
  } finally {
    console.error = originalError;
  }
  assert.ok(messages.some((line) => line.includes("--repo")));
});

test("CLI reports not verified when gh is unavailable", () => {
  const result = spawnSync(process.execPath, [SCRIPT, "--repo", "owner/name", "--branch", "main"], {
    encoding: "utf8",
    env: { ...process.env, PATH: "" },
  });
  assert.equal(result.status, 2);
  assert.match(`${result.stdout}${result.stderr}`, /NOT VERIFIED/);
});
