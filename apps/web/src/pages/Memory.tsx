import { useCallback, useEffect, useState } from "react";
import * as api from "../api";

export function Memory() {
  const [records, setRecords] = useState<api.Memory[]>([]);
  const [query, setQuery] = useState("");
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const suffix = query.trim() ? `?q=${encodeURIComponent(query)}` : "";
      const payload = await api.api<{
        data: Array<api.Memory | { item: api.Memory; relevance: number }>;
      }>(`/api/memory${suffix}`);
      setRecords((payload.data ?? []).map((entry) => ("item" in entry ? entry.item : entry)));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [query]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <section className="panel">
      <h2>Memory</h2>
      <div className="row">
        <input
          value={query}
          placeholder="Search memories"
          onChange={(event) => setQuery(event.target.value)}
          style={{ flex: 1, minWidth: 240 }}
        />
        <button type="button" className="secondary" onClick={() => void load()}>
          Search
        </button>
      </div>
      {error ? <p className="banner error">{error}</p> : null}
      {records.length === 0 ? (
        <p className="muted">No memories yet.</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th>Kind</th>
              <th>Content</th>
              <th>Confidence</th>
              <th>Created</th>
            </tr>
          </thead>
          <tbody>
            {records.map((record) => (
              <tr key={record.id}>
                <td>
                  <span className="pill">{record.kind}</span>{" "}
                  <span className="muted">{record.scope}</span>
                </td>
                <td>{record.content}</td>
                <td className="mono">{record.confidence.toFixed(2)}</td>
                <td className="muted mono">{record.created_at}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
