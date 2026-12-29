// new-conversation-quiet.test.mjs - a new conversation is a greeting, three
// starters and a quiet composer; the advanced controls stay one level down.
//
// WHY SOURCE PINS
// ---------------
// The claims are about what the shipped components render and wire: the landing
// offers starters that only seed a draft, the composer's resting row carries no
// swarm send button and no standalone subagent selector, voice is absent while
// the engine is unavailable, and every hidden control still has an owner. A Node
// test cannot observe a rendered React tree here (the component harnesses in
// this suite are per-file bespoke), so each assertion names the exact string or
// import that would disappear with the behaviour.
//
// RETENTION
// ---------
// No mode, control or feature is deleted by the quiet landing:
//   mode catalog        -> ComposerModes sheet (all of CHAT_MODES, by mapping)
//   runtime workers     -> the complete native selector inside that sheet
//   swarm toggle/topology/concurrency -> SwarmModeControl inside the sheet
//   voice controls      -> ComposerVoice (hidden only when the engine is unavailable)
//   APEX autopilot      -> overflow tray
//   reasoning effort    -> overflow tray
//   subagent capacity   -> overflow tray
//   delegation preview  -> overflow tray
//   send / stop         -> the composer core row
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { assertNoForbiddenConstructs } from "./forbidden-constructs.mjs";
import { moduleUrl } from "../support/test-modules.mjs";

const { CHAT_MODES, chatModesByGroup } = await import(moduleUrl("chat-modes"));

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const landing = read("../../src/components/chat-shell/ChatShellLanding.tsx");
const chat = read("../../src/components/ChatView.tsx");
const composer = read("../../src/components/Composer.tsx");
const modes = read("../../src/components/chat/composer/ComposerModes.tsx");
const voice = read("../../src/components/chat/composer/ComposerVoice.tsx");

/** The slice from `needle` on, so "inside this control" is checkable by order. */
const after = (source, needle) => {
  const index = source.indexOf(needle);
  assert.notEqual(index, -1, `expected ${JSON.stringify(needle)} in the source`);
  return source.slice(index);
};

/** The slice between two markers, both included. */
const between = (source, start, end) => {
  const from = source.indexOf(start);
  assert.notEqual(from, -1, `expected ${JSON.stringify(start)} in the source`);
  const to = source.indexOf(end, from);
  assert.notEqual(to, -1, `expected ${JSON.stringify(end)} after it`);
  return source.slice(from, to + end.length);
};

// ---------------------------------------------------------------------------
// 1. Quiet at rest: no swarm send, no standalone subagent dropdown
// ---------------------------------------------------------------------------

test("a new conversation renders no swarm send button and no standalone subagent dropdown", () => {
  // Swarm is a mode the operator picks, never the initial state.
  assert.match(composer, /swarmModeEnabled = false/);
  assert.match(chat, /const \[swarmModeEnabled, setSwarmModeEnabled\] = useState\(false\)/);
  // The send button only names the swarm once swarm is actually selected.
  assert.match(composer, /swarmModeEnabled\s*\?\s*"Send as swarm"\s*:\s*"Send message"/);

  // The native selector (the runtime `type:*` workers, the failure sentinels)
  // is one level down inside the modes sheet, not a toolbar dropdown.
  const sheet = between(composer, "<ComposerModes", "</ComposerModes>");
  assert.match(sheet, /aria-label="Subagent mode"/);
  assert.equal(
    (composer.match(/aria-label="Subagent mode"/g) ?? []).length,
    1,
    "exactly one subagent selector, and it lives in the sheet",
  );
  assert.ok(
    composer.indexOf('aria-label="Subagent mode"') > composer.indexOf("<ComposerModes"),
    "the selector is rendered inside the modes sheet",
  );

  // No standalone swarm control in the composer row either.
  assert.doesNotMatch(composer, /<SwarmModeControl/);
});

// ---------------------------------------------------------------------------
// 2. Voice: absent while unavailable, reachable when available
// ---------------------------------------------------------------------------

