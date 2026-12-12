#!/usr/bin/env node
/**
 * Tests for the Rust-embedded SurrealQL validator.
 *
 * Each case builds a throwaway tree with a Rust fixture and an optional
 * reviewed allowlist, then runs scripts/qa/validate-rust-surrealql.mjs as a
 * child process exactly as powershell/qa/gates/check-surrealql.ps1 does.
 *
 * Run with: node --test scripts/qa/validate-rust-surrealql.test.mjs
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { statementHash } from "./validate-rust-surrealql.mjs";

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "validate-rust-surrealql.mjs");
const REPO_ROOT = path.resolve(path.dirname(SCRIPT), "../..");

function createFixture(t, { rust, allowlist } = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "rust-surrealql-check-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  fs.mkdirSync(path.join(root, "config"), { recursive: true });
  fs.copyFileSync(path.join(REPO_ROOT, "config", "versions.json"), path.join(root, "config", "versions.json"));
  fs.mkdirSync(path.join(root, "crates", "fixture", "src"), { recursive: true });
  fs.writeFileSync(path.join(root, "crates", "fixture", "src", "lib.rs"), rust);
  if (allowlist) {
    fs.mkdirSync(path.join(root, "powershell", "qa"), { recursive: true });
    fs.writeFileSync(path.join(root, "powershell", "qa", "rust-surrealql-allowlist.json"), `${JSON.stringify(allowlist, null, 2)}\n`);
  }
  return root;
}

function runValidator(root, ...args) {
  return spawnSync(process.execPath, [
    SCRIPT,
    "--root", root,
    "--allowlist", path.join(root, "powershell", "qa", "rust-surrealql-allowlist.json"),
    ...args,
  ], { encoding: "utf8", maxBuffer: 32 * 1024 * 1024 });
}

function runJson(root) {
  const run = runValidator(root, "--json");
  assert.ok(run.stdout.trim().startsWith("{"), `expected JSON, got: ${run.stdout}${run.stderr}`);
  return { ...run, report: JSON.parse(run.stdout) };
}

const INVALID = "SELECT * FROM;";
const VALID = "SELECT * FROM user;";

test("fails on an unallowlisted invalid embedded statement", (t) => {
  const root = createFixture(t, {
    rust: [
      "pub async fn fixture(engine: &Engine) {",
      `    let _ = engine.query("${VALID}").await;`,
      `    let _ = engine.query("${INVALID}").await;`,
      "}",
      "",
    ].join("\n"),
  });

  const { status, report } = runJson(root);
  assert.notEqual(status, 0);
  assert.equal(report.summary.unique_statements, 2);
  assert.equal(report.summary.valid, 1);
  assert.equal(report.summary.failures, 1);
  assert.equal(report.failures[0].hash, statementHash(INVALID));
  assert.match(report.failures[0].error, /Parse error/);
});

test("passes once the invalid statement is allowlisted with a reason", (t) => {
  const root = createFixture(t, {
    rust: [
      "pub async fn fixture(engine: &Engine) {",
      `    let _ = engine.query("${VALID}").await;`,
      `    let _ = engine.query("${INVALID}").await;`,
      "}",
      "",
    ].join("\n"),
    allowlist: {
      schema_version: 1,
      entries: [{ sha256: statementHash(INVALID), reason: "test fixture: intentionally invalid statement", since: "2026-12-12" }],
    },
  });

  const { status, report } = runJson(root);
  assert.equal(status, 0);
  assert.equal(report.summary.valid, 1);
  assert.equal(report.summary.known_allowlisted, 1);
  assert.equal(report.summary.failures, 0);
});

test("skips dynamic fragments instead of flagging them", (t) => {
  const root = createFixture(t, {
    rust: [
      "pub async fn fixture(engine: &Engine, table: &str) {",
      `    let _ = engine.query("${VALID}").await;`,
      '    let _ = engine.query(format!("SELECT * FROM {table};")).await;',
      "    let _ = engine.query(table).await;",
      "}",
      "",
    ].join("\n"),
  });

  const { status, report } = runJson(root);
  assert.equal(status, 0);
  assert.equal(report.summary.unique_statements, 1);
  assert.equal(report.summary.dynamic_arguments, 2);
});

test("fails when the whole corpus is dynamic", (t) => {
  const root = createFixture(t, {
    rust: [
      "pub async fn fixture(engine: &Engine, table: &str) {",
      '    let _ = engine.query(format!("SELECT * FROM {table};")).await;',
      "    let _ = engine.query(table).await;",
      "}",
      "",
    ].join("\n"),
  });

  const run = runValidator(root);
  assert.equal(run.status, 1);
  assert.match(run.stderr, /a filter that matches nothing is a failure/);
});

test("reports an allowlist entry that no longer matches an invalid statement", (t) => {
  const root = createFixture(t, {
    rust: [
      "pub async fn fixture(engine: &Engine) {",
      `    let _ = engine.query("${VALID}").await;`,
      "}",
      "",
    ].join("\n"),
    allowlist: {
      schema_version: 1,
      entries: [{ sha256: statementHash("SELECT * FROM removed;"), reason: "stale entry", since: "2026-12-12" }],
    },
  });

  const { status, report } = runJson(root);
  assert.equal(status, 0);
  assert.equal(report.summary.stale_allowlist_entries, 1);
  assert.deepEqual(report.stale_allowlist_hashes, [statementHash("SELECT * FROM removed;")]);
});
