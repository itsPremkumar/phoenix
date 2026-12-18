// company-workforce-actions.test.mjs - promotion and termination ask first.
//
// The defect: one click on "Terminate" (or "Promote") fired the mutation with no
// confirmation, and a refusal rejected into an unhandled promise - the operator
// saw nothing change and was told nothing. These are source pins, the repo's
// convention for a section that needs the whole app to render: they name the
// exact wiring a refactor would drop.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) =>
  readFileSync(new URL(`../../src/components/${relative}`, import.meta.url), "utf8");

const section = read("sections/CompanySection.tsx");
// Only the Workforce panel owns these two mutations.
const start = section.indexOf("function WorkforcePanel");
const end = section.indexOf("function ProjectsPanel");
assert.ok(start !== -1 && end > start, "the Workforce panel is present");
const workforce = section.slice(start, end);

test("promote and terminate ask through the shared ConfirmDialog", () => {
  assert.match(workforce, /<ConfirmDialog/);
  assert.match(workforce, /open=\{pendingAction !== null\}/);
  assert.match(workforce, /onConfirm=\{runAction\}/);
  assert.match(
    workforce,
    /destructive=\{pendingAction\?\.kind === "terminate"\}/,
    "termination is confirmed as destructive",
  );
});

test("the row buttons open the dialog instead of firing the mutation", () => {
  assert.match(workforce, /setPendingAction\(\{ kind: "promote", handle: e\.agent_handle \}\)/);
  assert.match(workforce, /setPendingAction\(\{ kind: "terminate", handle: e\.agent_handle \}\)/);
  assert.doesNotMatch(
    workforce,
    /onClick=\{async \(\) => \{\s*await api\.(promote|terminate)Employee/,
    "no row button may call the mutation directly",
  );
});

test("a refusal is caught, its reason kept, and the row buttons disabled while busy", () => {
  assert.match(workforce, /catch \(cause\)/);
  assert.match(workforce, /reasonOf\(cause\)/, "the server's own reason survives the wrapper");
  assert.match(workforce, /disabled=\{actionBusy\}/);
  assert.match(workforce, /finally \{\s*setActionBusy\(false\)/);
});
