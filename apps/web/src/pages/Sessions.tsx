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
