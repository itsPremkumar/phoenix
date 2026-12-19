// chat-shell-destinations.test.mjs - a menu row or quick action must go
// somewhere real, and its label must name where it goes.
//
// WHY SOURCE PINS. These controls need the whole chat shell (browser session,
// Gateway reads, effects) to render, so a rendered assertion is not available
// in this suite; the house style for that is a structural pin that names the
// exact string a refactor would drop (chat-shell-breadcrumb.test.mjs says the
// same). Each assertion below is the invariant, not a snapshot of the fix.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const HEADER = read("../../src/components/chat-shell/ProjectContextHeader.tsx");
const DETAIL = read("../../src/components/chat-shell/ProjectDetailPanel.tsx");

test("the bot's-conversations menu row opens that bot's conversations", () => {
  // THE DEFECT: `onViewConversations={() => {}}`. BotDropdownMenu renders the
  // row unconditionally, so a missing handler is a dead control the operator
  // can click, not a row that is withheld.
  assert.doesNotMatch(
    HEADER,
    /onViewConversations=\{\(\) => \{\}\}/,
    "an empty handler is exactly the no-op the row was reported for",
  );
  assert.match(
    HEADER,
    /onViewConversations=\{\(\) => \{/,
    "the row must receive a handler with a body",
  );
  // The bot page is where a bot's conversations live (Groups & rooms, direct
  // messages). It is a real route - `/bots/:name` - not a workspace view, so
  // it is reached by URL, the same way the rest of the app links to it.
  assert.match(
    HEADER,
    /botDetailUrl\(bot\.name\)/,
    "the destination is the selected bot's own page, not a generic list",
  );
  // With no bot selected there is no bot page; the Messages workspace is the
  // conversations view, so the row stays a destination rather than dying.
  assert.match(
    HEADER,
    /onOpenView\("messages"\)/,
    "the no-bot case must still land on a conversations surface",
  );
});

test("the pinned bot is shown with its model, or the absence is named", () => {
  // A pinned bot without its model cannot be told apart from another bot with
  // the same display name; an absent model is "model not reported", never a
  // blank that reads as a failed read.
  assert.match(HEADER, /bot\?\.model/);
  assert.match(HEADER, /model not reported/);
  assert.match(HEADER, /data-pinned-model=\{/);
});

test("the agent switcher lists each bot once", () => {
  // The roster is assembled from more than one source and can carry the same
  // bot twice; two rows for one bot both claim the selection.
  assert.match(HEADER, /dedupeBots\(bots\)/);
  assert.match(HEADER, /<BotDropdownMenu\s+bots=\{rosterBots\}/);
});

test("the Files quick action is named for what it opens", () => {
  const marker = DETAIL.indexOf("Open Files");
  assert.notEqual(marker, -1, "the action must say it opens Files");
  assert.doesNotMatch(
    DETAIL,
    /Add Files/,
    "the old label promised an upload the control never performed",
  );

  const start = DETAIL.lastIndexOf("<button", marker);
  const end = DETAIL.indexOf("</button>", marker);
  assert.ok(start !== -1 && end > marker, "the label must sit inside a button");
  const action = DETAIL.slice(start, end);
  assert.match(action, /onOpenView\("files"\)/, "it opens the Files view");
  assert.doesNotMatch(
    action,
    /<Upload\b/,
    "an upload glyph on a navigation control is the same false promise as the label",
  );
});
