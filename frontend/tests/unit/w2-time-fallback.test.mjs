// W2: every timestamp formatter now goes through time.ts::stampOr, with the
// fallback that matches the cell it paints. Readable stamps never change; the
// three fallback modes are exercised directly here and pinned at each call
// site so a local formatter cannot quietly reappear.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (relative) => ts.transpileModule(read(relative), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
}).outputText;
const clock = await import(`data:text/javascript;charset=utf-8,${encodeURIComponent(transpile("../../src/lib/time.ts"))}`);
const { stampOr, absoluteStamp } = clock;

const ISO = "2026-09-27T14:32:05.000Z";

test("a readable stamp takes the normal absoluteStamp path in every mode", () => {
  const expected = absoluteStamp(ISO);
  assert.equal(stampOr(ISO), expected);
  assert.equal(stampOr(ISO, ""), expected);
  assert.equal(stampOr(ISO, "raw"), expected);
  assert.equal(stampOr(Date.parse(ISO), "raw"), expected);
});

test("fallback null keeps an unreadable value unreadable", () => {
  for (const bad of [null, undefined, "", "not-a-date", 0, NaN, {}]) {
    assert.equal(stampOr(bad), null, `stampOr(${JSON.stringify(bad)})`);
  }
});

test('fallback "" blanks an unreadable cell', () => {
  assert.equal(stampOr("not-a-date", ""), "");
  assert.equal(stampOr(null, ""), "");
  assert.equal(stampOr(undefined, ""), "");
});

test('fallback "raw" shows the wire value verbatim', () => {
  assert.equal(stampOr("not-a-date", "raw"), "not-a-date");
  assert.equal(stampOr(42, "raw"), "42");
  assert.equal(stampOr(null, "raw"), "", "no wire value means a blank cell");
  assert.equal(stampOr(undefined, "raw"), "");
});

const families = [
  // file, fallback used, the sentence that proves the call site is routed
  ["components/sections/ForgeSection.tsx", "raw", "stampOr(iso, \"raw\")"],
  ["components/sections/WorkflowsSection.tsx", "raw", "stampOr(iso, \"raw\")"],
  ["components/sections/SupervisorSection.tsx", null, "stampOr(sec * 1000)"],
  ["components/sections/ApexSection.tsx", null, "stampOr(value * 1000)"],
  ["components/sections/ProactiveSection.tsx", "raw", "stampOr(value, \"raw\")"],
  ["components/sections/ReliabilitySection.tsx", "raw", "stampOr(iso, \"raw\")"],
  ["components/sections/UtilitiesSection.tsx", "raw", "stampOr(value, \"raw\")"],
  ["components/sections/ProjectOverviewPanel.tsx", "raw", "stampOr(props.value, \"raw\")"],
  ["components/ConversationGoalPanel.tsx", null, "stampOr(value)"],
  ["components/sections/RunReplayControls.tsx", "raw", "stampOr(value, \"raw\")"],
];

test("the ten formatter families call stampOr with their matching fallback", () => {
  for (const [path, fallback, call] of families) {
    const source = read(`../../src/${path}`);
    assert.ok(source.includes(`from "@/lib/time"`), `${path} imports time.ts`);
    assert.ok(source.includes(call), `${path} routes through ${call}`);
    if (fallback === null) {
      assert.doesNotMatch(source, /new Date\([^\n]*\)\.toLocaleString\(\)/, `${path} has no local absolute formatter`);
    }
  }
});

test("each family's original absent-value sentence is preserved", () => {
  const pins = [
    ["components/sections/ForgeSection.tsx", ['return "never"', 'return "time not reported"', 'return "—"']],
    ["components/sections/WorkflowsSection.tsx", ['return "—"']],
    ["components/sections/SupervisorSection.tsx", ['return "never"']],
    ["components/sections/ApexSection.tsx", ['return "Time not reported"']],
    ["components/sections/ProactiveSection.tsx", ['return "not reported"']],
    ["components/sections/ReliabilitySection.tsx", ["return NOT_REPORTED"]],
    ["components/sections/UtilitiesSection.tsx", ['return "not reported"']],
    ["components/sections/ProjectOverviewPanel.tsx", ["time not reported</span>"]],
    ["components/ConversationGoalPanel.tsx", ['return "Not reported"', "return null"]],
    ["components/sections/RunReplayControls.tsx", ['return ""']],
  ];
  for (const [path, sentences] of pins) {
    const source = read(`../../src/${path}`);
    for (const sentence of sentences) {
      assert.ok(source.includes(sentence), `${path} keeps ${sentence}`);
    }
  }
});
