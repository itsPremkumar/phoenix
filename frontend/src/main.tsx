import React, { lazy, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";

import App from "./App";
import { BrowserSessionGate } from "./components/BrowserSessionGate";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { installGlobalErrorCapture } from "./lib/debug-log";
import { installPerfReporting } from "./lib/perf";
import { phoenixFetch } from "./lib/phoenix/client";
import { shouldRegisterServiceWorker } from "./lib/pwa";
import "./styles/globals.css";
import "./components/lion-pet/lion-pet.css";

// Expose the client-side relay so api-client can apply contract transforms
// without a static import (which would break the Node test loader).
(globalThis as { __phoenixFetch__?: typeof phoenixFetch }).__phoenixFetch__ = phoenixFetch;

// Capture uncaught browser errors into the bounded, redacted debug log
// (idempotent; a no-op outside a browser). The panel itself only appears
// when the page is opened with `?debug`, so it is loaded on demand instead
// of shipping its UI to every visitor.
installGlobalErrorCapture(window);

// The PWA service worker is browser-only: the Tauri desktop webview injects
// __TAURI_INTERNALS__, has no real HTTP origin to cache, and a stale worker
// can pin old assets. vite.config.ts disables the injected registerSW.js, so
// this is the only registration path; the import is guarded as well so the
// desktop webview never loads the registration module.
if (shouldRegisterServiceWorker(globalThis)) {
  void import("virtual:pwa-register").then(({ registerSW }) => {
    registerSW({ immediate: true });
  });
}

const DebugPanel = lazy(() =>
  import("./components/DebugPanel").then((module) => ({ default: module.DebugPanel })),
);
const showDebugPanel =
  typeof window !== "undefined" && new URLSearchParams(window.location.search).has("debug");

const container = document.getElementById("root");
if (!container) throw new Error("Root container #root was not found");

createRoot(container).render(
  <React.StrictMode>
    <BrowserRouter>
      <ErrorBoundary>
        <BrowserSessionGate>
          <App />
        </BrowserSessionGate>
        {showDebugPanel ? (
          <Suspense fallback={null}>
            <DebugPanel />
          </Suspense>
        ) : null}
      </ErrorBoundary>
    </BrowserRouter>
  </React.StrictMode>,
);

// Field Web Vitals (INP with its input/processing/presentation breakdown) go
// into the bounded, redacted debug log once the app is mounted. Browser only:
// web-vitals binds to window/document observers, and main.tsx is the browser
// entry, so the guard mirrors the existing window checks above.
if (typeof window !== "undefined") {
  installPerfReporting();
}
