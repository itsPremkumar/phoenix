// composer-mode-persistence.test.mjs - the execution mode survives a reload.
//
// The mode is stored as the server preference `composer.delegation` (the same
// SurrealDB-backed helper `composer.model` uses). The storage adapter is
// asynchronous underneath a synchronous `Storage` shape, which is exactly how
// the preference used to be destroyed: first paint read `null`, the write
// effect stored the default over it before the answer arrived. These tests pin
// the mapping (mode -> preference payload -> mode) and the restore ordering.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";

let instance = 0;

/**
 * `defaultStorage()` returns the browser-backed adapter only when a `window`
 * exists. These tests exercise that adapter's behaviour, so they provide the
 * one global it checks and put it back afterwards.
 */
function withWindow() {
  const had = "window" in globalThis;
  const previous = globalThis.window;
  globalThis.window = {};
  return () => {
    if (had) globalThis.window = previous;
    else delete globalThis.window;
  };
}

/**
 * A fresh `delegation-preference` instance wired to a recording preference
 * stub. Each call gets a unique stub source, so the module cache cannot carry
 * the previous test's cached mode into this one.
 */
async function loadPrefs(readResult = { ok: true, value: null }) {
  instance += 1;
  const stubSource = `
export const reads = [];
export const writes = [];
let readResult = ${JSON.stringify(readResult)};
export function setReadResult(next) { readResult = next; }
export async function readServerPreference(namespace) {
  reads.push(namespace);
  return readResult;
}
export async function writeServerPreference(namespace, payload) {
  writes.push([namespace, payload]);
}
export function dispatchPreferenceEvent(eventName, detail) {
  if (typeof window !== "undefined") window.dispatchEvent(new CustomEvent(eventName, { detail }));
}
export function preferenceWriteFailureReason(error) {
  if (error instanceof Error && error.message) return error.message;
  return String(error) || "the Gateway refused the write";
}
// instance ${instance}: one fresh module instance per test
`;
  const stub = stubUrl(stubSource);
  const prefs = await import(stub);
  const pref = await import(
    moduleUrl("delegation-preference", { stubs: { "./preferences": stub } })
  );
  return { pref, prefs };
}

test("hydration restores the stored mode from the server preference", async () => {
  const { pref, prefs } = await loadPrefs({ ok: true, value: { mode: "auto" } });
  assert.equal(await pref.hydrateDelegationMode(), "auto");
  assert.deepEqual(prefs.reads, ["composer.delegation"]);
  const restore = withWindow();
  try {
    assert.equal(
      pref.readStoredDelegationMode(pref.defaultStorage()),
      "auto",
      "the hydrated value is what the storage adapter answers afterwards",
    );
  } finally {
    restore();
  }
});

test("a synchronous read before hydration answers nothing - the read must land first", async () => {
  const { pref, prefs } = await loadPrefs({ ok: true, value: { mode: "category:quick" } });
  const restore = withWindow();
  try {
    const storage = pref.defaultStorage();
    // This is the old first-paint answer: not "no preference", just "not yet".
    assert.equal(storage.getItem(pref.DELEGATION_MODE_STORAGE_KEY), null);
    assert.equal(await pref.hydrateDelegationMode(), "category:quick");
    assert.equal(pref.readStoredDelegationMode(storage), "category:quick");
    assert.equal(prefs.writes.length, 0, "reading a preference never writes one");
  } finally {
    restore();
  }
});

test("a failed read keeps the current mode instead of treating it as unset", async () => {
  const { pref, prefs } = await loadPrefs({ ok: true, value: { mode: "auto" } });
  assert.equal(await pref.hydrateDelegationMode(), "auto");
  prefs.setReadResult({ ok: false, reason: "backend down" });
  assert.equal(
    await pref.hydrateDelegationMode(),
    "auto",
    "a backend 500 is not proof that the operator never chose a mode",
  );
});

test("writes map to composer.delegation, and the default clears the record", async () => {
  const { pref, prefs } = await loadPrefs();
  const restore = withWindow();
  try {
    const storage = pref.defaultStorage();
    assert.equal(pref.storeDelegationMode(storage, "category:quick"), true);
    assert.deepEqual(prefs.writes.at(-1), [
      "composer.delegation",
      { mode: "category:quick" },
    ]);
    // The default is stored as an explicit null so "never chosen" stays
    // distinguishable from "chose off".
    assert.equal(pref.storeDelegationMode(storage, "off"), true);
    assert.deepEqual(prefs.writes.at(-1), ["composer.delegation", { mode: null }]);
  } finally {
    restore();
  }
});

test("a stored mode the catalog no longer offers is discarded", async () => {
  const { pref } = await loadPrefs();
  assert.deepEqual(pref.reconcileDelegationMode("type:removed", ["off", "auto"]), {
    mode: "off",
    restored: false,
  });
  // An empty catalog cannot verify anything, so it must not discard.
  assert.deepEqual(pref.reconcileDelegationMode("type:maybe", []), {
    mode: "type:maybe",
    restored: true,
  });
});

// ── the wiring claims ──────────────────────────────────────────────────────

const composer = readFileSync(
  new URL("../../src/components/Composer.tsx", import.meta.url),
  "utf8",
);

test("the restore waits for the server read before marking the mode ready", () => {
  const hydrateAt = composer.indexOf("hydrateDelegationMode()");
  const readyAt = composer.indexOf("delegationModeReady.current = true;");
  assert.ok(hydrateAt >= 0, "Composer hydrates the server-backed preference");
  assert.ok(readyAt > hydrateAt, "ready is set only after the read resolves");
  // The write effect is gated on that same flag, so it cannot store the
  // default over a stored value during the read.
  const gatedWrites = composer.match(/if \(!delegationModeReady\.current\) return;/g) ?? [];
  assert.ok(gatedWrites.length >= 2, `both validate and write effects are gated, found ${gatedWrites.length}`);
});

test("a restore never clobbers a mode the operator chose during the read", () => {
  assert.match(composer, /current === DEFAULT_DELEGATION_MODE/);
  // ...and that in-flight choice is persisted instead of being dropped.
  assert.match(composer, /current !== DEFAULT_DELEGATION_MODE && current !== stored/);
});

test("the restored mode is validated against the backend's own settings", () => {
  assert.match(composer, /availableChatModes\(modeSettings\)/);
  assert.match(composer, /backendModeValues\.has\(value\)/);
  // The server's report wins over the static catalog: a mode family it marks
  // absent is not restorable even when this build still declares the row.
  assert.match(composer, /reconcileDelegationMode\(delegationMode, available\)/);
});
