import { lazy, Suspense } from "react";
import { Navigate, Routes, Route, useParams, useSearchParams } from "react-router-dom";

import ChatView from "@/components/ChatView";
import { parseRunInspectorHash } from "@/lib/runs-inspector-picker";
import { isWorkspaceView, workspaceViewUrl } from "@/lib/workspace-view";

// The bot detail page is a distinct route; loading it only when `/bots/:name`
// is opened keeps its settings/editor tree out of the chat shell's chunk.
const BotDetailView = lazy(() =>
  import("@/components/bots/BotDetailView").then((module) => ({
    default: module.BotDetailView,
  })),
);

// The design-system catalog imports every primitive and pattern, so it is
// loaded only when the internal /design-system route is opened rather than
// riding along in the chat shell's chunk.
const DesignSystemView = lazy(() =>
  import("@/components/design-system/DesignSystemView").then((module) => ({
    default: module.DesignSystemView,
  })),
);

function Home() {
  const [searchParams] = useSearchParams();
  const candidate = searchParams.get("view");
  // The canonical permalink is a hash carrying both thread and run. Older
  // `?run=` links carry only the run; honour those too where possible.
  const linked =
    typeof window === "undefined" ? null : parseRunInspectorHash(window.location.hash);
  const runId = linked?.runId ?? searchParams.get("run");
  const threadId = linked?.threadId ?? searchParams.get("thread");
  const initialView = runId ? "run-inspector" : isWorkspaceView(candidate) ? candidate : "chat";
  return (
    <ChatView
      initialView={initialView}
      initialRunId={runId}
      initialThreadId={threadId}
    />
  );
}

function BotDetailRoute() {
  // React Router decodes the path segment before `useParams` hands it over, so
  // decoding again would throw on a handle containing a literal `%` and blank
  // the page. A blank handle names no bot: send it to the roster instead of
  // fanning out reads for "".
  const { name } = useParams();
  const handle = name ?? "";
  if (handle.trim() === "") {
    return <Navigate to={workspaceViewUrl("bots")} replace />;
  }
  return <BotDetailView name={handle} />;
}

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<Home />} />
      {/* `/bots/` (an empty handle) matches no `:name` route; without this
          redirect the whole document rendered blank. */}
      <Route path="/bots" element={<Navigate to={workspaceViewUrl("bots")} replace />} />
      <Route
        path="/bots/:name"
        element={
          <Suspense fallback={null}>
            <BotDetailRoute />
          </Suspense>
        }
      />
      <Route
        path="/design-system"
        element={
          <Suspense fallback={null}>
            <DesignSystemView />
          </Suspense>
        }
      />
      {/* No URL may ever render an empty document. */}
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}