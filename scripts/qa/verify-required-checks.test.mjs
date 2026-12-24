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

test("required check list includes workflow and dependency review gates", () => {
  assert.ok(REQUIRED_CHECKS.includes("Actionlint / workflow lint"));
  assert.ok(REQUIRED_CHECKS.includes("Dependency review"));
  assert.ok(REQUIRED_CHECKS.includes("Build image and scan for vulnerabilities"));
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

test("parseArgs rejects missing flag values", () => {
  assert.throws(() => parseArgs(["--repo"]), /--repo requires a value/);
  assert.throws(() => parseArgs(["--branch"]), /--branch requires a value/);
});

test("extractRequiredChecks reads contexts from branch protection payload", () => {
  const result = extractRequiredChecks({
    required_status_checks: { contexts: ["Secret leak scan", "CodeQL (JavaScript/TypeScript)"] },
  });
  assert.deepEqual(result, { status: "ok", checks: ["Secret leak scan", "CodeQL (JavaScript/TypeScript)"] });
});

test("extractRequiredChecks treats missing required_status_checks as verifiable empty (no checks configured)", () => {
  const result = extractRequiredChecks({ enforce_admins: { enabled: true } });
  assert.deepEqual(result, { status: "ok", checks: [] });
});

test("extractRequiredChecks treats null required_status_checks as verifiable empty", () => {
  const result = extractRequiredChecks({ required_status_checks: null });
  assert.deepEqual(result, { status: "ok", checks: [] });
});

test("extractRequiredChecks marks malformed payloads as unreadable", () => {
  assert.equal(extractRequiredChecks(null).status, "unreadable");
  assert.equal(extractRequiredChecks({ required_status_checks: { contexts: "nope" } }).status, "unreadable");
  assert.equal(extractRequiredChecks({ required_status_checks: { checks: [{ nope: true }] } }).status, "unreadable");
});

test("compareChecks reports missing and unexpected checks", () => {
  const result = compareChecks(["a", "b"], ["b", "c"]);
  assert.equal(result.ok, false);
  assert.deepEqual(result.missing, ["a"]);
  assert.deepEqual(result.extra, ["c"]);
});

test("main returns 2 when repo is missing (not verified)", () => {
  const messages = [];
  const originalError = console.error;
  console.error = (msg) => messages.push(String(msg));
  try {
    assert.equal(main([]), 2);
  } finally {
    console.error = originalError;
  }
  assert.ok(messages.some((line) => line.includes("NOT VERIFIED")));
  assert.ok(messages.some((line) => line.includes("--repo")));
});

test("main returns 1 when required status checks are not configured (verifiable mismatch)", () => {
  const errors = [];
  const logs = [];
  const originalError = console.error;
  const originalLog = console.log;
  console.error = (msg) => errors.push(String(msg));
  console.log = (msg) => logs.push(String(msg));
  try {
    const code = main(["--repo", "owner/name", "--branch", "main"], {
      fetchProtection: () => ({ enforce_admins: { enabled: true } }),
    });
    assert.equal(code, 1);
  } finally {
    console.error = originalError;
    console.log = originalLog;
  }
  assert.ok(errors.some((line) => line.includes("MISMATCH")));
  assert.ok(errors.some((line) => line.includes("Secret leak scan")));
  assert.equal(logs.length, 0);
});

test("main returns 0 when required checks match exactly", () => {
  const errors = [];
  const logs = [];
  const originalError = console.error;
  const originalLog = console.log;
  console.error = (msg) => errors.push(String(msg));
  console.log = (msg) => logs.push(String(msg));
  try {
    const code = main(["--repo", "owner/name", "--branch", "main"], {
      fetchProtection: () => ({ required_status_checks: { contexts: [...REQUIRED_CHECKS] } }),
    });
    assert.equal(code, 0);
  } finally {
    console.error = originalError;
    console.log = originalLog;
  }
  assert.deepEqual(errors, []);
  assert.ok(logs.some((line) => line.includes("OK: required checks match")));
});

test("main returns 2 when protection payload is malformed (not verified)", () => {
  const errors = [];
  const originalError = console.error;
  console.error = (msg) => errors.push(String(msg));
  try {
    const code = main(["--repo", "owner/name", "--branch", "main"], {
      fetchProtection: () => ({ required_status_checks: { contexts: "nope" } }),
    });
    assert.equal(code, 2);
  } finally {
    console.error = originalError;
  }
  assert.ok(errors.some((line) => line.includes("NOT VERIFIED")));
});

test("CLI reports not verified when gh is unavailable", () => {
  const result = spawnSync(process.execPath, [SCRIPT, "--repo", "owner/name", "--branch", "main"], {
    encoding: "utf8",
    env: { ...process.env, PATH: "" },
  });
  assert.equal(result.status, 2);
  assert.match(`${result.stdout}${result.stderr}`, /NOT VERIFIED/);
});
