// workflows-notice-honesty.test.mjs — the notices after a replan request and a
// wait sweep must report what those routes really return.
//
// ## Why these are source pins
//
// No test harness in this repo loads `WorkflowsSection.tsx` or
// `WorkflowRunInspector.tsx` (large components, deep import graphs), so the
// pure clients are tested elsewhere and these pins guard the notices the
// components print:
//
//   1. `POST /workflows/runs/{run}/replan` records a durable request and
//      answers `{request_id, run_id, state, detail, record}`. It patches no
//      graph inline, so a notice may not print a graph version or patch
//      operations (they are always 0 / []).
//   2. `POST /workflows/runs/{run}/sweep-waits` only COUNTS `node.waiting`
//      events (`{id, waits, swept}`). It fails no wait and returns no run
//      object, so the notice may not claim a wait expired and the count
//      envelope may not replace the real run.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const section = read("../../src/components/sections/WorkflowsSection.tsx");
const inspector = read("../../src/components/sections/WorkflowRunInspector.tsx");

test("the replan notice reports the recorded request, not a committed graph", () => {
  assert.match(section, /Replan request \$\{res\.request_id/);
  assert.match(section, /res\.state/);
  assert.match(section, /res\.detail/);
  // The ext route patches no graph and resumes nothing inline.
  assert.doesNotMatch(section, /graph v\$\{res\.new_graph_version\}/);
  assert.doesNotMatch(section, /res\.patch_operations\.join/);
  // The old no_op / committed_resume_failed branches can never fire: the
  // request state is the only status the route reports.
  assert.doesNotMatch(section, /res\.status === "no_op"/);
  assert.doesNotMatch(section, /res\.status === "committed_resume_failed"/);
});

test("the sweep notice reports the counted waits and swept counts", () => {
  assert.match(inspector, /Sweep counted \$\{next\.waits\}/);
  assert.match(inspector, /swept: \$\{next\.swept\}/);
  assert.match(inspector, /only counts waits/);
});

test("the sweep never claims a wait failed or writes the count envelope as a run", () => {
  // The old notice asserted a deadline outcome the route never evaluates.
  assert.doesNotMatch(inspector, /No external wait had passed its deadline/);
  assert.doesNotMatch(inspector, /external wait expired and the run failed closed/);
  // `next` maps {id, waits, swept} through toRun: no state, no node states.
  // Writing it into the runs map replaced the real run with an empty one.
  // (Suspend/resume do return run objects, so the pin is scoped to the sweep.)
  const sweepAt = inspector.indexOf('act("sweep"');
  assert.ok(sweepAt !== -1, "expected the sweep control");
  const sweepBlock = inspector.slice(sweepAt, inspector.indexOf("await load();", sweepAt));
  assert.doesNotMatch(sweepBlock, /onRunChange\(next\)/);
  assert.match(sweepBlock, /onRunChange\(await getWorkflowRun\(runId\)\)/);
  // The control does not claim to fail anything.
  assert.doesNotMatch(inspector, /Fail any external wait/);
});
