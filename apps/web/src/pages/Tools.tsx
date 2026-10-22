import { useCallback, useEffect, useState } from "react";
import * as api from "../api";

export function Tools() {
  const [tools, setTools] = useState<api.Tool[]>([]);
  const [toolsets, setToolsets] = useState<api.Toolset[]>([]);
  const [visible, setVisible] = useState<string[]>([]);
  const [deferred, setDeferred] = useState<string[]>([]);
  const [mode, setMode] = useState("off");
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [catalogue, groups, view] = await Promise.all([
        api.api<{ data: api.Tool[] }>("/api/tools"),
        api.api<{ data: api.Toolset[] }>("/api/toolsets"),
        api.api<{
          visible: string[];
          deferred: string[];
          tool_search: string;
        }>("/api/tools/visible"),
      ]);
      setTools(catalogue.data ?? []);
      setToolsets(groups.data ?? []);
      setVisible(view.visible ?? []);
      setDeferred(view.deferred ?? []);
      setMode(view.tool_search ?? "off");
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <>
      <section className="panel">
        <h2>Toolsets</h2>
        {error ? <p className="banner error">{error}</p> : null}
        {toolsets.length === 0 ? (
          <p className="muted">No toolsets are defined.</p>
        ) : (
          <div className="row">
            {toolsets.map((group) => (
              <span
                key={group.name}
                className={group.enabled ? "pill ok" : "pill"}
                title={group.description ?? ""}
              >
                {group.name}
                {group.tools ? ` (${group.tools.length})` : ""}
              </span>
            ))}
          </div>
        )}
      </section>

      <section className="panel">
        <h2>Tool catalogue</h2>
        <p className="muted">
          {tools.length} registered · {visible.length} visible to the model · tool search{" "}
          <span className="mono">{mode}</span>
          {deferred.length > 0 ? ` · ${deferred.length} behind the bridge` : ""}
        </p>
        <table>
          <thead>
            <tr>
              <th>Tool</th>
              <th>Risk</th>
              <th>Description</th>
              <th>Visible</th>
            </tr>
          </thead>
          <tbody>
            {tools.map((tool) => (
              <tr key={tool.name}>
                <td className="mono">{tool.name}</td>
                <td>
                  <span className={tool.risk === "read_only" ? "pill" : "pill bad"}>{tool.risk}</span>
                </td>
                <td className="muted">{tool.description}</td>
                <td>{visible.includes(tool.name) ? "yes" : "behind the bridge"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </>
  );
}
