import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

/**
 * The bot card is one clickable surface that CONTAINS real controls (Chat,
 * Details). A composite `role="button"` around real buttons is invalid: ARIA
 * treats a button's descendants as presentational, so the nested controls
 * disappear from the accessibility tree and a keypress on them bubbles into
 * the card's activation.
 *
 * The card therefore follows the roster's AgentCard split: the card body is a
 * native <button>, and the footer controls are siblings. The suite has no DOM,
 * so this pins that structure in the source.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const card = read("../../src/components/bots/BotProfileCard.tsx");

/** The card body's native button: from its opening tag to its closing tag. */
function selectSurface(source) {
  const actionAt = source.indexOf("onClick={() => onSelect(bot)}");
  assert.notEqual(actionAt, -1, "the card must keep its select action");
  const openAt = source.lastIndexOf("<button", actionAt);
  const closeAt = source.indexOf("</button>", actionAt);
  assert.ok(openAt !== -1 && closeAt !== -1, "the select action must live on a real button");
  return source.slice(openAt, closeAt);
}

test("the card's select surface is a native button, not a composite widget", () => {
  const surface = selectSurface(card);
  assert.match(surface, /^<button\s+type="button"/);
  assert.match(surface, /onClick=\{\(\) => onSelect\(bot\)\}/);
  assert.match(surface, /aria-label=/);
  // No hand-rolled button semantics survive beside the native element.
  assert.doesNotMatch(card, /role="button"/);
  assert.doesNotMatch(card, /tabIndex=\{0\}/);
  assert.doesNotMatch(card, /onKeyDown/);
});

test("the inner controls are siblings of the select surface, not descendants", () => {
  const surface = selectSurface(card);
  assert.doesNotMatch(surface, /onChat\(bot\)/, "Chat must not live inside the select button");
  assert.doesNotMatch(
    surface,
    /\/bots\/\$\{encodeURIComponent/,
    "Details must not live inside the select button",
  );
  assert.match(card, /onClick=\{\(\) => onChat\(bot\)\}/);
  assert.match(card, /href=\{`\/bots\/\$\{encodeURIComponent\(bot\.name\)\}`\}/);
  // Nothing needs to stop a click bubbling into the card any more.
  assert.doesNotMatch(card, /stopPropagation/);
});

test("the card stays a labelled selectable surface", () => {
  const surface = selectSurface(card);
  assert.match(surface, /aria-label=\{`Open \$\{rosterLabel \?\? botDisplayName\(bot\)\}`\}/);
  assert.match(surface, /<h3/, "the visible name stays inside the select surface");
  assert.match(surface, /focus-visible:ring-2/, "the native button owns the focus ring");
});

test("no per-card control repeats the card's own select action (BOT-22)", () => {
  // The card body already opens the profile panel. The old "Project" button
  // opened the same panel, and renaming it "Profile" kept the duplicate: two
  // controls, one action. It is removed; Chat and Details are the two real,
  // distinct actions left, and each does what its label says.
  assert.doesNotMatch(card, />\s*Profile\s*</, "the duplicate profile control must be gone");
  assert.doesNotMatch(card, /Create a project led by/);
  assert.equal(
    (card.match(/onSelect\(bot\)/g) ?? []).length,
    1,
    "only the card's native select surface may select the bot",
  );
  assert.match(card, />\s*Chat\s*</);
  assert.match(card, />\s*Details\s*</);
});
