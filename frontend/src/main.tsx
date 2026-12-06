import React, { lazy, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";

import App from "./App";
import ErrorBoundary from "./components/ErrorBoundary";
import { BrowserSessionGate } from "./components/BrowserSessionGate";
import { installDebugLog } from "./lib/debug-log";
import { phoenixFetch } from "./lib/phoenix/client";
import "./styles/globals.css";
import "./components/lion-pet/lion-pet.css";

// Expose the client-side relay so api-client can apply contract transforms
// without a static import (which would break the Node test loader).
(globalThis as { __phoenixFetch__?: typeof phoenixFetch }).__phoenixFetch__ = phoenixFetch;

// Capture uncaught browser errors into the bounded, redacted debug log
// (idempotent; a no-op outside a browser). The panel itself only appears
// when the page is opened with `?debug`, so it is loaded on demand instead
// of shipping its UI to every visitor.
installDebugLog();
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
        <BrowserSessionGate><App /></BrowserSessionGate>
        {showDebugPanel ? (
          <Suspense fallback={null}>
            <DebugPanel />
          </Suspense>
        ) : null}
      </ErrorBoundary>
    </BrowserRouter>
  </React.StrictMode>,
);
