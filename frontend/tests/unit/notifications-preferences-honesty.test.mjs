// notifications-preferences-honesty.test.mjs — a preference switch is only
// "on" when the server actually stored that row.
//
// GET /notifications/preferences answers one row per stored kind
// ({data: [{kind, enabled, channel}]}). The client used to read an absent row
// as `enabled !== false`, i.e. as ON, so the bell's "Notification sound"
// checkbox rendered checked although no sound preference existed. Absence is
// unknown, and the read now carries that fact beside the value.
//
// Pure Node test: the real notifications.ts runs behind a controllable
// `@/lib/http` stub; no server, no browser.

import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const notifications = await import(
  moduleUrl("notifications", {
    stubs: {
      "@/lib/http": httpUrl,
      "./notifications-model": moduleUrl("notifications-model"),
    },
  })
);
const { setHttpHandler } = await import(httpUrl);

test("a missing sound preference row is unknown, not checked on", async () => {
  setHttpHandler(() => ({ data: [{ kind: "all", enabled: true }] }));
  const prefs = await notifications.fetchNotificationPreferences();
  assert.equal(prefs.enabled_reported, true);
  assert.equal(
    prefs.sound_reported,
    false,
    "no sound row was stored, so the switch was never read",
  );
});

test("a missing global row is unknown too, while a stored sound row keeps its value", async () => {
  setHttpHandler(() => ({ data: [{ kind: "sound", enabled: false }] }));
  const prefs = await notifications.fetchNotificationPreferences();
  assert.equal(prefs.enabled_reported, false);
  assert.equal(prefs.sound_reported, true);
  assert.equal(prefs.sound_enabled, false);
});

test("stored rows keep their values and the per-kind map", async () => {
  setHttpHandler(() => ({
    data: [
      { kind: "all", enabled: true },
      { kind: "sound", enabled: false },
      { kind: "message", enabled: false },
    ],
  }));
  const prefs = await notifications.fetchNotificationPreferences();
  assert.equal(prefs.enabled, true);
  assert.equal(prefs.sound_enabled, false);
  assert.equal(prefs.types.message, false);
});
