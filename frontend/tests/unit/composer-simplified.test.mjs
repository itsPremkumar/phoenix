// composer-simplified.test.mjs - the composer is quiet by default and every
// mode and control stays reachable one level down.
//
// WHY SOURCE PINS
// ---------------
// The claims are "the shipped composer renders this row", "the sheet maps the
// whole catalog" and "swarm is a mode of the send button". A Node test cannot
// observe any of that without a browser, and the pure parts of the mode catalog
// are already driven by `chat-modes.test.mjs`. What a refactor would silently
// drop is the wiring, so each assertion names the exact string or import that
// would disappear with it.
//
// RETENTION
// ---------
// No mode, control or feature may be deleted. The inventory this file pins:
//   mode catalog        -> ComposerModes sheet (all of CHAT_MODES, by mapping)
//   named workers       -> the complete native selector inside that sheet
//   subagent capacity   -> overflow menu
//   delegation preview  -> overflow menu
//   swarm toggle/topology/concurrency -> SwarmModeControl inside the sheet
//   model menu          -> ComposerModelChip
//   voice controls      -> ComposerVoice (hidden only when the engine is unavailable)
//   APEX autopilot      -> overflow menu
//   reasoning effort    -> overflow menu
//   insert/polish/send  -> the core row
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { CHAT_MODES, chatModesByGroup } = await import(moduleUrl("chat-modes"));

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const composer = read("../../src/components/Composer.tsx");
const modes = read("../../src/components/chat/composer/ComposerModes.tsx");
const swarmControl = read("../../src/components/SwarmModeControl.tsx");
const modelChip = read("../../src/components/chat/composer/ComposerModelChip.tsx");
const voice = read("../../src/components/chat/composer/ComposerVoice.tsx");

/** The source from `needle` on, so "inside the overflow" is checkable by order. */
const after = (source, needle) => {
  const index = source.indexOf(needle);
  assert.notEqual(index, -1, `expected ${JSON.stringify(needle)} in the source`);
  return source.slice(index);
};

// ---------------------------------------------------------------------------
// The quiet core
// ---------------------------------------------------------------------------

test("the core row is message, attach, voice and send", () => {
  assert.match(composer, /<textarea\b/, "the message box is the core");
  assert.match(composer, /aria-label="Message the agent"/);
  assert.match(composer, /<InsertMenu\b/, "attach stays on the core row");
  assert.match(composer, /<ComposerVoice\b/, "voice stays on the core row");
  assert.match(
    composer,
    /aria-label=\{\s*!input\.trim\(\)\s*\?\s*"Send message \(type a message first\)"\s*:\s*swarmModeEnabled\s*\?\s*"Send as swarm"\s*:\s*"Send message"\s*\}/,
    "the disabled send button explains why it cannot be used, and active sends name their mode",
  );
  assert.match(
    composer,
    /aria-label="Stop generating"/,
    "stop stays reachable while a run is in flight",
  );
});

test("the mode chip, the model chip and the core row are all rendered", () => {
  assert.match(composer, /<ComposerModes\b/);
  assert.match(composer, /<ComposerModelChip\b/);
  const messageBox = composer.indexOf('aria-label="Message the agent"');
  assert.ok(messageBox > 0, "the message box is rendered");
  assert.ok(
    composer.indexOf("<ComposerModes") < messageBox,
    "the mode chip sits above the message box",
  );
  assert.ok(
    composer.indexOf("<ComposerModelChip") < messageBox,
    "the model chip sits above the message box",
  );
});

// ---------------------------------------------------------------------------
// The modes sheet: the one home, and it keeps the whole catalog
// ---------------------------------------------------------------------------

test("the modes sheet renders the whole catalog, grouped and described", () => {
  // Mapping the catalog's own sections is what makes "every CHAT_MODES id is
  // in the sheet" true by construction rather than by a hand-kept list.
  assert.match(modes, /chatModesByGroup\(\)/);
  assert.match(modes, /section\.modes\.map/);
  assert.match(modes, /mode\.description/, "each row carries its one-line description");
  assert.doesNotMatch(modes, /const MODES\s*[:=]/, "the sheet keeps no private mode list");
  assert.equal(
    chatModesByGroup().flatMap((section) => section.modes).length,
    CHAT_MODES.length,
    "grouping is complete: the sheet's source covers every catalog mode",
  );
});

test("the sheet is searchable because the catalog exceeds eight modes", () => {
  assert.ok(CHAT_MODES.length > 8, "the search is required by the catalog size");
  // Searchability is derived from the modes actually on offer (the backend can
  // hide whole families), never from a hardcoded true or the full catalog size.
  assert.match(
    modes,
    /availableCount > 8/,
    "searchability is derived from the offered modes, not guessed",
  );
  assert.match(modes, /type="search"/);
  assert.match(
    modes,
    /No mode matches/,
    "an empty search result says so instead of rendering nothing",
  );
});

