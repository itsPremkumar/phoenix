/**
 * Marker Tauri 2 injects into the desktop webview's global object before any
 * application script runs (`window.__TAURI_INTERNALS__`).
 */
const TAURI_INTERNALS_KEY = "__TAURI_INTERNALS__";

/**
 * Whether this host should register the PWA service worker.
 *
 * Accepts any object so the caller can pass `globalThis` and the test needs no
 * DOM. The Tauri desktop webview serves the UI from the bundled asset
 * protocol: there is no real HTTP origin to cache, and a stale worker can pin
 * old assets, so registration is browser-only.
 */
export function shouldRegisterServiceWorker(host: object): boolean {
  // Read the marker dynamically: it is not part of the global type surface,
  // and a cast would only restate what this lookup already checks.
  return Reflect.get(host, TAURI_INTERNALS_KEY) === undefined;
}
