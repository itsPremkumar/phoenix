import { useCallback, useEffect, useState } from "react";
import * as api from "../api";

/**
 * The learning graph.
 *
 * It shows what the agent has learned: the skills it created, the memories it wrote, and
 * the links between them. A node is only here because it carries a real learning signal —
 * a skill that shipped with the project is not something the agent learned.
 */
export function Learning() {
  const [graph, setGraph] = useState<api.LearningGraph | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const payload = await api.api<{ data: api.LearningGraph }>("/api/learning/graph");
      setGraph(payload.data);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  if (!graph) {
    return (
      <section className="panel">
        <h2>Learning graph</h2>
        {error ? <p className="banner error">{error}</p> : <p className="muted">Loading…</p>}
      </section>
    );
  }

  const stats = graph.stats ?? {};
  return (
    <>
      <section className="panel">
        <h2>Learning graph</h2>
        <div className="row">
          <span className="pill">{stats.nodes ?? 0} nodes</span>
          <span className="pill">{stats.edges ?? 0} edges</span>
          <span className="pill">{stats.linked_nodes ?? 0} linked</span>
          <span className="pill">{stats.agent_created ?? 0} agent-created</span>
          <span className="pill">{stats.categories ?? 0} categories</span>
        </div>
      </section>

      <section className="panel">
        <h2>Nodes</h2>
        {graph.nodes.length === 0 ? (
          <p className="muted">
            Nothing learned yet. The agent writes here once it has created a skill or a memory.
          </p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Kind</th>
                <th>Label</th>
                <th>Category</th>
                <th>Uses</th>
              </tr>
            </thead>
            <tbody>
              {graph.nodes.map((node) => (
                <tr key={node.id}>
                  <td>
                    <span className="pill">{node.kind}</span>
                  </td>
                  <td>{node.label}</td>
                  <td className="muted">{node.category}</td>
                  <td className="mono">{node.use_count}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>

      {graph.edges.length > 0 ? (
        <section className="panel">
          <h2>Links</h2>
          <table>
            <thead>
              <tr>
                <th>From</th>
                <th>To</th>
                <th>Relation</th>
                <th>Weight</th>
              </tr>
            </thead>
            <tbody>
              {graph.edges.map((edge, index) => (
                <tr key={`${edge.from}-${edge.to}-${index}`}>
                  <td className="mono">{edge.from}</td>
                  <td className="mono">{edge.to}</td>
                  <td>{edge.relation}</td>
                  <td className="mono">{edge.weight}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      ) : null}
    </>
  );
}
