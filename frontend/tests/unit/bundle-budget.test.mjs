// bundle-budget.test.mjs - the pure math behind scripts/check-bundle-budget.mjs.
//
// The budget is a ratchet guarding every later frontend change, so its
// decisions are pinned here: hash stripping, per-kind totals, tolerance,
// new/removed chunks and total overruns.
import assert from "node:assert/strict";
import test from "node:test";

const { logicalName, collectSizes, evaluateBudget } = await import(
  new URL("../../scripts/check-bundle-budget.mjs", import.meta.url)
);

test("logicalName strips the Vite hash and keeps the extension", () => {
  assert.equal(logicalName("index-qXivHJce.js"), "index.js");
  assert.equal(logicalName("index-Dgb0JNbm.css"), "index.css");
  assert.equal(logicalName("BotDetailView-8EIOq4_9.js"), "BotDetailView.js");
  // No hash segment: the name is unchanged.
  assert.equal(logicalName("vendor.js"), "vendor.js");
  // A short segment is not a hash and must not be stripped.
  assert.equal(logicalName("chunk-abc.js"), "chunk-abc.js");
});

test("collectSizes groups by logical name and totals per kind", () => {
  const sizes = collectSizes([
    { name: "index-aaaaaaaa.js", bytes: 100, gzip: 40 },
    { name: "index-bbbbbbbb.js", bytes: 50, gzip: 10 },
    { name: "index-cccccccc.css", bytes: 30, gzip: 8 },
    { name: "react-dddddddd.js", bytes: 200, gzip: 70 },
  ]);
  assert.deepEqual(sizes.chunks["index.js"], { bytes: 150, gzip: 50, kind: "js" });
  assert.deepEqual(sizes.chunks["index.css"], { bytes: 30, gzip: 8, kind: "css" });
  assert.equal(sizes.totals.js, 350);
  assert.equal(sizes.totals.css, 30);
  assert.equal(sizes.totals.gzip_js, 120);
  assert.equal(sizes.totals.gzip_css, 8);
});

const budget = {
  tolerance_bytes: 10,
  total_js: 300,
  total_css: 30,
  chunks: { "index.js": 150, "react.js": 200, "index.css": 30 },
};

test("evaluateBudget accepts growth within tolerance and flags overruns", () => {
  const within = evaluateBudget(
    collectSizes([{ name: "index-aaaaaaaa.js", bytes: 160, gzip: 1 }]),
    budget,
  );
  // 160 <= 150 + 10: tolerated. Missing chunks are reported, not failures.
  assert.deepEqual(
    within.overages.map((o) => o.name),
    [],
  );
  assert.ok(within.rows.some((r) => r.name === "react.js" && r.status === "gone"));

  const over = evaluateBudget(
    collectSizes([{ name: "index-aaaaaaaa.js", bytes: 161, gzip: 1 }]),
    budget,
  );
  assert.deepEqual(over.overages, [{ name: "index.js", bytes: 161, allowed: 150, status: "OVER" }]);
});

test("evaluateBudget flags a new chunk with no budget entry", () => {
  const result = evaluateBudget(
    collectSizes([{ name: "brand-new-aaaaaaaa.js", bytes: 1, gzip: 1 }]),
    { ...budget, chunks: {}, total_js: 10_000 },
  );
  assert.deepEqual(
    result.overages.map((o) => [o.name, o.status]),
    [["brand-new.js", "new"]],
  );
});

test("evaluateBudget flags total JS and CSS overruns", () => {
  const result = evaluateBudget(
    collectSizes([
      { name: "a-aaaaaaaa.js", bytes: 200, gzip: 1 },
      { name: "b-aaaaaaaa.js", bytes: 200, gzip: 1 },
      { name: "c-aaaaaaaa.css", bytes: 100, gzip: 1 },
    ]),
    {
      tolerance_bytes: 0,
      total_js: 399,
      total_css: 99,
      chunks: { "a.js": 200, "b.js": 200, "c.css": 100 },
    },
  );
  assert.deepEqual(
    result.overages.map((o) => o.name),
    ["total js", "total css"],
  );
});
