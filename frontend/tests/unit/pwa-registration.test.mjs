// The PWA service worker is browser-only. The Tauri desktop webview injects
// __TAURI_INTERNALS__ before any app script runs; registering there would cache
// a bundled asset protocol with no real HTTP origin and let a stale worker pin
// old assets. `vite.config.ts` sets injectRegister: null, so src/main.tsx is the
// single registration path and this predicate is its only gate.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { shouldRegisterServiceWorker } = await import(moduleUrl("pwa"));

test("a browser host registers the service worker", () => {
  assert.equal(shouldRegisterServiceWorker({}), true);
  assert.equal(shouldRegisterServiceWorker(globalThis), true);
});

test("the Tauri desktop webview never registers the service worker", () => {
  assert.equal(shouldRegisterServiceWorker({ __TAURI_INTERNALS__: {} }), false);
  assert.equal(
    shouldRegisterServiceWorker({ __TAURI_INTERNALS__: { invoke: () => undefined } }),
    false,
  );
});
