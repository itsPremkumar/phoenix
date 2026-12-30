// W2: every timestamp formatter now goes through time.ts::stampOr, with the
// fallback that matches the cell it paints. Readable stamps never change; the
// three fallback modes are exercised directly here and pinned at each call
// site so a local formatter cannot quietly reappear.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const clock = await import(moduleUrl("time"));
const { stampOr, rawTimestamp, absoluteStamp } = clock;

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

test("rawTimestamp keeps invalid wire text and uses each call site's fallback", () => {
  assert.equal(rawTimestamp("invalid stamp", "never"), "invalid stamp");
  assert.equal(rawTimestamp(null, "never"), "never");
  assert.equal(rawTimestamp(null, "time not reported"), "time not reported");
});

const families = [
  // file, fallback used, the sentence that proves the call site is routed
  ["components/sections/ForgeSection.tsx", "raw", 'rawTimestamp(iso, "never")'],
  ["components/sections/ForgeSection.tsx", "raw", 'rawTimestamp(iso, "time not reported")'],
  ["components/sections/WorkflowsSection.tsx", "raw", "rawTimestamp(activeRun.updated_at)"],
  ["components/sections/SupervisorSection.tsx", null, "stampOr(sec * 1000)"],
  ["components/sections/ApexSection.tsx", null, "stampOr(value * 1000)"],
  ["components/sections/ProactiveSection.tsx", "raw", 'stampOr(value, "raw")'],
  ["components/sections/ReliabilitySection.tsx", "raw", 'stampOr(iso, "raw")'],
  ["components/sections/UtilitiesSection.tsx", "raw", 'stampOr(value, "raw")'],
  ["components/projects/project-overview-panel.tsx", "raw", 'stampOr(props.value, "raw")'],
  ["components/ConversationGoalPanel.tsx", null, "stampOr(value)"],
  ["components/sections/RunReplayControls.tsx", "raw", 'stampOr(value, "raw")'],
];

test("timestamp call sites use the shared formatter with their matching fallback", () => {
  for (const [path, fallback, call] of families) {
    const source = read(`../../src/${path}`);
    assert.ok(source.includes(`from "@/lib/time"`), `${path} imports time.ts`);
    assert.ok(source.includes(call), `${path} routes through ${call}`);
    if (fallback === null) {
      assert.doesNotMatch(
        source,
        /new Date\([^\n]*\)\.toLocaleString\(\)/,
        `${path} has no local absolute formatter`,
      );
    }
  }
});

test("each caller preserves its absent or unreadable timestamp behavior", () => {
  const pins = [
    [
      "components/sections/ForgeSection.tsx",
      ['rawTimestamp(iso, "never")', 'rawTimestamp(iso, "time not reported")'],
    ],
    ["components/sections/WorkflowsSection.tsx", ["rawTimestamp(activeRun.updated_at)"]],
    ["components/sections/SupervisorSection.tsx", ['?? "never"']],
    ["components/sections/ApexSection.tsx", ['?? "Time not reported"']],
    ["components/sections/ProactiveSection.tsx", ['stampOr(value, "raw") ?? value']],
    ["components/sections/ReliabilitySection.tsx", ['stampOr(iso, "raw") ?? iso']],
    ["components/sections/UtilitiesSection.tsx", ['stampOr(value, "raw") ?? value']],
    [
      "components/projects/project-overview-panel.tsx",
      ['stampOr(props.value, "raw") ?? props.value'],
    ],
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
