import { Routes, Route, useParams, useSearchParams } from "react-router-dom";

import ChatView from "@/components/ChatView";
import { BotDetailView } from "@/components/bots/BotDetailView";
import { parseRunInspectorHash } from "@/lib/runs-inspector-picker";
import { isWorkspaceView } from "@/lib/workspace-view";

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
  const { name } = useParams();
  return <BotDetailView name={decodeURIComponent(name ?? "")} />;
}

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<Home />} />
      <Route path="/bots/:name" element={<BotDetailRoute />} />
    </Routes>
  );
}