// workflows-panel-wiring.test.mjs - the Workflows section's read/refresh wiring.
//
// Why source pins: no harness in this repo loads WorkflowsSection.tsx (see
// workflows-runs-list-honesty.test.mjs for why). The pure clients are tested
// for real in workflows.test.mjs; this file pins the wiring that decides what
// the operator sees after a read fails or a control answers with an envelope.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/WorkflowsSection.tsx", import.meta.url),
  "utf8",
);
const inspector = readFileSync(
  new URL("../../src/components/sections/WorkflowRunInspector.tsx", import.meta.url),
  "utf8",
);

test("the header Refresh action re-reads every panel", () => {
  // refreshKey was threaded into all three panels but read by none, so the
  // button re-rendered the page and re-read nothing.
  assert.match(section, /\[load, props\.refreshKey\]/);
  assert.match(section, /\[loadMissions, loadContracts, props\.refreshKey\]/);
  assert.match(section, /\[loadJobs, loadCheckpoints, props\.refreshKey\]/);
});

test("workflow list reads share one loading and error lifecycle", () => {
  assert.equal((section.match(/runIndependentRead\(/g) ?? []).length, 4);
  assert.match(section, /import \{ runIndependentRead \} from "@\/lib\/independent-read"/);
});

test("a failed event read does not discard the run that was read", () => {
  const stored = section.indexOf("setRuns((prev) => ({ ...prev, [runId]: run }))");
  const events = section.indexOf("await getRunEvents(runId)");
  assert.notEqual(stored, -1, "the run row must be stored on its own");
  assert.notEqual(events, -1);
  assert.ok(stored < events, "the run is stored before the approval-revision read");
  // The revision failure is recorded on its own, beside the run - not in
  // runErrors, which would render the run as unreadable.
  assert.match(
    section,
    /setApprovalRevisionErrors\(\(prev\) => \(\{ \.\.\.prev, \[runId\]: errMsg\(e\) \}\)\)/,
  );
});

test("an approval decision re-reads the run instead of writing the decision envelope into the runs map", () => {
  // The Rust approval route answers {id, node, decision, approved, awaiting_seq},
  // which toRun maps to a run with no status, no waiting nodes and no states.
  const approvalAt = section.indexOf("const onApproval =");
  assert.notEqual(approvalAt, -1, "expected the approval action");
  const block = section.slice(approvalAt, section.indexOf("const onTurn =", approvalAt));
  assert.match(block, /await resolveRunApproval\(/);
  assert.match(block, /const refreshed = await loadRun\(activeRunId\)/);
  assert.doesNotMatch(block, /applyRun\(/, "the decision envelope is not a run");
});

test("a waiting run with no named node is disclosed, not silently blank", () => {
  assert.match(section, /activeRun\.waiting_nodes\.length === 0/);
  assert.match(section, /named no\s+waiting node/);
});

test("suspend and resume re-read the run instead of writing their control envelope", () => {
  // Both routes answer {id, state}: mapping that through toRun yields a run
  // with no nodes, no states and no history, which replaced the real one.
  for (const key of ["suspend", "resume"]) {
    const at = inspector.indexOf(`act("${key}"`);
    assert.notEqual(at, -1, `expected the ${key} control`);
    const block = inspector.slice(at, inspector.indexOf("await load();", at));
    assert.match(block, /onRunChange\(await getWorkflowRun\(runId\)\)/);
    assert.doesNotMatch(block, /onRunChange\(next\)/);
  }
});

test("a re-read of the run list refreshes known rows instead of freezing their first status", () => {
  // The merge skipped every run it already knew, so a run that finished kept
  // its "running" tab label for the life of the page.
  assert.match(section, /const waitingChanged =/);
  assert.match(section, /status: r\.status,/);
  assert.match(
    section,
    /approval_revisions: waitingChanged\s*\?\s*\{\}\s*:\s*existing\.approval_revisions/,
  );
});
