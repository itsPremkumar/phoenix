import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

/**
 * The roster strip's unread total.
 *
 * Activity is a requested projection: `unread_count: null` means nobody asked
 * (or the read could not answer), which is not "0 unread". The old reducer
 * summed with `?? 0` and printed "N unread across the team" - a total that
 * silently omitted every bot it could not measure.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText;
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

const apiClientStub = `export async function apiFetch(){ throw new Error("raw transport"); }`;
const envelopeUrl = dataUrl(transpile(read("../../src/lib/api-envelope.ts")));
const botsCode = transpile(read("../../src/lib/bots.ts"))
  .replace(/from\s+"\.\/api-client"/, `from "${dataUrl(apiClientStub)}"`)
  .replace(/from\s+"\.\/api-envelope"/, `from "${envelopeUrl}"`);
const { summarizeUnread, unreadSummaryLine } = await import(dataUrl(botsCode));

const row = (unread_count) => ({ unread_count });

test("a reported zero is a measurement, an absent count is not", () => {
  const summary = summarizeUnread([row(0), row(null), row(undefined)]);
  assert.deepEqual(summary, { total: 0, reported: 1, unreported: 2 });
});

test("the total sums only reported counts and says how many omitted", () => {
  const summary = summarizeUnread([row(3), row(null), row(2)]);
  assert.equal(summary.total, 5);
  assert.equal(summary.reported, 2);
  assert.equal(summary.unreported, 1);
});

test("a fully-measured team gets the plain sentence", () => {
  assert.equal(
    unreadSummaryLine({ total: 5, reported: 3, unreported: 0 }),
    "5 unread across the team",
  );
});

test("a partially-measured team never claims the whole team's total", () => {
  const line = unreadSummaryLine({ total: 5, reported: 2, unreported: 1 });
  assert.doesNotMatch(line, /across the team/);
  assert.match(line, /5 unread across 2 bots/);
  assert.match(line, /1 did not report a count/);
});

test("nothing unread renders no line", () => {
  assert.equal(unreadSummaryLine({ total: 0, reported: 4, unreported: 0 }), null);
});

test("the gallery renders the disclosed line, not an ad-hoc sum", () => {
  const gallery = read("../../src/components/bots/BotGallery.tsx");
  assert.match(gallery, /unreadSummaryLine\(summarizeUnread\(bots\)\)/);
  assert.doesNotMatch(gallery, /sum \+ \(typeof b\.unread_count === "number" \? b\.unread_count : 0\)/);
});
