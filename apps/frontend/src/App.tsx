import { Routes, Route, useParams, useSearchParams } from "react-router-dom";

import ChatView from "@/components/ChatView";
import { BotDetailView } from "@/components/bots/BotDetailView";
import { isWorkspaceView } from "@/lib/workspace-view";

function Home() {
  const [searchParams] = useSearchParams();
  const candidate = searchParams.get("view");
  const initialView = isWorkspaceView(candidate) ? candidate : "chat";
  return <ChatView initialView={initialView} />;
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