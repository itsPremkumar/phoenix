import { useCallback, useEffect, useMemo, useState } from "react";
import * as api from "../api";

/**
 * The approvals panel.
 *
 * A parked run is waiting for exactly one thing: a decision. The decision is recorded first
 * (with the operator's note, which is also the answer to a `clarify` question), and then the
 * run is resumed. Doing the two steps here keeps the table truthful: a decision that could
 * not be recorded never resumes anything.
 */
export function Approvals() {
  const [approvals, setApprovals] = useState<api.Approval[]>([]);
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [sessionScope, setSessionScope] = useState<Record<string, boolean>>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const payload = await api.api<{ data: api.Approval[] }>("/api/approvals");
      setApprovals(payload.data ?? []);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 10_000);
    return () => window.clearInterval(timer);
  }, [load]);

  const decide = useCallback(
    async (approval: api.Approval, allow: boolean) => {
      setBusy(approval.id);
      try {
        await api.api(`/api/approvals/${approval.id}/decision`, {
          method: "POST",
          json: {
            allow,
            note: notes[approval.id]?.trim() || null,
            scope: sessionScope[approval.id] ? "session" : "once",
          },
        });
        // Only an allowed call has anything to resume. A denial is terminal for that call:
        // the run records the refusal and continues or stops on its own.
        if (allow) {
          await api.api(`/api/approvals/${approval.id}/resume`, { method: "POST" });
        }
        setNotes((current) => {
          const next = { ...current };
          delete next[approval.id];
          return next;
        });
        await load();
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
        await load();
      } finally {
        setBusy(null);
      }
    },
    [load, notes, sessionScope],
  );

  const pending = useMemo(
    () => approvals.filter((approval) => approval.state === "pending"),
    [approvals],
  );

  return (
    <>
      <section className="panel">
        <div className="row" style={{ justifyContent: "space-between" }}>
          <h2>Pending approvals</h2>
          <button type="button" onClick={() => void load()} disabled={busy !== null}>
            Refresh
          </button>
        </div>
        <p className="muted">
          A decision is applied to this call only, unless “remember for this session” is
          checked. The note is passed to the run and becomes the answer to a clarification
          question.
        </p>
        {error ? <p className="banner error">{error}</p> : null}
        {pending.length === 0 ? (
          <p className="muted">No call is waiting for a decision.</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Tool</th>
                <th>Why</th>
                <th>Note / answer</th>
                <th>Decision</th>
              </tr>
            </thead>
            <tbody>
              {pending.map((approval) => (
                <tr key={approval.id}>
                  <td>
                    <strong>{approval.tool}</strong>
                    <div className="muted mono">{approval.run_id}</div>
                    {approval.risk ? (
                      <div className="muted">
                        risk: <span className="mono">{approval.risk}</span>
                      </div>
                    ) : null}
                  </td>
                  <td style={{ maxWidth: 360 }}>{approval.reason}</td>
                  <td style={{ minWidth: 240 }}>
                    <textarea
                      value={notes[approval.id] ?? ""}
                      placeholder="Optional note, or the answer to a question"
                      onChange={(event) =>
                        setNotes((current) => ({
                          ...current,
                          [approval.id]: event.target.value,
                        }))
                      }
                      style={{ width: "100%", minHeight: 56 }}
                    />
                    <label className="muted" style={{ display: "block", marginTop: 4 }}>
                      <input
                        type="checkbox"
                        checked={sessionScope[approval.id] ?? false}
                        onChange={(event) =>
                          setSessionScope((current) => ({
                            ...current,
                            [approval.id]: event.target.checked,
                          }))
                        }
                      />{" "}
                      remember for this session
                    </label>
                  </td>
                  <td>
                    <div className="row">
                      <button
                        type="button"
                        className="primary"
                        disabled={busy !== null}
                        onClick={() => void decide(approval, true)}
                      >
                        Allow
                      </button>
                      <button
                        type="button"
                        disabled={busy !== null}
                        onClick={() => void decide(approval, false)}
                      >
                        Deny
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}
