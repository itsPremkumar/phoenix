import { useCallback, useEffect, useState } from "react";
import * as api from "../api";

type CandidateStatus = "all" | api.ProactiveCandidate["status"];
type GoalTaskPreview = { id: string; title: string; role: string | null; state: string; priority: number; acceptance: string | null };

export function Proactive() {
  const [items, setItems] = useState<api.ProactiveCandidate[]>([]);
  const [status, setStatus] = useState<CandidateStatus>("proposed");
  const [title, setTitle] = useState("");
  const [summary, setSummary] = useState("");
  const [dedupKey, setDedupKey] = useState("");
  const [source, setSource] = useState("operator");
  const [evidence, setEvidence] = useState('[{"kind":"operator_note","text":""}]');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [events, setEvents] = useState<Record<string, api.ProactiveCandidateEvent[]>>({});
  const [goalEvents, setGoalEvents] = useState<Record<string, api.ProactiveGoalEvent[]>>({});
  const [outcomes, setOutcomes] = useState<Record<string, api.ProactiveOutcome[]>>({});
  const [signals, setSignals] = useState<api.ProactiveSignalReceipt[]>([]);
  const [signalEvents, setSignalEvents] = useState<Record<string, api.ProactiveSignalEvent[]>>({});
  const [notificationPreferences, setNotificationPreferences] = useState<api.ProactiveNotificationPreferences | null>(null);
  const [notificationReceipts, setNotificationReceipts] = useState<api.ProactiveNotificationReceipt[]>([]);
  const [planDigests, setPlanDigests] = useState<Record<string, string>>({});
  const [planBudgets, setPlanBudgets] = useState<Record<string, api.ProactiveExecutionBudget>>({});
  const [approvedPlans, setApprovedPlans] = useState<Record<string, boolean>>({});
  const [planPreviews, setPlanPreviews] = useState<Record<string, { tasks: GoalTaskPreview[]; workflow: unknown }>>({});
  const [metrics, setMetrics] = useState<api.ProactiveMetrics | null>(null);
  const [refreshedAt, setRefreshedAt] = useState<string | null>(null);
  const [resourceErrors, setResourceErrors] = useState<Record<string, string>>({});

  const load = useCallback(async () => {
    const errorMessage = (failure: unknown) => failure instanceof Error ? failure.message : String(failure);
    const refresh = async <T,>(key: string, request: Promise<T>, onSuccess: (value: T | null) => void) => {
      try {
        onSuccess(await request);
        setResourceErrors((previous) => { const next = { ...previous }; delete next[key]; return next; });
      } catch (failure) {
        onSuccess(null);
        setResourceErrors((previous) => ({ ...previous, [key]: errorMessage(failure) }));
      }
    };
    await Promise.all([
      refresh("agenda", api.api<{ data: api.ProactiveCandidate[] }>(`/api/proactive/candidates?status=${status}&limit=100`), (value) => setItems(value?.data ?? [])),
      refresh("metrics", api.api<{ metrics: api.ProactiveMetrics }>("/api/proactive/metrics"), (value) => setMetrics(value?.metrics ?? null)),
      refresh("signals", api.api<{ data: api.ProactiveSignalReceipt[] }>("/api/proactive/signals?status=all&limit=100"), (value) => setSignals(value?.data ?? [])),
      refresh("notification policy", api.api<{ preferences: api.ProactiveNotificationPreferences }>("/api/proactive/notifications/preferences"), (value) => setNotificationPreferences(value?.preferences ?? null)),
      refresh("notification receipts", api.api<{ data: api.ProactiveNotificationReceipt[] }>("/api/proactive/notifications/receipts"), (value) => setNotificationReceipts(value?.data ?? [])),
    ]);
    setRefreshedAt(new Date().toISOString());
  }, [status]);

  const saveNotificationPreferences = useCallback(async () => {
    if (!notificationPreferences) return;
    setBusy("notification-preferences");
    try {
      const payload = await api.api<{ preferences: api.ProactiveNotificationPreferences }>(
        "/api/proactive/notifications/preferences",
        { method: "PUT", json: notificationPreferences },
      );
      setNotificationPreferences(payload.preferences);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(null);
    }
  }, [notificationPreferences]);

  const retrySignal = useCallback(async (id: string) => {
    setBusy(id);
    try {
      await api.api(`/api/proactive/signals/${encodeURIComponent(id)}/retry`, { method: "POST" });
      await load();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(null);
    }
  }, [load]);

  const loadSignalEvents = useCallback(async (id: string) => {
    if (signalEvents[id]) {
      setSignalEvents((previous) => { const next = { ...previous }; delete next[id]; return next; });
      return;
    }
    try {
      const payload = await api.api<{ data: api.ProactiveSignalEvent[] }>(`/api/proactive/signals/${encodeURIComponent(id)}/events`);
      setSignalEvents((previous) => ({ ...previous, [id]: payload.data }));
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [signalEvents]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 30_000);
    return () => window.clearInterval(timer);
  }, [load]);

  const create = useCallback(async () => {
    setBusy("create");
    try {
      const parsedEvidence: unknown = JSON.parse(evidence);
      await api.api("/api/proactive/candidates", {
        method: "POST",
        json: {
          title,
          summary,
          dedup_key: dedupKey,
          source,
          evidence: parsedEvidence,
          confidence: 0.8,
          urgency: 0.5,
          impact: 0.5,
          risk: 0.2,
        },
      });
      setTitle("");
      setSummary("");
      setDedupKey("");
      await load();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(null);
    }
  }, [dedupKey, evidence, load, source, summary, title]);

  const decision = useCallback(
    async (item: api.ProactiveCandidate, action: string, body: Record<string, unknown> = {}) => {
      setBusy(item.id);
      try {
        await api.api(`/api/proactive/candidates/${encodeURIComponent(item.id)}/${action}`, {
          method: "POST",
          json: body,
        });
        await load();
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  const promote = useCallback(
    async (item: api.ProactiveCandidate, generatePlan: boolean) => {
      setBusy(item.id);
      try {
        await api.api(
          `/api/proactive/candidates/${encodeURIComponent(item.id)}/promote${generatePlan ? "/plan" : ""}`,
          { method: "POST" },
        );
        setError(null);
        await load();
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  const reviewPlan = useCallback(async (item: api.ProactiveCandidate) => {
    if (!item.promoted_goal_id) return;
    setBusy(item.id);
    try {
      const payload = await api.api<{ plan_digest: string; budget: api.ProactiveExecutionBudget }>(
        `/api/proactive/candidates/${encodeURIComponent(item.id)}/plan/digest`,
        { method: "POST", json: { goal_id: item.promoted_goal_id } },
      );
      setPlanDigests((current) => ({ ...current, [item.id]: payload.plan_digest }));
      setPlanBudgets((current) => ({ ...current, [item.id]: payload.budget }));
      const [tasks, workflow] = await Promise.all([
        api.api<{ data: GoalTaskPreview[] }>(`/api/goals/${encodeURIComponent(item.promoted_goal_id)}/tasks`),
        api.api<{ workflow: unknown }>(`/api/goals/${encodeURIComponent(item.promoted_goal_id)}/plan/analysis`),
      ]);
      setPlanPreviews((current) => ({ ...current, [item.id]: { tasks: tasks.data, workflow: workflow.workflow } }));
      setApprovedPlans((current) => ({ ...current, [item.id]: false }));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(null);
    }
  }, []);

  const approvePlan = useCallback(async (item: api.ProactiveCandidate) => {
    const digest = planDigests[item.id];
    if (!digest || !item.promoted_goal_id) return;
    setBusy(item.id);
    try {
      await api.api(`/api/proactive/candidates/${encodeURIComponent(item.id)}/plan/approve`, {
        method: "POST", json: { goal_id: item.promoted_goal_id, plan_digest: digest },
      });
      setApprovedPlans((current) => ({ ...current, [item.id]: true }));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(null);
    }
  }, [planDigests]);

  const activatePlan = useCallback(async (item: api.ProactiveCandidate) => {
    const digest = planDigests[item.id];
    if (!digest || !item.promoted_goal_id || !approvedPlans[item.id]) return;
    setBusy(item.id);
    try {
      await api.api(`/api/proactive/candidates/${encodeURIComponent(item.id)}/plan/activate`, {
        method: "POST", json: { goal_id: item.promoted_goal_id, plan_digest: digest },
      });
      setError(`Approved plan activated with its reviewed resource limits: ${JSON.stringify(planBudgets[item.id])}. Phoenix task execution is now eligible under its existing policy gates.`);
      await load();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(null);
    }
  }, [approvedPlans, load, planBudgets, planDigests]);

  const toggleEvents = useCallback(async (item: api.ProactiveCandidate) => {
    if (events[item.id]) {
      setEvents((current) => {
        const next = { ...current };
        delete next[item.id];
        return next;
      });
      return;
    }
    try {
      const payload = await api.api<{ data: api.ProactiveCandidateEvent[] }>(
        `/api/proactive/candidates/${encodeURIComponent(item.id)}/events`,
      );
      setEvents((current) => ({ ...current, [item.id]: payload.data }));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [events]);

  const toggleGoalEvents = useCallback(async (item: api.ProactiveCandidate) => {
    const goalId = item.promoted_goal_id;
    if (!goalId) return;
    if (goalEvents[goalId]) {
      setGoalEvents((current) => { const next = { ...current }; delete next[goalId]; return next; });
      return;
    }
    try {
      const payload = await api.api<{ data: api.ProactiveGoalEvent[] }>(`/api/proactive/goals/${encodeURIComponent(goalId)}/events`);
      setGoalEvents((current) => ({ ...current, [goalId]: payload.data }));
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [goalEvents]);

  const submitOutcome = useCallback(async (item: api.ProactiveCandidate, kind: string) => {
    setBusy(item.id);
    try {
      await api.api(`/api/proactive/candidates/${encodeURIComponent(item.id)}/outcomes`, {
        method: "POST", json: { kind, detail: { context: "agenda_feedback" } },
      });
      const result = await api.api<{ data: api.ProactiveOutcome[] }>(`/api/proactive/candidates/${encodeURIComponent(item.id)}/outcomes`);
      setOutcomes((current) => ({ ...current, [item.id]: result.data }));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(null);
    }
  }, []);

  const toggleOutcomes = useCallback(async (item: api.ProactiveCandidate) => {
    if (outcomes[item.id]) {
      setOutcomes((current) => { const next = { ...current }; delete next[item.id]; return next; });
      return;
    }
    try {
      const result = await api.api<{ data: api.ProactiveOutcome[] }>(`/api/proactive/candidates/${encodeURIComponent(item.id)}/outcomes`);
      setOutcomes((current) => ({ ...current, [item.id]: result.data }));
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [outcomes]);

  return (
    <>
      <section className="panel">
        <h2>Notification policy</h2>
        <p className="muted">Preferences and in-app delivery receipts are stored in SurrealDB. Quiet hours defer delivery; they never change candidate state or authorize actions.</p>
        {resourceErrors["notification policy"] ? <p className="banner error">Notification policy unavailable: {resourceErrors["notification policy"]}</p> : null}
        {notificationPreferences ? (
          <>
            <div className="row">
              <label><input type="checkbox" checked={notificationPreferences.enabled} onChange={(event) => setNotificationPreferences({ ...notificationPreferences, enabled: event.target.checked })} /> Notifications enabled</label>
              <label>Minimum priority <input type="number" min="0" max="100" step="1" value={notificationPreferences.minimum_priority} onChange={(event) => setNotificationPreferences({ ...notificationPreferences, minimum_priority: Number(event.target.value) })} /></label>
            </div>
            <div className="row">
              <label>Quiet start <input type="time" value={notificationPreferences.quiet_start ?? ""} onChange={(event) => setNotificationPreferences({ ...notificationPreferences, quiet_start: event.target.value || null, quiet_end: event.target.value ? notificationPreferences.quiet_end : null })} /></label>
              <label>Quiet end <input type="time" value={notificationPreferences.quiet_end ?? ""} onChange={(event) => setNotificationPreferences({ ...notificationPreferences, quiet_end: event.target.value || null, quiet_start: event.target.value ? notificationPreferences.quiet_start : null })} /></label>
              <label>Timezone <input value={notificationPreferences.timezone} onChange={(event) => setNotificationPreferences({ ...notificationPreferences, timezone: event.target.value })} placeholder="Asia/Kolkata" /></label>
              <button className="primary" disabled={busy !== null} onClick={() => void saveNotificationPreferences()}>Save policy</button>
            </div>
          </>
        ) : <p className="muted">Notification policy is unavailable until the proactive SurrealDB API is connected.</p>}
        <h3>Delivery receipts</h3>
        {resourceErrors["notification receipts"] ? <p className="banner error">Notification receipts unavailable: {resourceErrors["notification receipts"]}</p> : null}
        {notificationReceipts.length === 0 ? <p className="muted">No notifications queued. Outbox records appear after the proactive scheduler enqueues eligible candidates.</p> : (
          <ul className="proactive-events">{notificationReceipts.map((receipt) => <li key={receipt.id}><strong>{receipt.state}</strong> · {receipt.channel} · candidate <code>{receipt.candidate_id}</code> · available {new Date(receipt.available_at).toLocaleString()}{receipt.last_error ? <p className="banner error">{receipt.last_error}</p> : null}</li>)}</ul>
        )}
      </section>

      <section className="panel">
        <h2>Proactive agenda</h2>
        <p className="muted">
          Evidence-backed proposals are ranked for review. Accepting or planning a proposal
          never authorizes tool use; generated task plans remain drafts until separately activated.
        </p>
        <div className="row" style={{ justifyContent: "space-between" }}>
          <label>
            View{" "}
            <select value={status} onChange={(event) => setStatus(event.target.value as CandidateStatus)}>
              {["proposed", "accepted", "snoozed", "dismissed", "completed", "expired", "all"].map(
                (value) => <option key={value} value={value}>{value}</option>,
              )}
            </select>
          </label>
          <button type="button" onClick={() => void load()} disabled={busy !== null}>Refresh</button>
          <span className="muted" role="status">{refreshedAt ? `Last refresh attempt ${new Date(refreshedAt).toLocaleTimeString()}` : "Waiting for current data"}</span>
        </div>
        {resourceErrors.agenda ? <p className="banner error">Agenda unavailable: {resourceErrors.agenda}</p> : null}
        {resourceErrors.metrics ? <p className="banner error">Metrics unavailable: {resourceErrors.metrics}</p> : null}
        {metrics ? <div className="proactive-metrics" aria-label="Proactive operation metrics">
          <div><strong>{metrics.candidates_total}</strong><span>candidates</span></div>
          <div><strong>{metrics.candidates_accepted}</strong><span>accepted</span></div>
          <div><strong>{metrics.candidates_dismissed}</strong><span>dismissed</span></div>
          <div><strong>{metrics.candidates_completed}</strong><span>completed</span></div>
          <div><strong>{metrics.signals_dead}</strong><span>dead signals</span></div>
          <div><strong>{metrics.notifications_delivered}</strong><span>notifications</span></div>
          <div><strong>{metrics.feedback_useful}</strong><span>useful feedback</span></div>
          <div><strong>{metrics.feedback_not_useful}</strong><span>not useful</span></div>
          <div><strong>{metrics.feedback_false_positive}</strong><span>false positives</span></div>
          <div><strong>{metrics.verified_successes}</strong><span>verified goals</span></div>
          <div><strong>{(metrics.acceptance_rate * 100).toFixed(0)}%</strong><span>accepted share</span></div>
          <div><strong>{(metrics.dismissal_rate * 100).toFixed(0)}%</strong><span>dismissed share</span></div>
        </div> : null}
        {error ? <p className="banner error">{error}</p> : null}
        {items.length === 0 ? (
          <p className="muted">No candidates are available for this view. If the agenda API is unavailable, its error is shown above.</p>
        ) : (
          <div className="proactive-list">
            {items.map((item) => (
              <article className="proactive-card" key={item.id}>
                <div className="row" style={{ justifyContent: "space-between", alignItems: "flex-start" }}>
                  <div>
                    <h3>{item.title}</h3>
                    <p>{item.summary}</p>
                  </div>
                  <span className={`pill ${item.status === "accepted" ? "ok" : ""}`}>{item.status}</span>
                </div>
                <div className="proactive-meta">
                  <span>Priority <strong>{item.priority.toFixed(1)}</strong>/100</span>
                  <span>Source <strong>{item.source}</strong></span>
                  <span>Expires <time dateTime={item.expires_at}>{new Date(item.expires_at).toLocaleString()}</time></span>
                </div>
                <details>
                  <summary>Evidence and ranking</summary>
                  <pre>{JSON.stringify(item.evidence, null, 2)}</pre>
                  <p className="muted">{item.rationale}</p>
                  <p className="muted mono">Key: {item.dedup_key} · Last seen: {item.last_seen_at}</p>
                </details>
                {item.goal_id ? <p className="muted">Related goal: <code>{item.goal_id}</code></p> : null}
                {item.promoted_goal_id ? <p className="muted">Promoted draft: <code>{item.promoted_goal_id}</code></p> : null}
                {item.promoted_goal_id ? <button type="button" onClick={() => void toggleGoalEvents(item)}>{goalEvents[item.promoted_goal_id] ? "Hide goal audit" : "Goal audit"}</button> : null}
                {item.promoted_goal_id && goalEvents[item.promoted_goal_id] ? <ol className="proactive-events">{goalEvents[item.promoted_goal_id]?.map((entry) => <li key={entry.id}><strong>{entry.kind}</strong> · #{entry.sequence} · {entry.from_state ?? "—"} → {entry.to_state ?? "—"}<span className="muted"> · {new Date(entry.created_at).toLocaleString()}</span><pre>{JSON.stringify(entry.detail, null, 2)}</pre></li>)}</ol> : null}
                <div className="row proactive-actions">
                  <button disabled={busy !== null} onClick={() => void submitOutcome(item, "useful")}>Useful</button>
                  <button disabled={busy !== null} onClick={() => void submitOutcome(item, "not_useful")}>Not useful</button>
                  <button disabled={busy !== null} onClick={() => void submitOutcome(item, "false_positive")}>False positive</button>
                  {item.status === "proposed" ? <>
                    <button className="primary" disabled={busy !== null} onClick={() => void decision(item, "accept")}>Accept</button>
                    <button disabled={busy !== null} onClick={() => void decision(item, "snooze", { snoozed_until: new Date(Date.now() + 86_400_000).toISOString() })}>Snooze 1 day</button>
                    <button disabled={busy !== null} onClick={() => void decision(item, "dismiss")}>Dismiss</button>
                  </> : null}
                  {item.status === "accepted" ? <>
                    <button className="primary" disabled={busy !== null} onClick={() => void promote(item, false)}>Create draft goal</button>
                    <button disabled={busy !== null} onClick={() => void promote(item, true)}>Create goal and draft plan</button>
                    {item.promoted_goal_id ? <button disabled={busy !== null} onClick={() => void reviewPlan(item)}>Review plan digest</button> : null}
                    {planDigests[item.id] ? (
                      <div className="proactive-plan-approval">
                        <p className="muted">Current plan digest: <code>{planDigests[item.id]}</code>. Approval applies only to this persisted plan and task graph.</p>
                        {planBudgets[item.id] ? <p className="muted">Execution budget: <code>{JSON.stringify(planBudgets[item.id])}</code></p> : null}
                        {planPreviews[item.id] ? <details><summary>Reviewed task graph ({planPreviews[item.id].tasks.length} tasks)</summary><ol>{planPreviews[item.id].tasks.map((task) => <li key={task.id}><strong>{task.title}</strong> · {task.role ?? "general"} · priority {task.priority}<p>{task.acceptance ?? "No acceptance criteria"}</p></li>)}</ol><pre>{JSON.stringify(planPreviews[item.id].workflow, null, 2)}</pre></details> : null}
                        {!approvedPlans[item.id] ? <button disabled={busy !== null} onClick={() => void approvePlan(item)}>Approve this exact plan</button> : <button className="primary" disabled={busy !== null} onClick={() => void activatePlan(item)}>Activate approved plan</button>}
                      </div>
                    ) : null}
                    <button disabled={busy !== null} onClick={() => void decision(item, "complete")}>Mark complete</button>
                    <button disabled={busy !== null} onClick={() => void decision(item, "dismiss")}>Dismiss</button>
                  </> : null}
                  {item.status === "snoozed" ? <button disabled={busy !== null} onClick={() => void decision(item, "unsnooze")}>Unsnooze</button> : null}
                  <button type="button" onClick={() => void toggleEvents(item)}>{events[item.id] ? "Hide history" : "History"}</button>
                  <button type="button" onClick={() => void toggleOutcomes(item)}>{outcomes[item.id] ? "Hide feedback" : "Feedback"}</button>
                </div>
                {outcomes[item.id] ? <ul className="proactive-events">{outcomes[item.id]?.map((outcome) => <li key={outcome.id}><strong>{outcome.kind}</strong> · {outcome.source} · {new Date(outcome.created_at).toLocaleString()}</li>)}</ul> : null}
                {events[item.id] ? (
                  <ol className="proactive-events">
                    {events[item.id]?.map((entry) => (
                      <li key={entry.id}>
                        <strong>{entry.event_type}</strong> {entry.from_status ? `${entry.from_status} → ` : ""}{entry.to_status ?? ""}
                        <span className="muted"> · {new Date(entry.created_at).toLocaleString()}</span>
                        <pre>{JSON.stringify(entry.details, null, 2)}</pre>
                      </li>
                    ))}
                  </ol>
                ) : null}
              </article>
            ))}
          </div>
        )}
      </section>

      <section className="panel">
        <div className="row" style={{ justifyContent: "space-between" }}>
          <div>
            <h2>Signal processing</h2>
            <p className="muted">Durable SurrealDB inbox state. Failed signals retain a bounded diagnostic and can be replayed after review.</p>
          </div>
          <button type="button" disabled={busy !== null} onClick={() => void load()}>Refresh</button>
        </div>
        {resourceErrors.signals ? <p className="banner error">Signal inbox unavailable: {resourceErrors.signals}</p> : null}
        {signals.length === 0 ? <p className="muted">No durable signals have been received.</p> : (
          <div className="proactive-list">
            {signals.map((signal) => (
              <article className="proactive-card" key={signal.id}>
                <div className="row" style={{ justifyContent: "space-between" }}>
                  <strong>{signal.source} · {signal.source_event_id}</strong>
                  <span className={`pill ${signal.status === "completed" ? "ok" : ""}`}>{signal.status}</span>
                </div>
                <p className="muted mono">{signal.id} · attempts: {signal.attempts} · retry cycles: {signal.retry_cycles}/3 · updated: {new Date(signal.updated_at).toLocaleString()}</p>
                {signal.last_error ? <pre>{signal.last_error}</pre> : null}
                <div className="row proactive-actions">
                  {signal.status === "dead" && signal.retry_cycles < 3 ? <button disabled={busy !== null} onClick={() => void retrySignal(signal.id)}>Retry signal</button> : null}
                  <button disabled={busy !== null} onClick={() => void loadSignalEvents(signal.id)}>{signalEvents[signal.id] ? "Hide history" : "Signal history"}</button>
                </div>
                {signalEvents[signal.id] ? <ol className="proactive-events">{signalEvents[signal.id]?.map((event) => <li key={event.id}><strong>{event.event_type}</strong><span className="muted"> · {new Date(event.created_at).toLocaleString()}</span><pre>{JSON.stringify(event.details, null, 2)}</pre></li>)}</ol> : null}
              </article>
            ))}
          </div>
        )}
      </section>

      <section className="panel">
        <h2>Record a proposal</h2>
        <p className="muted">This creates a review item only. Supply a stable key so repeat signals refresh the same candidate.</p>
        <div className="row">
          <input value={title} placeholder="Title" onChange={(event) => setTitle(event.target.value)} />
          <input value={dedupKey} placeholder="Stable deduplication key" onChange={(event) => setDedupKey(event.target.value)} />
          <input value={source} placeholder="Source" onChange={(event) => setSource(event.target.value)} />
        </div>
        <textarea value={summary} placeholder="Why should this be reviewed?" onChange={(event) => setSummary(event.target.value)} style={{ width: "100%", minHeight: 64, marginTop: 8 }} />
        <textarea value={evidence} aria-label="Evidence JSON" onChange={(event) => setEvidence(event.target.value)} style={{ width: "100%", minHeight: 80, marginTop: 8, fontFamily: "monospace" }} />
        <div className="row" style={{ marginTop: 8 }}>
          <button className="primary" disabled={busy !== null || !title.trim() || !summary.trim() || !dedupKey.trim()} onClick={() => void create()}>Add to agenda</button>
          <span className="muted">Invalid or unavailable data stays visible as an error; it is not treated as an empty-success state.</span>
        </div>
      </section>
    </>
  );
}
