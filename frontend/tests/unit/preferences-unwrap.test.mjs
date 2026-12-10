import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const prefs = await import(moduleUrl("preferences", { stubs: { "./http": httpUrl } }));
const { setHttpHandler } = await import(httpUrl);

/** Serve one successful envelope as the GET body. */
function respond(data) {
  setHttpHandler(async () => ({ ok: true, data }));
}

test("a stored record envelope yields its payload", async () => {
  respond({ owner_id: "usr_1", namespace: "ui.shell_v2", payload: { enabled: true } });
  const result = await prefs.readServerPreference("ui.shell_v2");
  assert.deepEqual(result, { ok: true, value: { enabled: true } });
});

test("a plain payload is unchanged", async () => {
  respond({ enabled: true });
  const result = await prefs.readServerPreference("ui.shell_v2");
  assert.deepEqual(result, { ok: true, value: { enabled: true } });
});

test("an object with payload but no record identity is not unwrapped", async () => {
  // The guard must match the whole envelope, not just a `payload` key.
  respond({ payload: { enabled: true } });
  const result = await prefs.readServerPreference("ui.shell_v2");
  assert.deepEqual(result, { ok: true, value: { payload: { enabled: true } } });
});

test("an unset preference stays null", async () => {
  respond(undefined);
  const result = await prefs.readServerPreference("ui.shell_v2");
  assert.deepEqual(result, { ok: true, value: null });
});

test("a failed read is ok:false with the backend reason", async () => {
  setHttpHandler(async () => {
    throw new Error("backend 500");
  });
  const result = await prefs.readServerPreference("ui.shell_v2");
  assert.equal(result.ok, false);
  assert.equal(result.reason, "backend 500");
});
