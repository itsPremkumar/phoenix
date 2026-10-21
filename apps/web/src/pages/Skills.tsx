import { useCallback, useEffect, useState } from "react";
import * as api from "../api";

export function Skills() {
  const [skills, setSkills] = useState<api.Skill[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const payload = await api.api<{ data: api.Skill[] }>("/api/skills");
      setSkills(payload.data ?? []);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const act = useCallback(
    async (path: string, method: string) => {
      setBusy(true);
      try {
        await api.api(path, { method });
        await load();
        setError(null);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setBusy(false);
      }
    },
    [load],
  );

  return (
    <section className="panel">
      <h2>Skill library</h2>
      {error ? <p className="banner error">{error}</p> : null}
      {skills.length === 0 ? (
        <p className="muted">No skills yet.</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th>Name</th>
              <th>Description</th>
              <th>Uses</th>
              <th>State</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {skills.map((skill) => (
              <tr key={skill.name}>
                <td className="mono">{skill.name}</td>
                <td>{skill.description}</td>
                <td>{skill.use_count}</td>
                <td>
                  {skill.pinned ? <span className="pill ok">pinned</span> : null}{" "}
                  {skill.agent_created ? (
                    <span className="pill">agent-managed</span>
                  ) : (
                    <span className="pill">external</span>
                  )}
                </td>
                <td>
                  <div className="row">
                    <button
                      type="button"
                      className="secondary"
                      disabled={busy || !skill.agent_created}
                      onClick={() =>
                        void act(
                          `/api/skills/${encodeURIComponent(skill.name)}/pin`,
                          skill.pinned ? "DELETE" : "PUT",
                        )
                      }
                    >
                      {skill.pinned ? "Unpin" : "Pin"}
                    </button>
                    <button
                      type="button"
                      className="secondary"
                      disabled={busy || !skill.agent_created || skill.pinned}
                      onClick={() =>
                        void act(
                          `/api/skills/${encodeURIComponent(skill.name)}/archive`,
                          "POST",
                        )
                      }
                    >
                      Archive
                    </button>
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
