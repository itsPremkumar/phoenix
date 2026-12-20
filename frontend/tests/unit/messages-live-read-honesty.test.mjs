// messages-live-read-honesty.test.mjs - RTM-5 / RTM-12.
//
// Two claims the Messages UI used to make without earning them:
//
//   RTM-5  The composer said "Polling" when the room stream was offline, but
//          nothing polls the open transcript: the workspace's 10s refresh
//          covers the list/tree/DMs/roster and is off by default. The honest
//          fallback is the "Offline" label plus a refresh the operator can run.
//   RTM-12 Every SSE arrival marked the newest message read, even when the tab
//          was hidden or the operator was scrolled up in history. A read
//          receipt now needs a visible tab parked at the bottom.
//
// The hook and composer are pinned from their shipped source - the same
// contract style the other Messages suites use.
//
// node --test tests/unit/messages-live-read-honesty.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");
// The read receipt and its visibility/position gate moved to the room-list
// model, which owns the open room's read state.
const HOOK = read("../../src/components/messages/use-room-list.ts");
const COMPOSER = read("../../src/components/messages/MessageComposer.tsx");

test("RTM-12: a read receipt needs a visible tab and a transcript at the bottom", () => {
  assert.match(
    HOOK,
    /document\.addEventListener\("visibilitychange", onVisibility\)/,
    "the hook must track the tab's visibility",
  );
  assert.match(
    HOOK,
    /document\.visibilityState !== "hidden"/,
    "a hidden tab is not visible",
  );
  assert.match(
    HOOK,
    /if \(!pageVisible \|\| !atBottom\) return;/,
    "the read effect must refuse to run while hidden or scrolled up",
  );
});

test("RTM-12: the read write is the gated effect, not the room open", () => {
  const receipt = HOOK.indexOf("markRoomMessageRead(sel.name, lastMsgId)");
  assert.ok(receipt >= 0, "the durable read receipt must still be written");
  const before = HOOK.slice(Math.max(0, receipt - 400), receipt);
  assert.ok(
    before.includes("if (!pageVisible || !atBottom) return;"),
    "the durable read receipt must sit behind the visibility/position gate",
  );
  assert.doesNotMatch(
    HOOK,
    /setRoomRead\(\{ name, state: "ok" \}\);\s*\n\s*markSeen/,
    "opening a room must not mark it seen unconditionally",
  );
});

test("RTM-12: scrolling updates the state the read gate reads", () => {
  assert.match(
    HOOK,
    /atBottomRef\.current = bottom;\s*\n\s*setAtBottom\(bottom\);/,
    "the scroll handler must keep the ref and the state in agreement",
  );
});

test("RTM-5: the offline composer says Offline and offers a refresh, never polling", () => {
  assert.match(COMPOSER, /: "Offline"\}/, "the offline label must say Offline");
  assert.match(
    COMPOSER,
    /Live stream offline — refresh the room to see new messages/,
    "the offline title must say a refresh is needed",
  );
  assert.match(
    COMPOSER,
    /Refresh/,
    "the offline state must offer the refresh it asks for",
  );
  assert.doesNotMatch(
    COMPOSER,
    /falls back to polling|polling until confirmed|: "Polling"/,
    "the composer must not claim polling that does not happen",
  );
});
