#!/usr/bin/env node
/**
 * Tests for the Rust strictness ratchet.
 *
 * These tests never invoke Cargo: `scanCrates` takes workspace metadata as an
 * argument, and the fixtures only contain manifests and Rust sources. The
 * real workspace run happens in the gate, not here.
 *
 * Run with: node --test scripts/qa/rust-strictness-ratchet.test.mjs
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";

import {
  compareToBaseline,
  manifestInheritsLints,
  run,
  scanCrates,
  summarize,
} from "./rust-strictness-ratchet.mjs";

const BASELINE = "scripts/qa/rust-strictness-baseline.json";

function fixture(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "phoenix-strictness-"));
  for (const [relative, contents] of Object.entries(files)) {
    const full = path.join(root, relative);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, contents);
  }
  return root;
}

function cleanup(root) {
  fs.rmSync(root, { recursive: true, force: true });
}

function metadata(root, packages) {
  return {
    packages: packages.map(([name, manifest]) => ({
      name,
      manifest_path: path.join(root, manifest),
    })),
  };
}

function quiet() {
  return { log() {}, error() {} };
}

test("manifestInheritsLints only counts workspace = true inside the [lints] table", () => {
  assert.equal(manifestInheritsLints("[package]\nname = \"a\"\n\n[lints]\nworkspace = true\n"), true);
  assert.equal(manifestInheritsLints("[lints]\n# inherit everything\nworkspace = true\n"), true);
  assert.equal(manifestInheritsLints("[lints.rust]\nunsafe_code = \"deny\"\n"), false);
  assert.equal(manifestInheritsLints("[profile.dev]\nworkspace = true\n"), false);
  assert.equal(manifestInheritsLints("[lints]\nworkspace = false\n"), false);
  assert.equal(manifestInheritsLints(""), false);
});

test("scanCrates flags a crate that neither inherits lints nor forbids unsafe", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[package]\nname = \"a\"\n",
    "crates/a/src/lib.rs": "pub fn f() {}\n",
  });
  try {
    const entries = scanCrates(root, metadata(root, [["a", "crates/a/Cargo.toml"]]));
    assert.equal(entries.length, 1);
    assert.equal(entries[0].name, "a");
    assert.equal(entries[0].inheritsLints, false);
    assert.equal(entries[0].hasForbidUnsafe, false);
    assert.equal(entries[0].unsafeSites, 0);
    assert.deepEqual(summarize(entries), {
      members: 1,
      nonInheritors: 1,
      cratesMissingForbid: 1,
      cratesWithUnsafe: 0,
      unsafeSites: 0,
    });
  } finally {
    cleanup(root);
  }
});

test("scanCrates does not require forbid(unsafe_code) from a crate with unsafe sites", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[lints]\nworkspace = true\n",
    "crates/a/src/lib.rs": "pub fn f() {\n    unsafe { call() };\n}\n",
  });
  try {
    const entries = scanCrates(root, metadata(root, [["a", "crates/a/Cargo.toml"]]));
    assert.equal(entries[0].unsafeSites, 1);
    assert.equal(entries[0].hasForbidUnsafe, false);
    assert.deepEqual(summarize(entries), {
      members: 1,
      nonInheritors: 0,
      cratesMissingForbid: 0,
      cratesWithUnsafe: 1,
      unsafeSites: 1,
    });
  } finally {
    cleanup(root);
  }
});

test("a crate with inheritance and forbid(unsafe_code) is compliant", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[lints]\nworkspace = true\n",
    "crates/a/src/lib.rs": "#![forbid(unsafe_code)]\npub fn f() {}\n",
  });
  try {
    const entries = scanCrates(root, metadata(root, [["a", "crates/a/Cargo.toml"]]));
    assert.deepEqual(summarize(entries), {
      members: 1,
      nonInheritors: 0,
      cratesMissingForbid: 0,
      cratesWithUnsafe: 0,
      unsafeSites: 0,
    });
  } finally {
    cleanup(root);
  }
});

test("the summary line reports lint inheritors and unsafe sites", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[lints]\nworkspace = true\n",
    "crates/a/src/lib.rs": "pub fn f() {\n    unsafe { call() };\n}\n\npub unsafe fn g() {}\n",
    "crates/b/Cargo.toml": "[package]\nname = \"b\"\n",
    "crates/b/src/lib.rs": "pub fn h() {}\n",
    [BASELINE]: JSON.stringify({ nonInheritors: 1, cratesMissingForbid: 1 }),
  });
  try {
    const lines = [];
    const code = run({
      root,
      metadata: metadata(root, [
        ["a", "crates/a/Cargo.toml"],
        ["b", "crates/b/Cargo.toml"],
      ]),
      log: (line) => lines.push(line),
      error() {},
    });
    assert.equal(code, 0);
    const summary = lines.join("\n");
    assert.match(summary, /members=2\b/);
    assert.match(summary, /lint-inheritors=1\b/);
    assert.match(summary, /non-inheritors=1\b/);
    assert.match(summary, /missing-forbid=1\b/);
    assert.match(summary, /crates-with-unsafe=1\b/);
    assert.match(summary, /unsafe-sites=2\b/);
  } finally {
    cleanup(root);
  }
});

test("compareToBaseline fails when non-inheritors or missing forbids grow", () => {
  const baseline = { nonInheritors: 2, cratesMissingForbid: 1 };
  const regressed = compareToBaseline(
    { members: 3, nonInheritors: 3, cratesMissingForbid: 2, cratesWithUnsafe: 0 },
    baseline,
  );
  assert.equal(regressed.regressed, true);
  assert.equal(regressed.tightened, false);
  assert.match(regressed.violations.join("\n"), /non-inheriting/);
  assert.match(regressed.violations.join("\n"), /missing forbid/);
});

test("compareToBaseline accepts and reports improvements", () => {
  const baseline = { nonInheritors: 2, cratesMissingForbid: 1 };
  const improved = compareToBaseline(
    { members: 3, nonInheritors: 1, cratesMissingForbid: 0, cratesWithUnsafe: 1 },
    baseline,
  );
  assert.equal(improved.regressed, false);
  assert.equal(improved.tightened, true);
  assert.deepEqual(improved.violations, []);
});

test("compareToBaseline accepts an unchanged state", () => {
  const baseline = { nonInheritors: 2, cratesMissingForbid: 1 };
  const same = compareToBaseline(
    { members: 3, nonInheritors: 2, cratesMissingForbid: 1, cratesWithUnsafe: 0 },
    baseline,
  );
  assert.equal(same.regressed, false);
  assert.equal(same.tightened, false);
});

test("run exits 1 on a regression and leaves the baseline untouched", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[package]\nname = \"a\"\n",
    "crates/a/src/lib.rs": "pub fn f() {}\n",
    [BASELINE]: JSON.stringify({ nonInheritors: 0, cratesMissingForbid: 0 }),
  });
  try {
    const before = fs.readFileSync(path.join(root, BASELINE), "utf8");
    const code = run({ root, metadata: metadata(root, [["a", "crates/a/Cargo.toml"]]), ...quiet() });
    assert.equal(code, 1);
    assert.equal(fs.readFileSync(path.join(root, BASELINE), "utf8"), before);
  } finally {
    cleanup(root);
  }
});

test("run --update records an improvement", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[lints]\nworkspace = true\n",
    "crates/a/src/lib.rs": "#![forbid(unsafe_code)]\npub fn f() {}\n",
    [BASELINE]: JSON.stringify({ nonInheritors: 1, cratesMissingForbid: 1 }),
  });
  try {
    const code = run({
      root,
      metadata: metadata(root, [["a", "crates/a/Cargo.toml"]]),
      update: true,
      ...quiet(),
    });
    assert.equal(code, 0);
    const updated = JSON.parse(fs.readFileSync(path.join(root, BASELINE), "utf8"));
    assert.equal(updated.nonInheritors, 0);
    assert.equal(updated.cratesMissingForbid, 0);
  } finally {
    cleanup(root);
  }
});

test("run --update is a no-op when nothing changed", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[package]\nname = \"a\"\n",
    "crates/a/src/lib.rs": "pub fn f() {}\n",
    [BASELINE]: JSON.stringify({ nonInheritors: 1, cratesMissingForbid: 1 }),
  });
  try {
    const before = fs.readFileSync(path.join(root, BASELINE), "utf8");
    const code = run({
      root,
      metadata: metadata(root, [["a", "crates/a/Cargo.toml"]]),
      update: true,
      ...quiet(),
    });
    assert.equal(code, 0);
    assert.equal(fs.readFileSync(path.join(root, BASELINE), "utf8"), before);
  } finally {
    cleanup(root);
  }
});

test("run --update refuses when the baseline is missing", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[package]\nname = \"a\"\n",
    "crates/a/src/lib.rs": "pub fn f() {}\n",
  });
  try {
    const code = run({
      root,
      metadata: metadata(root, [["a", "crates/a/Cargo.toml"]]),
      update: true,
      ...quiet(),
    });
    assert.equal(code, 2);
    assert.equal(fs.existsSync(path.join(root, BASELINE)), false);
  } finally {
    cleanup(root);
  }
});

test("run --force-baseline resets and reports the absorbed deltas", () => {
  const root = fixture({
    "crates/a/Cargo.toml": "[lints]\nworkspace = true\n",
    "crates/a/src/lib.rs": "#![forbid(unsafe_code)]\npub fn f() {}\n",
    [BASELINE]: JSON.stringify({ nonInheritors: 2, cratesMissingForbid: 2 }),
  });
  try {
    const lines = [];
    const code = run({
      root,
      metadata: metadata(root, [["a", "crates/a/Cargo.toml"]]),
      force: true,
      log: (line) => lines.push(line),
      error() {},
    });
    assert.equal(code, 0);
    assert.match(lines.join("\n"), /non-inheritors 2 -> 0/);
    assert.match(lines.join("\n"), /missing forbids 2 -> 0/);
    const written = JSON.parse(fs.readFileSync(path.join(root, BASELINE), "utf8"));
    assert.equal(written.nonInheritors, 0);
    assert.equal(written.cratesMissingForbid, 0);
  } finally {
    cleanup(root);
  }
});
