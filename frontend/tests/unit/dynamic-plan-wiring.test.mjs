// dynamic-plan-wiring.test.mjs — the dynamic panel must consume exactly what
// the Rust perceive route returns ({observed, proposal}) and must not fabricate
// a perception/goal/resources decomposition.
//
// ## Why these are source pins
//
// No test harness in this repo loads `WorkflowsSection.tsx`: it is a large
// component with a deep import graph, and `dynamic-plan-view.test.mjs` drives
// the pure module directly. So the pure module can be perfectly correct while
// the panel ignores it. These pins now guard the opposite direction: the
// perceive route sends no resources, so the panel must not render a resource
// derivation from fields that do not exist.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const section = read("../../src/components/sections/WorkflowsSection.tsx");
const view = read("../../src/lib/dynamic-plan-view.ts");

// ---------------------------------------------------------------------------
// The fabricated decomposition is gone
// ---------------------------------------------------------------------------

test("the section no longer reads a decomposition the perceive route does not send", () => {
  assert.doesNotMatch(section, /planResourceView/);
  assert.doesNotMatch(section, /dynamicPreview\.resources/);
  assert.doesNotMatch(section, /dynamicPreview\.perception/);
  assert.doesNotMatch(section, /dynamicPreview\.goal/);
});

test("the preview renders the observed count and the echoed proposal", () => {
  assert.match(section, /dynamicPreview\.observed/);
  assert.match(section, /dynamicPreview\.proposal/);
});

test("the panel says the route returns no intent, goal or resource assembly", () => {
  assert.match(
    section,
    /no intent classification,\s+goal\s+decomposition\s+or\s+resource\s+assembly/,
  );
});

// ---------------------------------------------------------------------------
// The original defect cannot come back
// ---------------------------------------------------------------------------

test("the bare tool list with its placeholder fallback is gone", () => {
  // This is the defect verbatim. `"alpha.tools"` is a module path the server
  // never sent, rendered as a tool name when the list was empty.
  const flat = section.replace(/\s+/g, " ");
  assert.doesNotMatch(
    flat,
    /resources\.tools\.join\(", "\) \|\| "alpha\.tools"/,
    "the unqualified tool list must not return; it named 12-17 tools of which at most 3 resolve",
  );
  assert.doesNotMatch(flat, /"alpha\.tools"/, "no fabricated module-path fallback");
});

test("the 'Assembled' heading is not hardcoded", () => {
  // Measured live: all three prompts return `provisioned: false`, so a
  // hardcoded "Assembled" contradicts the payload every single time. The panel
  // now renders no provisioning section at all.
  assert.doesNotMatch(
    section,
    /Assembled Bot Specialists/,
    "the heading must follow metadata.provisioned, not assert assembly unconditionally",
  );
});

// ---------------------------------------------------------------------------
// The module keeps the rules the panel relies on
// ---------------------------------------------------------------------------

test("the module distinguishes an absent reading from a measured empty one", () => {
  assert.match(view, /reported = unavailableRaw !== null/);
  assert.match(view, /availability not reported by the server/);
});

test("the module never turns an absent provisioned flag into false", () => {
  assert.match(view, /typeof metadata\.provisioned === "boolean" \? metadata\.provisioned : null/);
});

test("the module keeps the server's own skill generation sentence", () => {
  assert.match(view, /skillSentence = skillGeneration/);
  assert.match(view, /no generator bound/);
});
