import { useCallback, useEffect, useState } from "react";
import * as api from "../api";

export function Jobs() {
  const [jobs, setJobs] = useState<api.Job[]>([]);
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [schedule, setSchedule] = useState("every 2h");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const payload = await api.api<{ data: api.Job[] }>("/api/scheduled-jobs");
      setJobs(payload.data ?? []);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const create = useCallback(async () => {
    setBusy(true);
    try {
      await api.api("/api/scheduled-jobs", {
        method: "POST",
        json: { name, prompt, schedule },
      });
      setName("");
      setPrompt("");
      await load();
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, [name, prompt, schedule, load]);

  return (
    <>
      <section className="panel">
        <h2>New scheduled job</h2>
        <div className="row">
          <input
            value={name}
            placeholder="Name"
            onChange={(event) => setName(event.target.value)}
            style={{ minWidth: 200 }}
          />
          <input
            value={schedule}
            placeholder="every 2h | 0 9 * * * | 2026-06-01T09:00:00Z"
            onChange={(event) => setSchedule(event.target.value)}
            style={{ minWidth: 280 }}
          />
        </div>
        <div style={{ marginTop: 8 }}>
          <textarea
            value={prompt}
            placeholder="What should the job do when it fires?"
            onChange={(event) => setPrompt(event.target.value)}
            style={{ width: "100%", minHeight: 70 }}
          />
        </div>
        <div className="row" style={{ marginTop: 8 }}>
          <button
            type="button"
            className="primary"
            onClick={() => void create()}
            disabled={busy || !prompt.trim() || !schedule.trim()}
          >
            Schedule
          </button>
          <span className="muted">
            A job fires at most once per occurrence, even across a restart.
          </span>
        </div>
        {error ? <p className="banner error">{error}</p> : null}
      </section>

      <section className="panel">
        <h2>Scheduled jobs</h2>
        {jobs.length === 0 ? (
          <p className="muted">No scheduled jobs.</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Name</th>
                <th>Schedule</th>
                <th>Next</th>
                <th>Last</th>
                <th>State</th>
              </tr>
            </thead>
            <tbody>
              {jobs.map((job) => (
                <tr key={job.id}>
                  <td>
                    {job.name}
                    <div className="muted mono">{job.id}</div>
                  </td>
                  <td className="mono">{job.schedule}</td>
                  <td className="mono muted">{job.next_run_at}</td>
                  <td className="mono muted">
                    {job.last_run_at ? `${job.last_run_at} (${job.last_status ?? "?"})` : "—"}
                  </td>
                  <td>
                    <span className={job.state === "active" ? "pill ok" : "pill"}>{job.state}</span>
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
