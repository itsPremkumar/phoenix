// workflows-runs-list-honesty.test.mjs — the Runs & events panel must not deny
// a route it calls, and a failed run-list read must not render as "No runs yet".
//
// Why these are source pins: no test harness in this repo loads
// `WorkflowsSection.tsx` (a large component with a deep import graph: the
// workflows/goals clients, the UI and pattern barrels, the run inspector and
// the confirm dialog). The pure clients are tested for real in
// `workflows.test.mjs`; these pins guard the wiring and the operator-facing
// claims that only exist inside the component.
//
// The two rows:
//   * TRU3-1 (S2): `GET /workflows/runs` exists, `listWorkflowRuns()` maps it,
//     and the panel said "There is no list-runs endpoint" while persisted runs
//     were only reachable by accident. The read is now stated and kept.
//   * UX3-4 (S2): the run-list read's failure was swallowed as "optional
//     hydration", so an unreachable route rendered the empty state with no
//     reason. The failure is recorded and rendered instead.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/WorkflowsSection.tsx", import.meta.url),
  "utf8",
);

test("the runs panel reads the persisted run list instead of denying it exists", () => {
  // The read is in the load path and its rows are merged into the runs map the
  // tabs and the active-run panel render from.
  assert.match(section, /const rl = await listWorkflowRuns\(\)/, "the persisted run list is read");
  assert.match(section, /for \(const r of rl\)/, "its rows are merged into the runs map");
  // The false claim and the heading built on it are gone.
  assert.doesNotMatch(section, /There is no list-runs endpoint/);
  assert.doesNotMatch(section, /Runs \(this session \+ hydrated\)/);
  assert.match(section, /Runs \(persisted \+ this session\)/);
});

test("a failed run-list read is recorded, not swallowed as optional hydration", () => {
  assert.match(
    section,
    /const \[runsListError, setRunsListError\]/,
    "the failure has its own state",
  );
  assert.match(section, /setRunsListError\(errMsg\(e\)\)/, "the catch records the server's reason");
  assert.doesNotMatch(section, /Optional run list hydration/, "the old swallow comment is gone");
  // A later successful read clears it.
  assert.match(section, /setRunsListError\(null\)/);
});

test("the runs block renders the failure and only shows the empty state when the read answered", () => {
  const start = section.indexOf('title="Runs (persisted + this session)"');
  assert.notEqual(start, -1, "the runs block is present");
  const block = section.slice(start, section.indexOf("</Block>", start));
  assert.ok(block.length > 0);
  // The failure is rendered with its reason and a retry.
  assert.match(block, /runsListError && \(/);
  assert.match(block, /<ErrorBox/);
  assert.match(block, /onRetry=\{\(\) => void load\(\)\}/);
  // The empty state is gated on the read having succeeded: a failed read is
  // never "No runs yet".
  assert.match(block, /runsListError\s*\?\s*null\s*:\s*\(/);
  // The count badge is not a measured zero when the list is unreadable.
  assert.match(block, /persisted list unreadable/);
});

test("the hydrate path is kept alongside the list read", () => {
  assert.match(section, /hydrateWorkflowEngine\(/);
  assert.match(section, /setHydrateReport\(report\)/);
  assert.match(section, /Hydration report:/);
});
