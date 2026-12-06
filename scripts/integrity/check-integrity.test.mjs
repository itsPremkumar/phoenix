import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import {
  compareToBaseline,
  run,
  scanCrates,
  writeBaseline,
} from "./check-integrity.mjs";

function fixture(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "phoenix-integrity-"));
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

const MANIFEST = '[package]\nname = "fixture"\nversion = "0.1.0"\n';

test("scanCrates counts only the ratcheted unsafe forms", () => {
  const root = fixture({
    "crates/a/Cargo.toml": MANIFEST,
    "crates/a/src/lib.rs": [
      "unsafe fn helper() {}",
      "unsafe impl Send for Thing {}",
      "pub fn f() { unsafe { call() }; }",
      "unsafe extern \"C\" { fn c(); }",
      "unsafe trait Marker {}",
    ].join("\n"),
  });
  try {
    const { totals, crates } = scanCrates(root);
    assert.deepEqual(totals, { unsafe: 3, allowExpect: 0 });
    assert.deepEqual(crates, { "crates/a": { unsafe: 3, allowExpect: 0 } });
  } finally {
    cleanup(root);
  }
});

test("scanCrates counts allow and expect attributes with inner and outer forms", () => {
  const root = fixture({
    "crates/a/Cargo.toml": MANIFEST,
    "crates/a/src/lib.rs": [
      "#![allow(dead_code)]",
      "#[expect(unused)]",
      "#[allow(clippy::too_many_lines)]",
      "#![expect(missing_docs)]",
      'const TEXT: &str = "#[allow(not_an_attribute)]";',
    ].join("\n"),
  });
  try {
    const { totals, crates } = scanCrates(root);
    assert.equal(totals.allowExpect, 5);
    assert.deepEqual(crates["crates/a"], { unsafe: 0, allowExpect: 5 });
  } finally {
    cleanup(root);
  }
});

test("scanCrates groups files by their owning crate manifest", () => {
  const root = fixture({
    "crates/group/one/Cargo.toml": MANIFEST,
    "crates/group/one/src/lib.rs": "fn f() { unsafe { a() }; }",
    "crates/group/two/Cargo.toml": MANIFEST,
    "crates/group/two/src/lib.rs": "#[allow(dead_code)]\nfn g() {}",
  });
  try {
    const { crates } = scanCrates(root);
    assert.deepEqual(crates["crates/group/one"], { unsafe: 1, allowExpect: 0 });
    assert.deepEqual(crates["crates/group/two"], { unsafe: 0, allowExpect: 1 });
  } finally {
    cleanup(root);
  }
});

test("compareToBaseline reports increases per crate and in totals", () => {
  const baseline = {
    totals: { unsafe: 1, allowExpect: 0 },
    crates: { "crates/a": { unsafe: 1, allowExpect: 0 } },
  };
  const current = {
    totals: { unsafe: 3, allowExpect: 0 },
    crates: { "crates/a": { unsafe: 2, allowExpect: 0 }, "crates/b": { unsafe: 1, allowExpect: 0 } },
  };
  const comparison = compareToBaseline(current, baseline);
  assert.equal(comparison.increased, true);
  assert.equal(comparison.decreased, false);
  assert.deepEqual(comparison.deltas, [
    { crate: "crates/a", unsafe: 1, allowExpect: 0 },
    { crate: "crates/b", unsafe: 1, allowExpect: 0 },
  ]);
});

test("compareToBaseline reports a decrease", () => {
  const baseline = {
    totals: { unsafe: 2, allowExpect: 3 },
    crates: { "crates/a": { unsafe: 2, allowExpect: 3 } },
  };
  const current = {
    totals: { unsafe: 1, allowExpect: 0 },
    crates: { "crates/a": { unsafe: 1, allowExpect: 0 } },
  };
  const comparison = compareToBaseline(current, baseline);
  assert.equal(comparison.increased, false);
  assert.equal(comparison.decreased, true);
  assert.deepEqual(comparison.deltas, [{ crate: "crates/a", unsafe: -1, allowExpect: -3 }]);
});

test("run exits 1 on an increase and does not rewrite the baseline", () => {
  const root = fixture({
    "crates/a/Cargo.toml": MANIFEST,
    "crates/a/src/lib.rs": "#[allow(dead_code)]\nfn f() {}",
    "scripts/integrity/integrity-baseline.json": JSON.stringify({
      totals: { unsafe: 0, allowExpect: 0 },
      crates: {},
    }),
  });
  try {
    const baselinePath = path.join(root, "scripts/integrity/integrity-baseline.json");
    const before = fs.readFileSync(baselinePath, "utf8");
    const code = run({ root, write: true, log() {}, error() {} });
    assert.equal(code, 1);
    assert.equal(fs.readFileSync(baselinePath, "utf8"), before);
  } finally {
    cleanup(root);
  }
});

test("run --write records a decrease", () => {
  const root = fixture({
    "crates/a/Cargo.toml": MANIFEST,
    "crates/a/src/lib.rs": "fn f() {}",
  });
  try {
    const baselinePath = path.join(root, "scripts/integrity/integrity-baseline.json");
    fs.mkdirSync(path.dirname(baselinePath), { recursive: true });
    fs.writeFileSync(
      baselinePath,
      JSON.stringify({ totals: { unsafe: 1, allowExpect: 0 }, crates: { "crates/a": { unsafe: 1, allowExpect: 0 } } }),
    );
    assert.equal(run({ root, log() {}, error() {} }), 0);
    assert.equal(run({ root, write: true, log() {}, error() {} }), 0);
    const updated = JSON.parse(fs.readFileSync(baselinePath, "utf8"));
    assert.deepEqual(updated.totals, { unsafe: 0, allowExpect: 0 });
    assert.deepEqual(updated.crates, {});
  } finally {
    cleanup(root);
  }
});

test("run --write is a no-op when nothing changed", () => {
  const root = fixture({
    "crates/a/Cargo.toml": MANIFEST,
    "crates/a/src/lib.rs": "fn f() { unsafe { g() }; }",
  });
  try {
    const baselinePath = path.join(root, "scripts/integrity/integrity-baseline.json");
    fs.mkdirSync(path.dirname(baselinePath), { recursive: true });
    writeBaseline(baselinePath, scanCrates(root));
    const before = fs.readFileSync(baselinePath, "utf8");
    assert.equal(run({ root, write: true, log() {}, error() {} }), 0);
    assert.equal(fs.readFileSync(baselinePath, "utf8"), before);
  } finally {
    cleanup(root);
  }
});

test("run exits 2 when the crates directory or baseline is missing", () => {
  const root = fixture({ "README.md": "empty\n" });
  try {
    assert.equal(run({ root, log() {}, error() {} }), 2);
    fs.mkdirSync(path.join(root, "crates"), { recursive: true });
    assert.equal(run({ root, log() {}, error() {} }), 2);
  } finally {
    cleanup(root);
  }
});
