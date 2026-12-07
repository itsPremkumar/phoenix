#!/usr/bin/env node
/**
 * Tests for the Rust unsafe/lint-suppression ratchet.
 *
 * Each case builds a throwaway git repository containing a copy of
 * rust-bypass-check.mjs, a Rust fixture, and an optional reviewed baseline,
 * then runs the check as a child process exactly as CI does.
 *
 * Run with: node --test scripts/qa/rust-bypass-check.test.mjs
 */
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const CHECK_SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "rust-bypass-check.mjs");

function createFixture(t, { rustFiles, baseline }) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "rust-bypass-check-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  fs.mkdirSync(path.join(root, "scripts", "qa"), { recursive: true });
  fs.copyFileSync(CHECK_SCRIPT, path.join(root, "scripts", "qa", "rust-bypass-check.mjs"));
  for (const [relativePath, source] of Object.entries(rustFiles)) {
    const target = path.join(root, relativePath);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, source);
  }
  if (baseline) {
    fs.writeFileSync(path.join(root, "scripts", "qa", "rust-bypass-baseline.json"), `${JSON.stringify(baseline, null, 2)}\n`);
  }
  execFileSync("git", ["init", "-q"], { cwd: root });
  execFileSync("git", ["-c", "core.autocrlf=false", "add", "-A"], { cwd: root });
  return root;
}

function runCheck(root, ...args) {
  return spawnSync(process.execPath, ["scripts/qa/rust-bypass-check.mjs", ...args], {
    cwd: root,
    encoding: "utf8",
  });
}

function readBaseline(root) {
  return JSON.parse(fs.readFileSync(path.join(root, "scripts", "qa", "rust-bypass-baseline.json"), "utf8"));
}

test("counts unsafe sites and allow attributes per file", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "pub fn a() {",
        "    let value = unsafe { read_value() };",
        "}",
        "",
        "pub unsafe fn b() {}",
        "",
        "#[allow(clippy::too_many_lines)]",
        "pub fn c() {}",
        "",
      ].join("\n"),
    },
  });

  const update = runCheck(root, "--update-baseline");
  assert.equal(update.status, 0, update.stderr);

  const metrics = readBaseline(root).files["src/lib.rs"];
  assert.equal(metrics.unsafeSites.length, 2);
  assert.ok(metrics.unsafeSites.some((site) => site.includes("unsafe {")));
  assert.ok(metrics.unsafeSites.some((site) => site.includes("unsafe fn")));
  assert.deepEqual(metrics.suppressions, ["clippy::too_many_lines"]);

  const check = runCheck(root);
  assert.equal(check.status, 0, check.stderr);
  assert.match(check.stdout, /2 inventoried unsafe sites/);
  assert.match(check.stdout, /1 inventoried lint-suppression attributes/);
});

test("fails when the baseline does not cover a new unsafe site or suppression", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "pub fn a() { unsafe { one() }; }",
        "pub fn b() { unsafe { two() }; }",
        "#[allow(dead_code)]",
        "pub fn c() {}",
        "",
      ].join("\n"),
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": {
          unsafeSites: ["pub fn a() { unsafe { one() }; }"],
          suppressions: [],
        },
      },
    },
  });

  const check = runCheck(root);
  assert.equal(check.status, 1);
  assert.match(check.stderr, /1 unreviewed unsafe site\(s\)/);
  assert.match(check.stderr, /1 unreviewed lint suppression\(s\)/);
});

test("allows a baseline entry to shrink", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": "pub fn a() { unsafe { one() }; }\n",
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": {
          unsafeSites: ["pub fn a() { unsafe { one() }; }", "pub fn a() { unsafe { one() }; }"],
          suppressions: ["clippy::too_many_lines"],
        },
      },
    },
  });

  const check = runCheck(root);
  assert.equal(check.status, 0, check.stderr);
  assert.match(check.stdout, /1 inventoried unsafe sites/);
  assert.match(check.stdout, /0 inventoried lint-suppression attributes/);
});