test("voice buttons are absent while the engine is unavailable", () => {
  assert.match(composer, /<ComposerVoice\b/, "the core row keeps the voice group");
  assert.doesNotMatch(composer, /<VoiceControls\b/, "the raw buttons are owned by the group");
  assert.match(voice, /getCapabilities\(\)/, "availability is a real read, not a guess");
  assert.match(
    voice,
    /if \(availability === "loading" \|\| availability === "unavailable"\) return null;/,
    "nothing is mounted while the answer is pending or positively unavailable",
  );
});

test("voice stays reachable when the engine is available", () => {
  assert.match(
    voice,
    /<VoiceControls \{\.\.\.props\} \/>/,
    "the full control set renders when available",
  );
  assert.match(voice, /<fieldset/);
  assert.match(voice, /<legend className="sr-only">Voice input<\/legend>/);
  // A failed read is not "unavailable": the controls stay and disclose the reason.
  assert.match(voice, /\.catch\(/);
  assert.match(voice, /setAvailability\("unknown"\)/);
});

// ---------------------------------------------------------------------------
// 3. Three starters, and a starter is a draft
// ---------------------------------------------------------------------------

test("three suggested starters exist", () => {
  assert.match(landing, /export const LANDING_STARTERS/);
  const declaration = after(landing, "export const LANDING_STARTERS");
  const entries = declaration.match(/id: "[^"]+",\s*label: "[^"]+",\s*prompt: "[^"]+"/g) ?? [];
  assert.equal(entries.length, 3, "exactly three starters are offered");
  assert.match(landing, /LANDING_STARTERS\.map\(/, "the list is rendered from the one declaration");
});

test("activating a starter seeds the composer draft without sending it", () => {
  assert.match(
    landing,
    /onClick=\{\(\) => onPickStarter\(starter\.prompt\)\}/,
    "the starter hands its prompt to the caller",
  );
  assert.doesNotMatch(landing, /onSubmit|sendMessage/, "the landing cannot send");

  const handler = between(chat, "const handlePickStarter", "};");
  assert.match(handler, /setInput\(prompt\)/, "the prompt becomes the draft");
  assert.doesNotMatch(handler, /sendMessage|handleSubmit/, "a starter never dispatches a run");
  assert.match(chat, /onPickStarter=\{handlePickStarter\}/);
});

// ---------------------------------------------------------------------------
// 4. Retention: every hidden control still has an owner
// ---------------------------------------------------------------------------

test("every control hidden from the landing is still reachable one level down", () => {
  // Every mode: the sheet maps the catalog itself, so completeness is structural.
  assert.equal(chatModesByGroup().flatMap((section) => section.modes).length, CHAT_MODES.length);
  assert.match(modes, /chatModesByGroup\(\)/);
  assert.match(modes, /section\.modes\.map/);

  // Swarm settings and the complete selector stay in the sheet.
  assert.match(modes, /<SwarmModeControl/);

  // Voice stays in its group.
  assert.match(voice, /<VoiceControls \{\.\.\.props\} \/>/);

  // APEX, effort, capacity and the plan preview stay in the overflow tray.
  const overflow = after(composer, 'aria-controls="composer-overflow"');
  for (const control of [
    "<ApexModePicker />",
    "ReasoningEffortPicker",
    "Concurrent subagents",
    "Total subagents",
    "DelegationPlanPreview",
  ]) {
    assert.ok(overflow.includes(control), `${control} stays reachable from the overflow`);
  }
  assert.equal(
    (composer.match(/<ApexModePicker \/>/g) ?? []).length,
    1,
    "the control moved, it was not copied or deleted",
  );
});

// ---------------------------------------------------------------------------
// 5. No forbidden construct in the new/modified files
// ---------------------------------------------------------------------------

test("no forbidden construct in the landing or the new ChatView starter wiring", () => {
  const entries = [
    ["ChatShellLanding.tsx", landing],
    ["ChatView.tsx handlePickStarter", between(chat, "const handlePickStarter", "};")],
    ["ChatView.tsx <ChatShellEmptyState>", between(chat, "<ChatShellEmptyState", "/>")],
  ];
  assertNoForbiddenConstructs(entries, (name) => `${name} introduces a forbidden construct`);
});
