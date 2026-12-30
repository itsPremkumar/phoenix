// h4-frontend-honesty-batch.test.mjs - lane Z2 pins for the Hunter H4
// frontend residuals: a caption that must match the order it renders, a
// filter that must not be dead, a control label that must not outrun the
// state it read, a presence dot that must not be a claim, a pick button
// that must expose its checked state, and a confirmation that must await
// the promise it was given.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const source = (path) => readFileSync(new URL(`../../src/${path}`, import.meta.url), "utf8");

const LEARNING = source("components/bots/BotLearningTab.tsx");
const LOGS = source("components/bots/settings/BotLogsPanel.tsx");
const SCREEN = source("components/bots/BotScreenPanel.tsx");
const DETAIL = source("components/bots/BotDetailView.tsx");
const CAPS = source("components/bots/CapabilityScopePanel.tsx");
const UI = source("components/bots/settings/section-ui.tsx");
const EDITOR = source("components/bots/settings/section-editor.ts");

// `chat-shell.ts` has relative imports, so it is loaded through the shared
// loader with linking stubs; the presence helpers under test never reach them.
const presence = await import(
  moduleUrl("chat-shell", {
    stubs: {
      "./default-agent": 'export const DEFAULT_AGENT_NAME = "Phoenix";',
      "./time": [
        "export const absoluteStamp = () => null;",
        "export const isRecent = () => false;",
        "export const PRESENCE_WINDOW_SECONDS = 300;",
        "export const relTime = () => null;",
      ].join(" "),
      "./projects": "export const listProjectAgents = async () => [];",
      "./threads-ext": "export const threadTitle = () => null;",
    },
  })
);

/* H4-5 ── the timeline caption must name the order the rows render in ──── */
test("H4-5 the timeline caption names the order its rows are rendered in", () => {
  assert.match(LEARNING, /\[\.\.\.items\]\.reverse\(\)/, "the timeline renders newest first");
  assert.match(LEARNING, /newest first/);
  assert.doesNotMatch(LEARNING, /oldest first/);
});

/* H4-6 ── a level filter is only offered for a level that was reported ─── */
test("H4-6 the level filter is gated on a level the served lines carry", () => {
  assert.match(
    LOGS,
    /const levelReported = page !== null && page\.lines\.some\(/,
    "the panel reads whether any served line carries a level",
  );
  assert.match(
    LOGS,
    /disabled=\{unavailable \|\| !levelReported\}/,
    "the selector is disabled when no level was reported",
  );
  assert.match(LOGS, /No served line carries a level/, "the disabled selector states why");
});

/* H4-7 ── the screen panel must not infer autonomy from takeover being off */
test("H4-7 the screen panel shows the bot state it read instead of assuming autonomy", () => {
  assert.match(SCREEN, /status\.bot_state/, "the reported state is rendered");
  assert.doesNotMatch(
    SCREEN,
    /Autonomous Bot Control/,
    "no autonomy claim from takeover being off",
  );
});

/* H4-8 ── unrecorded presence is not a dot and not a "Ready" claim ─────── */
test("H4-8 unrecorded presence is labelled unrecorded and draws no dot", () => {
  assert.equal(presence.presenceLabel("unrecorded"), "presence not reported");
  assert.equal(
    presence.presenceDotClass("unrecorded"),
    "",
    "no dot for a claim the Gateway did not make",
  );
  // The readings that ARE recorded keep their dot and word.
  assert.equal(presence.presenceLabel("recent"), "Online");
  assert.equal(presence.presenceLabel("idle"), "Idle");
  assert.notEqual(presence.presenceDotClass("recent"), "");
  assert.notEqual(presence.presenceDotClass("idle"), "");
});

/* H4-9 ── never offer a "not reported" choice the PUT body cannot carry ── */
test("H4-9 the not-reported choice is not offered when it cannot be saved", () => {
  // The PUT body is the changed-fields object, and changedSettingFields drops
  // an undefined value: picking "not reported" would send nothing and the
  // stored value would return on reload. The server stores a whole section
  // object, so sending a null field would also wipe its siblings - there is no
  // safe per-field clear on this wire.
  assert.match(EDITOR, /if \(value === undefined\) continue;/);
  // So the control may DISPLAY the absent state but must not OFFER it.
  assert.match(UI, /<option value="" disabled>/);
  assert.doesNotMatch(UI, /<option value="">/);
});

/* H4-11 ── a pick button must expose its checked state to assistive tech ─ */
test("H4-11 a capability pick exposes whether it is selected", () => {
  assert.match(CAPS, /aria-pressed=\{checked\}/);
});

/* H4-12 ── the confirmation must await the action's promise ────────────── */
test("H4-12 delete/archive confirmations get the promise, not a discarded one", () => {
  assert.match(DETAIL, /onConfirmDelete=\{runDelete\}/);
  assert.match(DETAIL, /onConfirmArchive=\{runArchive\}/);
  assert.doesNotMatch(DETAIL, /onConfirmDelete=\{\(\) => void runDelete\(\)\}/);
  assert.doesNotMatch(DETAIL, /onConfirmArchive=\{\(\) => void runArchive\(\)\}/);
});
