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

function createFixture(t, { rustFiles, configFiles = {}, baseline }) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "rust-bypass-check-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  fs.mkdirSync(path.join(root, "scripts", "qa"), { recursive: true });
  fs.copyFileSync(CHECK_SCRIPT, path.join(root, "scripts", "qa", "rust-bypass-check.mjs"));
  for (const [relativePath, source] of Object.entries(rustFiles)) {
    const target = path.join(root, relativePath);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, source);
  }
  for (const [relativePath, source] of Object.entries(configFiles)) {
    const target = path.join(root, relativePath);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, source);
  }
  if (baseline) {
    fs.writeFileSync(path.join(root, "scripts", "qa", "rust-bypass-baseline.json"), `${JSON.stringify(baseline, null, 2)}\n`);
  }
  execFileSync("git", ["init", "-q"], { cwd: root });
  execFileSync("git", ["-c", "core.autocrlf=false", "add", "-A", "--force"], { cwd: root });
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

  const update = runCheck(root, "--force-baseline");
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

function baselineSource(root) {
  return fs.readFileSync(path.join(root, "scripts", "qa", "rust-bypass-baseline.json"), "utf8");
}

test("refuses an update that would add an unsafe site", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "pub fn a() { unsafe { one() }; }",
        "pub fn b() { unsafe { two() }; }",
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
  const before = baselineSource(root);

  const update = runCheck(root, "--update-baseline");
  assert.notEqual(update.status, 0);
  assert.match(update.stderr, /Refusing to update Rust bypass inventory/);
  assert.match(update.stderr, /new unsafe site/);
  assert.match(update.stderr, /--force-baseline/);
  assert.equal(baselineSource(root), before);
});

test("refuses an update that would add a lint suppression", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "#[allow(dead_code)]",
        "#[allow(unused_variables)]",
        "pub fn a() {}",
        "",
      ].join("\n"),
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": { unsafeSites: [], suppressions: ["dead_code"] },
      },
    },
  });
  const before = baselineSource(root);

  const update = runCheck(root, "--update-baseline");
  assert.notEqual(update.status, 0);
  assert.match(update.stderr, /new lint suppression/);
  assert.equal(baselineSource(root), before);
});

test("refuses an update that would add a new Rust file entry", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": "pub fn a() {}\n",
      "src/new.rs": "pub fn b() {}\n",
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": { unsafeSites: [], suppressions: [] },
      },
    },
  });
  const before = baselineSource(root);

  const update = runCheck(root, "--update-baseline");
  assert.notEqual(update.status, 0);
  assert.match(update.stderr, /new Rust file/);
  assert.equal(baselineSource(root), before);
});

test("refuses an update when a file swaps one suppression for another", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "#[allow(unused_variables)]",
        "pub fn a() {}",
        "",
      ].join("\n"),
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": { unsafeSites: [], suppressions: ["dead_code"] },
      },
    },
  });
  const before = baselineSource(root);

  const update = runCheck(root, "--update-baseline");
  assert.notEqual(update.status, 0);
  assert.match(update.stderr, /new lint suppression/);
  assert.equal(baselineSource(root), before);
});

test("writes an update when every count is equal or smaller", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "pub fn a() { unsafe { one() }; }",
        "",
      ].join("\n"),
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

  const update = runCheck(root, "--update-baseline");
  assert.equal(update.status, 0, update.stderr);
  assert.match(update.stdout, /Updated Rust bypass inventory/);
  const metrics = readBaseline(root).files["src/lib.rs"];
  assert.equal(metrics.unsafeSites.length, 1);
  assert.equal(metrics.suppressions.length, 0);
});

test("refuses --update-baseline without an existing baseline", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": "pub fn a() {}\n",
    },
  });

  const update = runCheck(root, "--update-baseline");
  assert.equal(update.status, 2);
  assert.match(update.stderr, /--force-baseline/);
  assert.equal(fs.existsSync(path.join(root, "scripts", "qa", "rust-bypass-baseline.json")), false);
});

