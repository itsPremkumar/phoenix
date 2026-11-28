// W2: the canonical scalar readers and the two historical divergences.
//
// `api-envelope.ts` is now the only definition of optStr/optNum/optBool. The
// strict default keeps "not reported" as null; the two cutovers that behaved
// differently opt into `fallback: ""` (integration.ts) or `coerce: true`
// (systemMonitor.ts). These tests pin that the divergence survives the move.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (relative) => ts.transpileModule(read(relative), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
}).outputText;
const envelope = await import(`data:text/javascript;charset=utf-8,${encodeURIComponent(transpile("../../src/lib/api-envelope.ts"))}`);
const { optStr, optNum, optBool } = envelope;

test("the strict defaults never coerce a missing or wrong-typed field", () => {
  for (const value of [null, undefined, 42, true, {}, [], NaN]) {
    assert.equal(optStr(value), null, `optStr(${JSON.stringify(value)})`);
  }
  assert.equal(optStr(""), "", "an empty string is a reported string, not null");
  for (const value of [null, undefined, "12.5", "", true, {}, NaN, Infinity]) {
    assert.equal(optNum(value), null, `optNum(${JSON.stringify(value)})`);
  }
  for (const value of [null, undefined, 0, 1, "true", {}]) {
    assert.equal(optBool(value), null, `optBool(${JSON.stringify(value)})`);
  }
  assert.equal(optStr("asserted"), "asserted");
  assert.equal(optNum(0), 0, "a measured zero is preserved");
  assert.equal(optBool(false), false, "a measured false is preserved");
});

test("integration.ts divergence: every non-string paints an empty string", () => {
  // The old local helper was `typeof v === "string" ? v : ""`.
  const integrationStr = (v) => optStr(v, { fallback: "" });
  for (const value of [null, undefined, 42, true, {}, []]) {
    assert.equal(integrationStr(value), "", `integration optStr(${JSON.stringify(value)})`);
  }
  assert.equal(integrationStr("pending"), "pending");
  // Without `coerce`, a number is NOT stringified — that is the divergence
  // from the system-monitor style of coercion.
  assert.equal(optStr(42, { fallback: "", coerce: true }), "42");
});

test("systemMonitor.ts divergence: numeric strings coerce, null stays null", () => {
  // The old local helper was `v == null ? null : finite(Number(v))`.
  const monitorNum = (v) => optNum(v, { coerce: true });
  assert.equal(monitorNum("12.5"), 12.5);
  assert.equal(monitorNum("0"), 0);
  assert.equal(monitorNum(""), 0, "Number('') is a measured zero, as before");
  assert.equal(monitorNum(true), 1);
  assert.equal(monitorNum(null), null);
  assert.equal(monitorNum(undefined), null);
  assert.equal(monitorNum("not a number"), null);
  assert.equal(monitorNum({}), null);
  assert.equal(monitorNum(7), 7);
});

test("the eight feature clients import the canonical readers", () => {
  const files = [
    "apex", "completion", "harness-lab", "integration",
    "intelligence", "mods", "side-effects", "systemMonitor",
  ];
  for (const name of files) {
    const source = read(`../../src/lib/${name}.ts`);
    assert.match(source, /from "\.\/api-envelope"/, `${name}.ts imports api-envelope`);
    const localDefinition = /\bfunction\s+opt(Str|Num|Bool)\s*\(/.test(source);
    assert.equal(localDefinition, false, `${name}.ts no longer defines optStr/optNum locally`);
  }
});
