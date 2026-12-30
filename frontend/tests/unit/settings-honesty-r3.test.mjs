// settings-honesty-r3.test.mjs — SettingsSection must report what it measured,
// and only what it measured (UX3-7, UX3-13, UX3-14, UX3-15).
//
// Why source pins: no harness in this repo loads `SettingsSection.tsx` (a
// 1,700-line component over the whole client layer). Pure client behaviour is
// tested for real elsewhere; these pins guard the operator-facing claims that
// only exist inside the component.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/SettingsSection.tsx", import.meta.url),
  "utf8",
);

/* ── UX3-7: a failed model-catalog read is not an empty catalog ───────────── */

test("a failed model-catalog read drops the count instead of printing 0", () => {
  assert.match(section, /tab\.id === "models" && !modelsLoading && !modelsUnavailable/);
  // The card heading is a count only when the read answered.
  assert.match(
    section,
    /modelsLoading \|\| modelsUnavailable\s*\?\s*"Available Reasoning Models"\s*:\s*`Available Reasoning Models \(\$\{models\.length\}\)`/,
  );
});

test("the empty catalog state is only for a read that answered", () => {
  assert.match(section, /empty=\{!modelsLoading && !modelsUnavailable && models\.length === 0\}/);
  // The failure is named as a failure, never as "the Gateway returned an empty
  // model catalog", and it does not claim the cards are builtins.
  assert.match(
    section,
    /The model catalog could not be read from the Gateway, so the models it offers are unknown rather than none\./,
  );
  assert.doesNotMatch(section, /The entries below are the builtin free models/);
});

/* ── UX3-13: the instance card uses the not-reported vocabulary ───────────── */

test("the instance card never prints 'vunknown', 'commit unknown' or 'update unknown'", () => {
  const start = section.indexOf("Instance & Update");
  assert.notEqual(start, -1);
  const card = section.slice(start, start + 1200);
  assert.doesNotMatch(card, /vunknown/);
  assert.doesNotMatch(card, /commit \$\{identity\?\.gitCommit \?\? "unknown"\}/);
  assert.doesNotMatch(card, /update \$\{updateState\}/);
  // The card is built from the shared not-reported word for each absent fact.
  assert.match(
    card,
    /identity\?\.alphaVersion\s*\? `v\$\{identity\.alphaVersion\}`\s*:\s*`version \$\{NOT_REPORTED\}`/,
  );
  assert.match(card, /commit \$\{identity\?\.gitCommit \?\? NOT_REPORTED\}/);
  assert.match(card, /update \$\{updateState === "unknown" \? NOT_REPORTED : updateState\}/);
  assert.match(card, /identity\?\.agentId \?\? NOT_REPORTED/);
});

/* ── UX3-14: the greeting preview is the SAVED identity ───────────────────── */

test("the greeting preview never presents the typed draft as the saved identity", () => {
  assert.doesNotMatch(section, /Greeted as "\$\{operatorDraft\}"/);
  assert.match(section, /const savedOperatorName = currentOperatorIdentity\(\)\.name;/);
  assert.match(section, /Greeted as "\$\{savedOperatorName\}"/);
  // A draft that differs is disclosed as unsaved rather than previewed as fact.
  assert.match(section, /operatorDraft\.trim\(\) !== \(savedOperatorName \?\? ""\)/);
  assert.match(section, /Unsaved draft/);
});

/* ── UX3-15: a read in flight is not "unreachable" ────────────────────────── */

test("feature flags render a loading state while the read is in flight, not an error", () => {
  assert.doesNotMatch(section, /Feature flags currently unreachable from the Gateway\./);
  assert.match(section, /loading=\{probing && features === null\}/);
  assert.match(section, /!probing && features === null\s*\?/);
  assert.match(section, /skeleton=\{<SkeletonList rows=\{2\} \/>\}/);
});
