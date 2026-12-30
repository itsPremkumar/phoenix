// run-replay-errors-only.test.mjs — UX3-10: the "Errors only" replay filter
// must keep failures, not merely failure-bearing event TYPES, and its copy must
// not claim more than that.
//
// `runs.test.mjs` covers the severity predicate for real. No harness loads
// `RunReplayControls.tsx` (it is a stateful component over the runs transport),
// so the wiring between the server-narrowed page and the rows on screen is
// pinned here.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(
  new URL("../../src/components/sections/RunReplayControls.tsx", import.meta.url),
  "utf8",
);

test("the errors-only view keeps failures, not every failure-bearing type", () => {
  // The server query narrows by TYPE; the rows shown are refined by the
  // event's own status/action (a completed subagent.end is not an error).
  assert.match(source, /errorsOnly \? events\.filter\(isRunIssueEvent\) : events/);
  assert.match(source, /const droppedCount = events\.length - failures\.length/);
});

test("every replayed row and the step counter come from the refined list", () => {
  assert.match(source, /const lastIndex = Math\.max\(failures\.length - 1, 0\)/);
  assert.match(
    source,
    /const revealed = useMemo\(\(\) => failures\.slice\(0, cursor \+ 1\), \[failures, cursor\]\)/,
  );
  assert.match(source, /failures\.length === 0 \? 0 : cursor \+ 1\} \/ \{failures\.length\}/);
  assert.match(source, /value=\{failures\.length === 0 \? 0 : Math\.min\(cursor, lastIndex\)\}/);
});

test("the copy says failures and discloses what the refinement hid", () => {
  assert.match(source, /Errors only — \$\{failures\.length\} failure event/);
  assert.match(
    source,
    /non-failure row\$\{droppedCount === 1 \? "" : "s"\} of the failure-bearing types hidden/,
  );
  // The old line called every loaded row an "issue event" and counted them.
  assert.doesNotMatch(source, /Errors only — \$\{events\.length\} issue event/);
  // The tooltip now describes what the code does.
  assert.match(source, /then keep only the rows whose own status reports a failure/);
});

test("the empty state distinguishes no failures from a failed read or a partial page", () => {
  assert.match(source, /failures\.length === 0 \?/);
  assert.match(source, /none of them reports a failure/);
  assert.match(source, /This page is partial, so more may exist\./);
  // A failed read is still its own branch with the server's reason.
  assert.match(source, /Couldn't read this run's event stream/);
});
