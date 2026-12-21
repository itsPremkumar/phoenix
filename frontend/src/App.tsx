import { lazy, Suspense } from "react";
import { Navigate, Routes, Route, useParams, useSearchParams } from "react-router-dom";

import { parseRunInspectorHash } from "@/lib/runs-inspector-picker";
import { isWorkspaceView, projectViewUrl, workspaceViewUrl } from "@/lib/workspace-view";

// The chat shell is the largest part of the app (sidebar, composer, inspector
// and their static helper modules). Loading it lazily means the sign-in and
// session-check screens painted by BrowserSessionGate do not download it: the
// chunk is fetched only after the backend confirms this browser is signed in
// and the home route renders.
const ChatView = lazy(() => import("@/components/ChatView"));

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

/**
 * The chat shell's Suspense fallback.
 *
 * It mirrors the app background and type scale so the switch from the boot
 * splash to React does not flash white while the chat chunk is fetched.
 */
function ChatShellFallback() {
  return (
    <div
      role="status"
      className="flex min-h-screen items-center justify-center bg-background text-sm text-muted-foreground"
    >
      Loading workspace&hellip;
    </div>
  );
}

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
    <Suspense fallback={<ChatShellFallback />}>
      <ChatView
        initialView={initialView}
        initialRunId={runId}
        initialThreadId={threadId}
      />
    </Suspense>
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

/**
 * `/projects/:projectId` is an alias for the project page.
 *
 * Projects are a workspace view (`?view=projects&project=<id>`), not a route
 * of their own, so the path form redirects to the canonical URL rather than
 * mounting a second project implementation. A blank id is not a project and
 * lands on the list.
 */
function ProjectPageAliasRoute() {
  const { projectId } = useParams();
  const id = projectId ?? "";
  if (id.trim() === "") {
    return <Navigate to={workspaceViewUrl("projects")} replace />;
  }
  return <Navigate to={projectViewUrl(id)} replace />;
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
      <Route path="/projects" element={<Navigate to={workspaceViewUrl("projects")} replace />} />
      <Route path="/projects/:projectId" element={<ProjectPageAliasRoute />} />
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