test("--force-baseline resets the inventory and prints the absorbed deltas", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "pub fn a() { unsafe { one() }; }",
        "pub fn b() { unsafe { two() }; }",
        "#[allow(unused_variables)]",
        "pub fn c() {}",
        "",
      ].join("\n"),
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": {
          unsafeSites: ["pub fn a() { unsafe { one() }; }"],
          suppressions: ["dead_code"],
        },
      },
    },
  });

  const force = runCheck(root, "--force-baseline");
  assert.equal(force.status, 0, force.stderr);
  assert.match(force.stdout, /Forced Rust bypass inventory update/);
  assert.match(force.stdout, /unsafe sites 1 -> 2 \(\+1\)/);
  assert.match(force.stdout, /lint suppressions replaced \(1\)/);
  assert.match(force.stdout, /\+ suppression: unused_variables/);
  assert.match(force.stdout, /- suppression: dead_code/);
  const metrics = readBaseline(root).files["src/lib.rs"];
  assert.equal(metrics.unsafeSites.length, 2);
  assert.deepEqual(metrics.suppressions, ["unused_variables"]);
});

test("--force-baseline still refuses broad diagnostic suppressions", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": "#[allow(warnings)]\npub fn a() {}\n",
    },
  });

  const force = runCheck(root, "--force-baseline");
  assert.notEqual(force.status, 0);
  assert.match(force.stderr, /broad diagnostic suppression is forbidden/);
  assert.equal(fs.existsSync(path.join(root, "scripts", "qa", "rust-bypass-baseline.json")), false);
});

test("rejects compiler lint caps and warning overrides in build configuration", (t) => {
  const bypasses = [
    [".cargo/config.toml", 'RUSTFLAGS = "--cap-lints warn"\n'],
    [".cargo/config.toml", 'RUSTFLAGS = "-Adead_code"\n'],
    [".cargo/config.toml", 'rustflags = ["-A", "dead_code"]\n'],
    [".cargo/config.toml", 'rustflags = [\n  "-A",\n  "dead_code",\n]\n'],
    [".cargo/config.toml", '[build]\nwarnings = "warn"\n'],
    [".github/workflows/ci.yml", 'env:\n  CARGO_BUILD_WARNINGS: warn\n'],
    [".github/workflows/ci.yml", 'run: cargo check -- --force-warn unused_variables\n'],
    [".github/workflows/ci.yml", 'run: cargo rustc -p sample -- -Adead_code\n'],
    ["powershell/build/check.ps1", 'rustc src/main.rs -A dead_code\n'],
    [".github/workflows/ci.yml", 'env:\n  RUSTC_BOOTSTRAP: "1"\n'],
  ];

  for (const [file, source] of bypasses) {
    const root = createFixture(t, {
      rustFiles: { "src/lib.rs": "pub fn a() {}\n" },
      configFiles: { [file]: source },
      baseline: {
        schema_version: 1,
        files: {
          "src/lib.rs": { unsafeSites: [], suppressions: [] },
        },
      },
    });

    const check = runCheck(root);
    assert.equal(check.status, 1, `${file}: ${source}\n${check.stderr}`);
    assert.match(check.stderr, /compiler lint suppression\/cap override is forbidden/);
  }
});

test("does not treat PowerShell switches as Rust compiler flags", (t) => {
  const root = createFixture(t, {
    rustFiles: { "src/lib.rs": "pub fn a() {}\n" },
    configFiles: {
      "powershell/build/clean-dev-artifacts.ps1": [
        "param([switch]$Apply, [switch]$AcknowledgeSharedTarget)",
        "cargo clean-dev-artifacts -Apply -AcknowledgeSharedTarget",
        "Start-Process -FilePath cargo.exe -ArgumentList @('build', '-AcknowledgeSharedTarget')",
        "",
      ].join("\n"),
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": { unsafeSites: [], suppressions: [] },
      },
    },
  });

  const check = runCheck(root);
  assert.equal(check.status, 0, check.stderr);
});

test("rejects using --update-baseline and --force-baseline together", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": "pub fn a() {}\n",
    },
  });

  const update = runCheck(root, "--update-baseline", "--force-baseline");
  assert.equal(update.status, 2);
  assert.match(update.stderr, /not both/);
});

test("rejects unreviewed Rust 2024 #[unsafe(...)] attributes and static mut", (t) => {
  const root = createFixture(t, {
    rustFiles: {
      "src/lib.rs": [
        "#[unsafe(no_mangle)]",
        "pub extern \"C\" fn exported() {}",
        "static mut GLOBAL: usize = 0;",
        "",
      ].join("\n"),
    },
    baseline: {
      schema_version: 1,
      files: {
        "src/lib.rs": { unsafeSites: [], suppressions: [] },
      },
    },
  });

  const check = runCheck(root);
  assert.equal(check.status, 1);
  assert.match(check.stderr, /2 unreviewed unsafe site\(s\)/);
});
