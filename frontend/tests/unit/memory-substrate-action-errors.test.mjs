// memory-substrate-action-errors.test.mjs — UX3-11: one substrate tab's action
// failure must not tell the Records tab that the whole substrate is unavailable.
//
// `substrateError` used to be shared by the records read and by every action
// (write, recall, inspect, maintenance), so a failed action painted the Records
// card "Substrate unavailable". The records read now owns that state alone;
// actions get their own, dismissible box.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const src = readFileSync(
  new URL("../../src/components/sections/MemorySection.tsx", import.meta.url),
  "utf8",
);

test("action failures do not share the records read's error state", () => {
  assert.match(src, /const \[substrateActionError, setSubstrateActionError\]/);
  // The records loader is the only writer of `substrateError` now.
  const loadBody = src.slice(
    src.indexOf("const loadSubstrate = async"),
    src.indexOf("const loadSubstrateAuxiliary"),
  );
  assert.match(loadBody, /setSubstrateError\(errMsg\(e\)\)/);
  for (const action of [
    "const inspectSubstrate",
    "const onSubstrateRemember",
    "const onSubstrateRecall",
    "const onSubstrateForget",
    "const onSubstrateCorroborate",
    "const onSubstrateOutcome",
    "const onPostBlackboard",
    "const onClearBlackboard",
    "const onUpsertParametric",
    "const onRecallFeedback",
    "const onTriggerLifecyclePass",
    "const onExportBundle",
    "const onImportBundle",
    "const onRunBenchmark",
  ]) {
    const start = src.indexOf(action);
    assert.notEqual(start, -1, `${action} must exist`);
    const body = src.slice(start, start + 2500);
    assert.match(
      body,
      /setSubstrateActionError\(errMsg\(e\)\)/,
      `${action} must keep its own error`,
    );
  }
});

test("the Records card names the records read, not the whole substrate", () => {
  assert.doesNotMatch(src, /`Substrate unavailable/);
  assert.match(src, /The substrate records list could not be read/);
  // The boundary that guards the records grid is fed by the records read only.
  const emptyAt = src.indexOf("empty={substrateRecords.length === 0}");
  assert.notEqual(emptyAt, -1);
  const boundary = src.slice(emptyAt - 400, emptyAt);
  assert.match(boundary, /substrateError/);
  assert.doesNotMatch(boundary, /substrateActionError/);
});

test("action failures render in their own box with a dismiss, not a fake retry", () => {
  assert.match(
    src,
    /<ErrorBox\s+message=\{`Substrate action failed: \$\{substrateActionError\}`\}\s+onDismiss=\{\(\) => setSubstrateActionError\(null\)\}/,
  );
});