test("the complete native selector and the swarm settings live inside the sheet", () => {
  // The select (including the runtime `type:*` workers the static catalog
  // cannot enumerate) and SwarmModeControl moved one level down, not away.
  assert.match(composer, /<ComposerModes[\s\S]*aria-label="Subagent mode"/);
  assert.match(
    composer,
    /<ComposerModes[\s\S]*<optgroup key=\{group\.id\} label=\{group\.label\}>/,
  );
  assert.match(modes, /<SwarmModeControl/);
  assert.match(modes, /swarmControls|SwarmModeControl/);
});

test("the mode chip names runtime workers from the selector's own label", () => {
  // `CHAT_MODES` cannot enumerate the Gateway's `type:*` workers, so the chip
  // takes the selected row's label from the complete selector's catalog.
  assert.match(modes, /selectedLabel\?: string \| undefined/);
  assert.match(modes, /Mode: \$\{selectedLabel \|\| modeLabel\(value\)\}/);
  assert.match(composer, /const selectedDelegationLabel = useMemo/);
  assert.match(composer, /group\.options\.find\(\(option\) => option\.value === delegationMode\)/);
  assert.match(composer, /selectedLabel=\{selectedDelegationLabel\}/);
});

// ---------------------------------------------------------------------------
// Swarm is a mode of sending
// ---------------------------------------------------------------------------

test("swarm is a send mode, not a permanent standalone button", () => {
  assert.doesNotMatch(
    composer,
    /<SwarmModeControl/,
    "the standalone swarm control left the composer row",
  );
  assert.match(modes, /<SwarmModeControl/, "...and is rendered by the modes sheet");
  assert.match(
    composer,
    /swarmModeEnabled\s*\?\s*"Send as swarm"\s*:\s*"Send message"/,
    "the send button reads Send as swarm only while swarm is selected",
  );
  // Picking any other mode leaves swarm; picking a swarm mode enters it.
  assert.match(modes, /onSwarmChange\(false\)/);
  assert.match(modes, /onSwarmChange\(true\)/);
  assert.match(composer, /onSwarmChange=\{/);
  // The toggle and the send button used to share one accessible name; the
  // toggle is "Swarm mode" and only the send is "Send as swarm".
  assert.match(swarmControl, /<span>Swarm mode<\/span>/);
  assert.doesNotMatch(
    swarmControl,
    /Send as swarm/,
    "the toggle must not duplicate the send's name",
  );
});

// ---------------------------------------------------------------------------
// Voice: one group, and no dead controls when the engine is unavailable
// ---------------------------------------------------------------------------

test("voice controls are grouped and hidden when the engine is unavailable", () => {
  assert.doesNotMatch(
    composer,
    /<VoiceControls\b/,
    "the composer renders the voice group, not the raw controls",
  );
  assert.match(voice, /<VoiceControls\b/);
  assert.match(voice, /<fieldset/, "the controls stay one labelled group");
  assert.match(voice, /getCapabilities\(\)/, "availability is a real read");
  assert.match(voice, /return null/, "an unavailable engine renders no voice controls");
  // A failed read is not "unavailable": the controls (which disclose the
  // reason themselves) stay on screen rather than being hidden on a guess.
  assert.match(voice, /\.catch\(/, "the failed read has an explicit branch");
});

// ---------------------------------------------------------------------------
// The overflow: everything advanced, one level down
// ---------------------------------------------------------------------------

test("APEX and the advanced run controls live in the overflow menu", () => {
  const overflow = after(composer, 'aria-controls="composer-overflow"');
  assert.match(overflow, /aria-label="More composer controls"/);
  assert.match(overflow, /\{overflowOpen && \(/);
  assert.match(overflow, /id="composer-overflow"/);
  assert.match(overflow, /<ApexModePicker \/>/, "APEX autopilot is in the overflow");
  assert.match(
    overflow,
    /\{onEffortChange && \(\s*<ReasoningEffortPicker/,
    "reasoning effort is in the overflow, and only when it can be driven",
  );
  assert.match(overflow, /Concurrent subagents/, "the worker capacity toggles are in the overflow");
  assert.match(overflow, /Total subagents/);
  assert.match(overflow, /<DelegationPlanPreview/, "the advisory plan preview is in the overflow");
  assert.equal(
    (composer.match(/<ApexModePicker \/>/g) ?? []).length,
    1,
    "exactly one APEX control, as before",
  );
});

// ---------------------------------------------------------------------------
// The model chip
// ---------------------------------------------------------------------------

test("the model chip owns the model menu and its fallback list", () => {
  assert.match(modelChip, /<ModelMenu\b/);
  assert.match(modelChip, /BUILTIN_FREE_MODELS/);
  assert.match(modelChip, /effectiveModels/);
  assert.doesNotMatch(composer, /<ModelMenu\b/, "the composer renders the chip, not the menu");
});
