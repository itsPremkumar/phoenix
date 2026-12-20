// messages-sse-subscription.test.mjs - MSG-4: one room subscription per room.
//
// The room SSE effect depends on `sel`. openRoom used to replace `sel` with a
// fresh object on every call, so each successful stream open (onReopen) that
// re-read the room tore the subscription down and resubscribed with a fresh
// cursor - forever. The two invariants pinned here are:
//   1. re-opening the same room keeps the SAME `sel` object, and
//   2. the stream's reopen callback only refetches after an actual reconnect.
//
// The hook is pinned from its shipped source (the same contract style as the
// other Messages suites); the reopen gate itself is driven for real in
// sse-reopen-gate.test.mjs.
//
// node --test tests/unit/messages-sse-subscription.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

// The workspace hook and the room-subscription hook it composes: the
// subscription effect moved to use-room-sse.ts, while openRoom's selection
// reuse stayed in useMessagesWorkspace.ts.
const HOOK = [
  "../../src/components/messages/useMessagesWorkspace.ts",
  "../../src/components/messages/use-room-list.ts",
  "../../src/components/messages/use-room-sse.ts",
]
  .map((path) => readFileSync(new URL(path, import.meta.url), "utf8"))
  .join("\n");

test("re-opening the same room keeps the selection object, so the stream is not torn down", () => {
  // A functional update that returns the previous object for the same room:
  // React then bails out and the [sel] effect does not resubscribe.
  assert.match(
    HOOK,
    /setSel\(\(prev\) =>\s*\n\s*prev && prev\.kind === "group" && prev\.name === name\s*\n\s*\? prev\s*\n\s*: \{ kind: "group", name \},\s*\n\s*\)/,
    "openRoom must reuse the existing group selection for the same room",
  );
});

test("the room stream refetches only after an actual reconnect", () => {
  // onReopen fires on the first open too; the gate is what keeps that first
  // open from re-reading the room and re-entering this effect.
  assert.match(
    HOOK,
    /const reloadAfterReconnect = skipFirstOpen\(reloadRoom\)/,
    "the reopen callback must ignore the subscription's first open",
  );
  assert.match(
    HOOK,
    /subscribeRoomEvents\([\s\S]*?reloadAfterReconnect,?\s*\)/,
    "the gated callback is what the room subscription gets as onReopen",
  );
});
