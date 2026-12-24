// bot-screen.test.mjs - the screen answer is normalized, never cast.
//
// The panel used to do `(await res.json()) as BotScreenStatus`. A cast checks
// nothing: a missing field crashed at render (`undefined.trim()`), and an
// absent `takeover_active` silently became "no human takeover" because the
// cast promised a boolean. These pins hold the normalizer to the honesty
// contract: absent is null, a wrong type is null, and a reported `false`
// stays distinct from both.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const screen = await import(moduleUrl("bot-screen"));

test("a full answer maps every field verbatim", () => {
  const status = screen.normalizeBotScreenStatus({
    bot_id: "bot-1",
    bot_name: "quill",
    bot_state: "working",
    takeover_active: true,
    takeover_by: "operator",
    takeover_at: "2026-12-21T10:00:00Z",
    active_thread_id: "thread-9",
    stream_url: "/api/bots/quill/screen/stream",
  });
  assert.deepEqual(status, {
    bot_id: "bot-1",
    bot_name: "quill",
    bot_state: "working",
    takeover_active: true,
    takeover_by: "operator",
    takeover_at: "2026-12-21T10:00:00Z",
    active_thread_id: "thread-9",
    stream_url: "/api/bots/quill/screen/stream",
  });
});

test("absent fields are null, never invented", () => {
  assert.deepEqual(screen.normalizeBotScreenStatus({}), {
    bot_id: null,
    bot_name: null,
    bot_state: null,
    takeover_active: null,
    takeover_by: null,
    takeover_at: null,
    active_thread_id: null,
    stream_url: null,
  });
});

test("wrong types are null, not coerced", () => {
  const status = screen.normalizeBotScreenStatus({
    bot_state: 42,
    takeover_active: "true",
    takeover_by: { name: "operator" },
    stream_url: ["/stream"],
  });
  assert.equal(status.bot_state, null);
  assert.equal(status.takeover_active, null, "the string 'true' is not a reported boolean");
  assert.equal(status.takeover_by, null);
  assert.equal(status.stream_url, null);
});

test("takeover_active keeps a reported false distinct from an unreported null", () => {
  assert.equal(screen.normalizeBotScreenStatus({ takeover_active: false }).takeover_active, false);
  assert.equal(screen.normalizeBotScreenStatus({ takeover_active: true }).takeover_active, true);
  assert.equal(screen.normalizeBotScreenStatus({}).takeover_active, null);
});

test("a non-object answer is an empty report, not a crash", () => {
  for (const raw of [null, undefined, "nope", [1], 7]) {
    assert.equal(screen.normalizeBotScreenStatus(raw).takeover_active, null, String(raw));
  }
});
