import { useCallback, useEffect, useMemo, useState } from "react";
import * as api from "./api";
import { Sessions } from "./pages/Sessions";
import { Chat } from "./pages/Chat";
import { Approvals } from "./pages/Approvals";
import { Skills } from "./pages/Skills";
import { Memory } from "./pages/Memory";
import { Jobs } from "./pages/Jobs";
import { Tools } from "./pages/Tools";
import { Learning } from "./pages/Learning";
import { Proactive } from "./pages/Proactive";
import { Login } from "./pages/Login";

type Page =
  | "sessions"
  | "chat"
  | "approvals"
  | "skills"
  | "memory"
  | "jobs"
  | "tools"
  | "learning"
  | "proactive";

const PAGES: Array<{ id: Page; label: string }> = [
  { id: "sessions", label: "Sessions" },
  { id: "chat", label: "Chat" },
  { id: "approvals", label: "Approvals" },
  { id: "skills", label: "Skills" },
  { id: "memory", label: "Memory" },
  { id: "jobs", label: "Jobs" },
  { id: "tools", label: "Tools" },
  { id: "learning", label: "Learning" },
  { id: "proactive", label: "Proactive" },
];

export function App() {
  const [page, setPage] = useState<Page>("sessions");
  const [threadId, setThreadId] = useState<string | null>(null);
  const [health, setHealth] = useState<string>("checking");
  const [error, setError] = useState<string | null>(null);
  const [needsToken, setNeedsToken] = useState(false);

  const refreshHealth = useCallback(async () => {
    try {
      const result = await api.api<api.Health>("/api/health");
      setHealth(typeof result.status === "string" ? result.status : "ok");
      setNeedsToken(false);
      setError(null);
    } catch (failure) {
      const status = failure instanceof api.ApiError ? failure.status : 0;
      if (status === 401 || status === 403) {
        setNeedsToken(true);
        setHealth("unauthenticated");
      } else {
        setHealth("unreachable");
        setError(failure instanceof Error ? failure.message : String(failure));
      }
    }
  }, []);

  useEffect(() => {
    void refreshHealth();
    const timer = window.setInterval(() => void refreshHealth(), 15_000);
    return () => window.clearInterval(timer);
  }, [refreshHealth]);

  const body = useMemo(() => {
    switch (page) {
      case "sessions":
        return (
          <Sessions
            selected={threadId}
            onOpen={(id) => {
              setThreadId(id);
              setPage("chat");
            }}
          />
        );
      case "chat":
        return <Chat threadId={threadId} onSelectThread={setThreadId} />;
      case "approvals":
        return <Approvals />;
      case "skills":
        return <Skills />;
      case "memory":
        return <Memory />;
      case "jobs":
        return <Jobs />;
      case "tools":
        return <Tools />;
      case "learning":
        return <Learning />;
      case "proactive":
        return <Proactive />;
    }
  }, [page, threadId]);

  if (needsToken) {
    return <Login onAuthenticated={() => void refreshHealth()} />;
  }

  return (
    <div className="app">
      <header className="app-header">
        <h1 className="app-title">Phoenix</h1>
        <nav className="app-nav">
          {PAGES.map((entry) => (
            <button
              key={entry.id}
              type="button"
              className={entry.id === page ? "nav-link active" : "nav-link"}
              onClick={() => setPage(entry.id)}
            >
              {entry.label}
            </button>
          ))}
        </nav>
        <div className={health === "ok" ? "health ok" : "health bad"}>
          {health}
          <button
            type="button"
            className="link-button"
            onClick={() => {
              api.setToken(null);
              void refreshHealth();
            }}
          >
            sign out
          </button>
        </div>
      </header>
      {error ? <div className="banner error">{error}</div> : null}
      <main className="app-body">{body}</main>
    </div>
  );
}
