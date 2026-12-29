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

// The host's PUT stores a non-object payload as `{ value: payload }`
// (put_preference in the unification route: only objects pass through
// verbatim), so a scalar or array written through this client came back
// wrapped and no longer matched what the caller stored.

test("a server-wrapped scalar round-trips", async () => {
  respond({ owner_id: "usr_1", namespace: "ui.page_size", payload: { value: 25 } });
  const result = await prefs.readServerPreference("ui.page_size");
  assert.deepEqual(result, { ok: true, value: 25 });
});

test("a server-wrapped array round-trips", async () => {
  respond({ owner_id: "usr_1", namespace: "ui.pinned", payload: { value: ["a", "b"] } });
  const result = await prefs.readServerPreference("ui.pinned");
  assert.deepEqual(result, { ok: true, value: ["a", "b"] });
});

test("a plain scalar body (no stored record) unwraps the same way", async () => {
  respond({ value: 25 });
  const result = await prefs.readServerPreference("ui.page_size");
  assert.deepEqual(result, { ok: true, value: 25 });
});

test("an object-valued `value` key is not the wrapper and stays intact", async () => {
  // The host never wraps objects, so `{ value: {...} }` is a real payload.
  respond({ owner_id: "usr_1", namespace: "ui.thing", payload: { value: { nested: 1 } } });
  const result = await prefs.readServerPreference("ui.thing");
  assert.deepEqual(result, { ok: true, value: { value: { nested: 1 } } });
});

test("a multi-key object is never unwrapped", async () => {
  respond({ owner_id: "usr_1", namespace: "ui.thing", payload: { value: 1, other: 2 } });
  const result = await prefs.readServerPreference("ui.thing");
  assert.deepEqual(result, { ok: true, value: { value: 1, other: 2 } });
});

test("a failed read is ok:false with the backend reason", async () => {
  setHttpHandler(async () => {
    throw new Error("backend 500");
  });
  const result = await prefs.readServerPreference("ui.shell_v2");
  assert.equal(result.ok, false);
  assert.equal(result.reason, "backend 500");
});

test("write failure reporting preserves rollback details and adds the shared reason", () => {
  const events = [];
  const previous = globalThis.window;
  globalThis.window = {
    dispatchEvent(event) {
      events.push(event);
      return true;
    },
  };
  try {
    prefs.reportPreferenceWriteFailure("phoenix:test-write-failed", new Error("write refused"), {
      attempted: "auto",
      previous: "off",
    });
    assert.equal(events.length, 1);
    assert.equal(events[0].type, "phoenix:test-write-failed");
    assert.deepEqual(events[0].detail, {
      attempted: "auto",
      previous: "off",
      reason: "write refused",
    });
  } finally {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  }
});
