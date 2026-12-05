import React from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";

import App from "./App";
import ErrorBoundary from "./components/ErrorBoundary";
import { BrowserSessionGate } from "./components/BrowserSessionGate";
import { DebugPanel } from "./components/DebugPanel";
import { installDebugLog } from "./lib/debug-log";
import { phoenixFetch } from "./lib/phoenix/client";
import "./styles/globals.css";
import "./components/lion-pet/lion-pet.css";

// Expose the client-side relay so api-client can apply contract transforms
// without a static import (which would break the Node test loader).
(globalThis as { __phoenixFetch__?: typeof phoenixFetch }).__phoenixFetch__ = phoenixFetch;

// Capture uncaught browser errors into the bounded, redacted debug log
// (idempotent; a no-op outside a browser). The panel itself only appears
// when the page is opened with `?debug`.
installDebugLog();
const showDebugPanel =
  typeof window !== "undefined" && new URLSearchParams(window.location.search).has("debug");

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      retry: 1,
      refetchOnWindowFocus: false,
    },
  },
});

const container = document.getElementById("root");
if (!container) throw new Error("Root container #root was not found");

createRoot(container).render(
  <React.StrictMode>
    <QueryClientProvider client={queryClient}>
      <BrowserRouter>
        <ErrorBoundary>
          <BrowserSessionGate><App /></BrowserSessionGate>
          {showDebugPanel ? <DebugPanel /> : null}
        </ErrorBoundary>
      </BrowserRouter>
    </QueryClientProvider>
  </React.StrictMode>,
);
