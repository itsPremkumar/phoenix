import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * The evolution ledger settles two independent reads (soul proposals and soul
 * revisions). These tests pin the honesty rule the panel depends on: a failed
 * read is UNKNOWN, never an empty list, so the panel can never print
 * "No proposals yet" over a read that did not answer.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

function instantiate(relative) {
  const source = ts.transpileModule(read(relative), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", "require", source)(exports, (dependency) => {
    if (dependency === "@/lib/api-envelope") return stubModuleExports("./api-envelope");
    throw new Error(`Unexpected dependency: ${dependency}`);
  });
  return exports;
}

const { ledgerRead, ledgerRows, ledgerIsEmpty } = instantiate(
  "../../src/components/bots/evolution-read.ts",
);

const fulfilled = (value) => ({ status: "fulfilled", value });
const rejected = (reason) => ({ status: "rejected", reason });

test("a settled read that answered carries its rows and no error", () => {
  const result = ledgerRead(fulfilled([{ id: "p1" }]));
  assert.deepEqual(result.rows, [{ id: "p1" }]);
  assert.equal(result.error, null);
});

test("a rejected read carries the server's reason and no rows", () => {
  const result = ledgerRead(rejected(new Error("proposal store is not mounted")));
  assert.equal(result.rows, null, "a failed read must never become []");
  assert.equal(result.error, "proposal store is not mounted");
});

test("a non-Error rejection is still reported, not swallowed", () => {
  assert.equal(ledgerRead(rejected("gateway offline")).error, "gateway offline");
});

test("an envelope with no data list is unreadable, not an empty ledger", () => {
  assert.deepEqual(ledgerRows({ data: [{ id: "p1" }] }), [{ id: "p1" }]);
  assert.throws(() => ledgerRows({}), /no list/);
  assert.throws(() => ledgerRows({ data: null }), /no list/);
});

test("the ledger is empty only when both reads answered with nothing", () => {
  const empty = { rows: [], error: null };
  assert.equal(ledgerIsEmpty(empty, empty), true);
  assert.equal(ledgerIsEmpty(ledgerRead(fulfilled([{ id: "p1" }])), empty), false);
});

test("a failed read is never counted as empty, even beside an empty one", () => {
  const empty = { rows: [], error: null };
  const failed = ledgerRead(rejected(new Error("HTTP 503")));
  assert.equal(ledgerIsEmpty(failed, empty), false, "the empty sentence would close a question nobody answered");
  assert.equal(ledgerIsEmpty(empty, failed), false);
  assert.equal(ledgerIsEmpty(failed, failed), false);
});

test("the panel renders each failed ledger read and gates the empty sentence", () => {
  const panel = read("../../src/components/bots/BotEvolutionPanel.tsx");
  assert.match(panel, /proposalsRead\.error/);
  assert.match(panel, /revisionsRead\.error/);
  assert.match(panel, /ledgerEmpty/, "the empty sentence must be gated on both reads");
  assert.doesNotMatch(
    panel,
    /proposalsRes\.status === "fulfilled"\s*\n?\s*\?/,
    "no per-read fold back into []",
  );
});
