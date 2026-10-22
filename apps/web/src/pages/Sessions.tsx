import { useCallback, useEffect, useState } from "react";
import * as api from "../api";

interface SessionsProps {
  selected: string | null;
  onOpen: (threadId: string) => void;
}

export function Sessions({ selected, onOpen }: SessionsProps) {
  const [threads, setThreads] = useState<api.Thread[]>([]);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<api.SearchResults | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [windows, setWindows] = useState<api.ContextWindow[]>([]);
  const [openWindow, setOpenWindow] = useState<api.ContextWindow | null>(null);
  const [windowMessages, setWindowMessages] = useState<api.ContextWindowMessage[]>([]);

  const load = useCallback(async () => {
    try {
      const payload = await api.api<{ data: api.Thread[] }>("/api/threads?limit=100");
      setThreads(payload.data ?? []);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  // The archived context windows of the selected session. They are the windows the
  // conversation has been through, kept whole, so a long task can be read back.
  useEffect(() => {
    setOpenWindow(null);
    setWindowMessages([]);
    let cancelled = false;
    if (selected) {
      void (async () => {
        try {
          const payload = await api.api<{ data: api.ContextWindow[] }>(
            `/api/threads/${selected}/context-windows`,
          );
          if (!cancelled) {
            setWindows(payload.data ?? []);
          }
        } catch {
          if (!cancelled) {
            setWindows([]);
          }
        }
      })();
    } else {
      setWindows([]);
    }
    return () => {
      cancelled = true;
    };
  }, [selected]);

  const readWindow = useCallback(
    async (window: api.ContextWindow) => {
      if (!selected) {
        return;
      }
      setBusy(true);
      try {
        const payload = await api.api<{ data: api.ContextWindowMessage[] }>(
          `/api/threads/${selected}/context-windows/${window.seq}`,
        );
        setOpenWindow(window);
        setWindowMessages(payload.data ?? []);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setBusy(false);
      }
    },
    [selected],
  );

  const search = useCallback(async () => {
    if (!query.trim()) {
      setResults(null);
      return;
    }
    setBusy(true);
    try {
      const payload = await api.api<{ data: api.SearchResults }>(
        `/api/sessions/search?query=${encodeURIComponent(query)}`,
      );
      setResults(payload.data);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, [query]);

  return (
    <>
      <section className="panel">
        <h2>Search past conversations</h2>
        <div className="row">
          <input
            value={query}
            placeholder="What did I ask about the release process?"
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                void search();
              }
            }}
            style={{ flex: 1, minWidth: 240 }}
          />
          <button type="button" className="primary" onClick={() => void search()} disabled={busy}>
            {busy ? "Searching…" : "Search"}
          </button>
          {results ? (
            <button type="button" className="secondary" onClick={() => setResults(null)}>
              Clear
            </button>
          ) : null}
        </div>
        {results ? (
          <p className="muted" style={{ marginBottom: 0 }}>
            {results.hits.length} message{results.hits.length === 1 ? "" : "s"} across{" "}
            {results.sessions.length} session{results.sessions.length === 1 ? "" : "s"} · searched{" "}
            {results.scanned} rows with {results.strategy}
          </p>
        ) : null}
      </section>

      {results ? (
        <section className="panel">
          <h2>Matches</h2>
          {results.hits.length === 0 ? (
            <p className="muted">Nothing matched.</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>When</th>
                  <th>Role</th>
                  <th>Message</th>
                </tr>
              </thead>
              <tbody>
                {results.hits.map((hit) => (
                  <tr
                    key={hit.message_id}
                    className="clickable"
                    onClick={() => onOpen(hit.thread_id)}
                  >
                    <td className="mono muted">{hit.created_at}</td>
                    <td>{hit.role}</td>
                    <td>
                      {hit.content.slice(0, 400)}
                      {hit.truncated ? " …" : ""}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </section>
      ) : null}

      <section className="panel">
        <h2>Context windows</h2>
        <p className="muted" style={{ marginTop: 0 }}>
          {selected
            ? "The windows this conversation has been through, kept whole. Open one to read it back."
            : "Select a session to see the context windows it has been through."}
        </p>
        {selected && windows.length === 0 ? (
          <p className="muted">No context windows have been archived for this session yet.</p>
        ) : null}
        {windows.length > 0 ? (
          <table>
            <thead>
              <tr>
                <th>Window</th>
                <th>Request</th>
                <th>Messages</th>
                <th>Archived</th>
              </tr>
            </thead>
            <tbody>
              {windows.map((window) => (
                <tr
                  key={window.id}
                  className="clickable"
                  onClick={() => void readWindow(window)}
                  style={
                    openWindow?.id === window.id
                      ? { background: "var(--bg)", fontWeight: 600 }
                      : undefined
                  }
                >
                  <td className="mono">#{window.seq}</td>
                  <td>{window.prompt || "—"}</td>
                  <td className="muted mono">
                    {window.message_count}
                    {window.truncated
                      ? ` of ${window.original_message_count}`
                      : ""}
                  </td>
                  <td className="muted mono">{window.created_at}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : null}
      </section>

      {openWindow ? (
        <section className="panel">
          <h2>Window #{openWindow.seq}</h2>
          <div className="row">
            <button type="button" className="secondary" onClick={() => setOpenWindow(null)}>
              Close
            </button>
            <span className="muted">
              {openWindow.message_count} message(s) · {openWindow.reason}
              {openWindow.truncated
                ? ` · stored in part: ${openWindow.message_count} of ${openWindow.original_message_count} kept`
                : ""}
            </span>
          </div>
          {openWindow.summary ? (
            <p className="muted">{openWindow.summary}</p>
          ) : null}
          {busy ? <p className="muted">Reading…</p> : null}
          {!busy && windowMessages.length === 0 ? (
            <p className="muted">This window holds no messages.</p>
          ) : null}
          {windowMessages.map((message) => (
            <div key={message.position} className="row" style={{ alignItems: "flex-start" }}>
              <span className="mono muted" style={{ minWidth: 92 }}>
                {message.role}
                {message.name ? `:${message.name}` : ""}
              </span>
              <span style={{ whiteSpace: "pre-wrap" }}>{message.content}</span>
            </div>
          ))}
        </section>
      ) : null}

      <section className="panel">
        <h2>Recent sessions</h2>
        {error ? <p className="banner error">{error}</p> : null}
        {threads.length === 0 ? (
          <p className="muted">No sessions yet.</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Session</th>
                <th>Workspace</th>
                <th>Updated</th>
              </tr>
            </thead>
            <tbody>
              {threads.map((thread) => (
                <tr
                  key={thread.id}
                  className="clickable"
                  onClick={() => onOpen(thread.id)}
                  style={
                    thread.id === selected
                      ? { background: "var(--bg)", fontWeight: 600 }
                      : undefined
                  }
                >
                  <td>{thread.title || thread.id}</td>
                  <td className="muted mono">{thread.workspace || "—"}</td>
                  <td className="muted mono">{thread.updated_at}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}
