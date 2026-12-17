import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

/**
 * The bot card is one clickable surface that CONTAINS real controls (Chat,
 * Project, Details). A keypress on those controls must not also fire the
 * card's own select action: Enter on "Chat" used to open the chat and select
 * the card, so one key did two things and the second was invisible.
 *
 * The suite has no DOM, so this pins the guard and the card's structure.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const card = read("../../src/components/bots/BotProfileCard.tsx");

test("the card's key handler ignores keys from its inner controls", () => {
  assert.match(card, /e\.target !== e\.currentTarget/);
  const handler = card.slice(card.indexOf("onKeyDown"), card.indexOf("onKeyDown") + 700);
  const guardAt = handler.indexOf("e.target !== e.currentTarget");
  const actionAt = handler.indexOf('e.key === "Enter"');
  assert.ok(guardAt !== -1 && actionAt > guardAt, "the guard must run before the select action");
});

test("inner controls still own their clicks", () => {
  assert.match(card, /event\.stopPropagation\(\);\s*\n\s*onSelect\(bot\)/);
  assert.match(card, /e\.stopPropagation\(\);\s*\n\s*onChat\(bot\)/);
  assert.match(card, /onClick=\{\(e\) => e\.stopPropagation\(\)\}/);
});

test("the card stays a labelled selectable surface", () => {
  assert.match(card, /role="button"/);
  assert.match(card, /tabIndex=\{0\}/);
});

test("the profile button does not promise a project action it cannot perform", () => {
  // It opens the same panel as the card click; there is no project creation
  // behind it, so the old "Project" label and create-project title were a
  // promise the control never kept.
  assert.doesNotMatch(card, /Create a project led by/);
  assert.doesNotMatch(card, />\s*Project\s*</);
  assert.match(card, />\s*Profile\s*</);
  assert.match(card, /profile panel - projects, capabilities and model settings live there/);
});
