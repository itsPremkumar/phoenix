// run-verification-wiring.test.mjs — the dynamic panel must not derive an
// acceptance posture from fields the Rust execute route does not send.
//
// ## Why these are source pins
//
// No test harness in this repo loads `WorkflowsSection.tsx`, so
// `run-verification-view.test.mjs` drives the pure module directly. These pins
// guard the panel: `/workflows/dynamic/execute` persists a workflow definition
// and returns it; it sends no metadata block, run id, waves or acceptance.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const section = read("../../src/components/sections/WorkflowsSection.tsx");
const view = read("../../src/lib/run-verification-view.ts");
const flat = (s) => s.replace(/\s+/g, " ");

// ---------------------------------------------------------------------------
// The fabricated verification reading is gone
// ---------------------------------------------------------------------------

test("the section no longer derives a verification reading from an absent metadata block", () => {
  assert.doesNotMatch(section, /runVerificationView/);
  assert.doesNotMatch(flat(section), /dynamicResult\.metadata/);
});

test("the persisted-workflow panel claims no execution and no acceptance", () => {
  assert.match(flat(section), /started no run/);
  assert.doesNotMatch(flat(section), /domain acceptance verified/);
});

// ---------------------------------------------------------------------------
// The defect cannot come back
// ---------------------------------------------------------------------------

test("the two-branch acceptance ternary is gone", () => {
  // The old block decided the posture from `metadata.acceptance_passed === true`
  // alone and printed one of two fixed sentences, discarding
  // `acceptance_reason`, `execution_label` and the whole `verification` block.
  assert.doesNotMatch(
    flat(section),
    /acceptance_passed === true \? "Domain acceptance verified by the bound executor\."/,
    "the hardcoded two-sentence posture must not return",
  );
});

test("the panel does not decide the posture from the boolean alone", () => {
  const idx = section.indexOf("Persisted workflow");
  const window = section.slice(idx, idx + 4200);
  assert.doesNotMatch(
    flat(window),
    /metadata\.acceptance_passed === true \?/,
    "the route sends no metadata, so no posture may be derived from it",
  );
});

test("the hardcoded 'Graph mechanics completed only' sentence is gone", () => {
  // True, and it named none of: which nodes declared a check, that the named
  // check was NOT RUN, or why the posture exists.
  assert.doesNotMatch(section, /Graph mechanics completed only; the default digest executor/);
});

// ---------------------------------------------------------------------------
// The module keeps the rules the panel relies on
// ---------------------------------------------------------------------------

test("the module decides `ran` from the status word, not from `passed`", () => {
  // `not_run` reports `passed: false` because nothing passed. Deriving `ran` from
  // `passed` would render every unrun check as a failure.
  assert.match(view, /const ran = status !== null && status !== "not_run"/);
});

test("the module quotes the server's reason for an unrun check", () => {
  assert.match(view, /not run — \$\{reason\}/);
});

test("the module keeps an absent acceptance flag distinct from a false one", () => {
  assert.match(view, /typeof md\.acceptance_passed === "boolean" \? md\.acceptance_passed : null/);
});

test("the module states that nothing declared a verification rather than that all passed", () => {
  assert.match(view, /no node declared a verification for this run/);
  // Scoped to CODE, not prose: the module's own rules table quotes
  // "all checks passed" as the wrong rendering, so a whole-file search matches
  // the documentation of the rule instead of a violation of it.
  const code = view
    .replace(/\/\*[\s\S]*?\*\//g, " ")
    .replace(/(^|\n)\s*\/\/[^\n]*/g, "$1");
  assert.doesNotMatch(code, /all checks passed/, "the phrase may appear only in the docs");
});
