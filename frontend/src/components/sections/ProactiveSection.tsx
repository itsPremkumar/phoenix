"use client";

import React, { useCallback, useEffect, useMemo, useState } from "react";
import { stampOr } from "@/lib/time";
import {
  Section,
  StatCard,
  EmptyState,
  ErrorBox,
  Notice,
  SkeletonList,
  Btn,
  Field,
  Badge,
  inputCls,
} from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  type ProactiveCandidate,
  type ProactiveCandidateEvent,
  type ProactiveCandidateStatusFilter,
  type ProactiveExecutionBudget,
  type ProactiveGoalEvent,
  type ProactiveMetrics,
  type ProactiveNotificationPreferences,
  type ProactiveNotificationReceipt,
  type ProactiveOutcome,
  type ProactiveSignalEvent,
  type ProactiveSignalReceipt,
  type GoalTaskPreview,
  type ProactiveAttentionState,
  type ProactiveAutonomousMode,
  type ProactiveEngineConfig,
  type ProactiveEngineStatus,
  type ProactiveJudgmentMode,
  type SuperagentOverview,
  activatePlan,
  approvePlan,
  candidateDecision,
  createCandidate,
  deleteGoalTask,
  digestPlan,
  fetchCandidateEvents,
  fetchCandidateOutcomes,
  fetchCandidates,
  fetchGoalEvents,
  fetchGoalPlanAnalysis,
  fetchGoalTasks,
  fetchMetrics,
  fetchNotificationPreferences,
  fetchNotificationReceipts,
  fetchProactiveEngineConfig,
  fetchProactiveEngineStatus,
  fetchSignalEvents,
  fetchSignals,
  fetchSuperagentOverview,
  promoteCandidate,
  recordOutcome,
  retrySignal,
  saveNotificationPreferences,
  setProactiveAttention,
  setProactiveKillSwitch,
  triggerProactiveTick,
  updateProactiveEngineConfig,
} from "@/lib/proactive";

/**
 * The proactive agenda — evidence-backed proposals, the signal inbox that feeds
 * them, and the notification policy that decides what gets announced.
 *
 * Ported from the retired `apps/web` page. Two behaviours are load-bearing and
 * were kept deliberately:
 *
 * 1. **Each resource reports its own failure.** A dead signal inbox does not
 *    blank the agenda; the failed panel says so and the rest stays readable.
 * 2. **Nothing here authorizes work.** Accepting or planning a candidate only
 *    creates drafts. Tool use still needs a separately reviewed and approved
 *    plan, which is why activation is a second, explicit click.
 */

const STATUS_FILTERS: ProactiveCandidateStatusFilter[] = [
  "proposed",
  "accepted",
  "snoozed",
  "dismissed",
  "completed",
  "expired",
  "all",
];

function when(value: string | null | undefined): string {
  if (!value) return "not reported";
  // `raw` keeps an unreadable Gateway stamp visible instead of inventing one.
  return stampOr(value, "raw") ?? value;
}

function statusTone(status: string): "green" | "amber" | "gray" | "blue" | "red" {
  switch (status) {
    case "accepted":
    case "completed":
      return "green";
    case "proposed":
      return "blue";
    case "snoozed":
    case "leased":
      return "amber";
    case "dead":
    case "dismissed":
      return "red";
    default:
      return "gray";
  }
}

function Pre({ value }: { value: unknown }) {
  return (
    <pre className="mt-1 overflow-x-auto rounded-lg border border-border/60 bg-muted/30 p-2 text-[10px] leading-relaxed">
      {JSON.stringify(value, null, 2)}
    </pre>
  );
}

export function ProactiveSection() {
  const [items, setItems] = useState<ProactiveCandidate[]>([]);
  const [status, setStatus] = useState<ProactiveCandidateStatusFilter>("proposed");
  const [metrics, setMetrics] = useState<ProactiveMetrics | null>(null);
  const [signals, setSignals] = useState<ProactiveSignalReceipt[]>([]);
  const [preferences, setPreferences] = useState<ProactiveNotificationPreferences | null>(null);
  const [receipts, setReceipts] = useState<ProactiveNotificationReceipt[]>([]);
  const [engineStatus, setEngineStatus] = useState<ProactiveEngineStatus | null>(null);
  const [engineConfig, setEngineConfig] = useState<ProactiveEngineConfig | null>(null);
  const [superagentOverview, setSuperagentOverview] = useState<SuperagentOverview | null>(null);
  const [tickSummary, setTickSummary] = useState("Investigate recurring CI build failure on main");
  const [tickDetail, setTickDetail] = useState("Detected 3 consecutive CI failures on main; dispatch autonomous diagnosis ticket.");
  const [tickKind, setTickKind] = useState("automation_failed");
  const [tickStrength, setTickStrength] = useState<"explicit" | "inferred">("explicit");

  const [events, setEvents] = useState<Record<string, ProactiveCandidateEvent[]>>({});
  const [goalEvents, setGoalEvents] = useState<Record<string, ProactiveGoalEvent[]>>({});
  const [outcomes, setOutcomes] = useState<Record<string, ProactiveOutcome[]>>({});
  const [signalEvents, setSignalEvents] = useState<Record<string, ProactiveSignalEvent[]>>({});

  const [planDigests, setPlanDigests] = useState<Record<string, string>>({});
  const [planBudgets, setPlanBudgets] = useState<Record<string, ProactiveExecutionBudget | null>>({});
  const [approvedPlans, setApprovedPlans] = useState<Record<string, boolean>>({});
  const [planPreviews, setPlanPreviews] = useState<
    Record<string, { tasks: GoalTaskPreview[]; workflow: unknown }>
  >({});
  /** The task whose delete is awaiting its second click (by task id). */
  const [confirmingTask, setConfirmingTask] = useState<string | null>(null);

  const [title, setTitle] = useState("");
  const [summary, setSummary] = useState("");
  const [dedupKey, setDedupKey] = useState("");
  const [source, setSource] = useState("operator");
  const [evidence, setEvidence] = useState('[{"kind":"operator_note","text":""}]');

  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [refreshedAt, setRefreshedAt] = useState<string | null>(null);
  const [resourceErrors, setResourceErrors] = useState<Record<string, string>>({});
  const [loaded, setLoaded] = useState(false);

  const refresh = useCallback(
    async <T,>(key: string, request: Promise<T>, apply: (value: T) => void) => {
      try {
        apply(await request);
        setResourceErrors((previous) => {
          if (!(key in previous)) return previous;
          const next = { ...previous };
          delete next[key];
          return next;
        });
      } catch (failure) {
        setResourceErrors((previous) => ({ ...previous, [key]: errMsg(failure) }));
      }
    },
    [],
  );

  const load = useCallback(async () => {
    await Promise.all([
      refresh("agenda", fetchCandidates(status), (value) => setItems(value ?? [])),
      refresh("metrics", fetchMetrics(), (value) => setMetrics(value)),
      refresh("signals", fetchSignals(), (value) => setSignals(value ?? [])),
      refresh("notification policy", fetchNotificationPreferences(), (value) => setPreferences(value)),
      refresh("notification receipts", fetchNotificationReceipts(), (value) => setReceipts(value ?? [])),
      refresh("proactive engine status", fetchProactiveEngineStatus(), (value) => setEngineStatus(value)),
      refresh("proactive engine config", fetchProactiveEngineConfig(), (value) => setEngineConfig(value)),
      refresh("superagent overview", fetchSuperagentOverview(), (value) => setSuperagentOverview(value)),
    ]);
    setRefreshedAt(new Date().toISOString());
    setLoaded(true);
  }, [refresh, status]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 30_000);
    return () => window.clearInterval(timer);
  }, [load]);

  /** Run one mutation, then reload the agenda it changed. */
  const act = useCallback(
    async (key: string, message: string | null, work: () => Promise<void>) => {
      setBusy(key);
      setError(null);
      try {
        await work();
        if (message) setNotice(message);
        await load();
      } catch (failure) {
        setError(errMsg(failure));
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  const toggleEvents = useCallback(async (item: ProactiveCandidate) => {
    if (events[item.id]) {
      setEvents((previous) => {
        const next = { ...previous };
        delete next[item.id];
        return next;
      });
      return;
    }
    try {
      const rows = await fetchCandidateEvents(item.id);
      setEvents((previous) => ({ ...previous, [item.id]: rows }));
    } catch (failure) {
      setError(errMsg(failure));
    }
  }, [events]);

  const toggleOutcomes = useCallback(async (item: ProactiveCandidate) => {
    if (outcomes[item.id]) {
      setOutcomes((previous) => {
        const next = { ...previous };
        delete next[item.id];
        return next;
      });
      return;
    }
    try {
      const rows = await fetchCandidateOutcomes(item.id);
      setOutcomes((previous) => ({ ...previous, [item.id]: rows }));
    } catch (failure) {
      setError(errMsg(failure));
    }
  }, [outcomes]);

  const toggleGoalEvents = useCallback(
    async (item: ProactiveCandidate) => {
      const goalId = item.promoted_goal_id;
      if (!goalId) return;
      if (goalEvents[goalId]) {
        setGoalEvents((previous) => {
          const next = { ...previous };
          delete next[goalId];
          return next;
        });
        return;
      }
      try {
        const rows = await fetchGoalEvents(goalId);
        setGoalEvents((previous) => ({ ...previous, [goalId]: rows }));
      } catch (failure) {
        setError(errMsg(failure));
      }
    },
    [goalEvents],
  );

  const toggleSignalEvents = useCallback(
    async (signal: ProactiveSignalReceipt) => {
      if (signalEvents[signal.id]) {
        setSignalEvents((previous) => {
          const next = { ...previous };
          delete next[signal.id];
          return next;
        });
        return;
      }
      try {
        const rows = await fetchSignalEvents(signal.id);
        setSignalEvents((previous) => ({ ...previous, [signal.id]: rows }));
      } catch (failure) {
        setError(errMsg(failure));
      }
    },
    [signalEvents],
  );

  const reviewPlan = useCallback(async (item: ProactiveCandidate) => {
    const goalId = item.promoted_goal_id;
    if (!goalId) return;
    setBusy(item.id);
    setError(null);
    try {
      const digest = await digestPlan(item.id, goalId);
      setPlanDigests((current) => ({ ...current, [item.id]: digest.plan_digest }));
      setPlanBudgets((current) => ({ ...current, [item.id]: digest.budget }));
      const [tasks, workflow] = await Promise.all([
        fetchGoalTasks(goalId),
        fetchGoalPlanAnalysis(goalId),
      ]);
      setPlanPreviews((current) => ({ ...current, [item.id]: { tasks, workflow } }));
      setApprovedPlans((current) => ({ ...current, [item.id]: false }));
    } catch (failure) {
      setError(errMsg(failure));
    } finally {
      setBusy(null);
    }
  }, []);

  /**
   * Delete one task from the reviewed plan and re-read the plan's tasks.
   *
   * The delete route is goal-scoped and removes only the task row, so the
   * preview is refreshed from the server instead of splicing the array
   * locally: what remains is what the Gateway now reports, not what this
   * component assumed.
   */
  const removeTask = useCallback(async (item: ProactiveCandidate, task: GoalTaskPreview) => {
    const goalId = item.promoted_goal_id;
    if (!goalId) return;
    setBusy(`task:${task.id}`);
    setError(null);
    try {
      await deleteGoalTask(goalId, task.id);
      const tasks = await fetchGoalTasks(goalId);
      setPlanPreviews((current) => {
        const existing = current[item.id];
        return existing ? { ...current, [item.id]: { ...existing, tasks } } : current;
      });
      setNotice(`Deleted task ${task.title || task.id} from the reviewed plan.`);
    } catch (failure) {
      setError(errMsg(failure));
    } finally {
      setBusy(null);
      setConfirmingTask(null);
    }
  }, []);

  const addToAgenda = useCallback(async () => {
    let parsed: unknown;
    try {
      parsed = JSON.parse(evidence);
    } catch (failure) {
      setError(`Evidence must be valid JSON: ${failure instanceof Error ? failure.message : String(failure)}`);
      return;
    }
    await act("create", "The proposal was recorded for review. It authorizes nothing by itself.", async () => {
      await createCandidate({
        title,
        summary,
        dedup_key: dedupKey,
        source,
        evidence: parsed,
        confidence: 0.8,
        urgency: 0.5,
        impact: 0.5,
        risk: 0.2,
      });
      setTitle("");
      setSummary("");
      setDedupKey("");
    });
  }, [act, dedupKey, evidence, source, summary, title]);

  const metricsView = useMemo(() => {
    if (!metrics) return null;
    const percent = (value: number) => `${Math.round((value ?? 0) * 100)}%`;
    return [
      { label: "candidates", value: metrics.candidates_total },
      { label: "accepted", value: metrics.candidates_accepted },
      { label: "dismissed", value: metrics.candidates_dismissed },
      { label: "completed", value: metrics.candidates_completed },
      { label: "dead signals", value: metrics.signals_dead },
      { label: "notifications", value: metrics.notifications_delivered },
      { label: "useful feedback", value: metrics.feedback_useful },
      { label: "not useful", value: metrics.feedback_not_useful },
      { label: "false positives", value: metrics.feedback_false_positive },
      { label: "verified goals", value: metrics.verified_successes },
      { label: "accepted share", value: percent(metrics.acceptance_rate) },
      { label: "dismissed share", value: percent(metrics.dismissal_rate) },
    ];
  }, [metrics]);

  return (
    <Section
      title="Proactive"
      hint="Evidence-backed proposals ranked for review. Accepting or planning never authorizes tool use: a generated plan stays a draft until it is reviewed and activated."
      actions={
        <>
          <span className="text-[11px] text-muted-foreground" role="status">
            {refreshedAt ? `Last refresh ${when(refreshedAt)}` : "Waiting for current data"}
          </span>
          <Btn variant="ghost" onClick={() => void load()} disabled={busy !== null}>
            Refresh
          </Btn>
        </>
      }
    >
      {error && <ErrorBox message={error} />}
      {notice && <Notice message={notice} tone="success" />}

      {/* Proactive Engine & Superagent Coordinator Live Control Panel */}
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-3">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div className="flex items-center gap-2">
            <h3 className="text-sm font-semibold">Proactive Engine &amp; Superagent Dispatcher</h3>
            {engineStatus && (
              <Badge tone={engineStatus.kill_switch ? "red" : engineStatus.enabled ? "green" : "gray"}>
                {engineStatus.kill_switch ? "kill-switch active" : engineStatus.enabled ? "online" : "paused"}
              </Badge>
            )}
            {engineConfig?.policy_version !== undefined && (
              <Badge tone="blue">policy v{engineConfig.policy_version}</Badge>
            )}
          </div>
          <span className="text-[11px] text-muted-foreground">
            Plugin-backed gate, judgment, shadow evaluation, and Kanban ticket dispatch (`phoenix.proactive.core`).
          </span>
        </div>

        {engineStatus && (
          <div className="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-8 gap-2">
            <StatCard label="Ticks Run" value={String(engineStatus.ticks_run)} />
            <StatCard label="Signals Seen" value={String(engineStatus.signals_observed)} />
            <StatCard label="Cards Emitted" value={String(engineStatus.cards_emitted)} />
            <StatCard label="Kanban Dispatched" value={engineStatus.dispatched == null ? "—" : String(engineStatus.dispatched)} />
            <StatCard label="Shadow Cards" value={engineStatus.shadow_cards == null ? "—" : String(engineStatus.shadow_cards)} />
            <StatCard label="Dispatch Failures" value={engineStatus.dispatch_failures == null ? "—" : String(engineStatus.dispatch_failures)} />
            <StatCard label="Autonomous Acts" value={String(engineStatus.autonomous_actions)} />
            <StatCard
              label="Superagent Slots"
              value={
                superagentOverview
                  ? `${superagentOverview.active_worker_slots}/${superagentOverview.max_worker_slots}`
                  : "—"
              }
            />
          </div>
        )}

        {engineConfig && (
          <div className="flex flex-wrap items-end gap-2 pt-1 border-t border-border/40">
            <Field label="Autonomous Mode">
              <select
                className={`${inputCls} w-40`}
                value={engineConfig.autonomous_mode}
                onChange={(e) =>
                  setEngineConfig({
                    ...engineConfig,
                    autonomous_mode: e.target.value as ProactiveAutonomousMode,
                  })
                }
              >
                <option value="off">Off (Suggest Only)</option>
                <option value="observe">Observe (Shadow Mode)</option>
                <option value="reversible_only">Reversible Only</option>
                <option value="full">Full Autonomous</option>
              </select>
            </Field>
            <Field label="Judgment Mode">
              <select
                className={`${inputCls} w-40`}
                value={engineConfig.judgment_mode}
                onChange={(e) =>
                  setEngineConfig({
                    ...engineConfig,
                    judgment_mode: e.target.value as ProactiveJudgmentMode,
                  })
                }
              >
                <option value="heuristic">Heuristic</option>
                <option value="model_assisted">Model Assisted</option>
              </select>
            </Field>
            {engineStatus && (
              <Field label="Attention State">
                <select
                  className={`${inputCls} w-36`}
                  value={engineStatus.attention_state}
                  onChange={(e) => {
                    const next = e.target.value as ProactiveAttentionState;
                    void act("attention-state", `Attention updated to ${next}.`, async () => {
                      await setProactiveAttention(next);
                    });
                  }}
                >
                  <option value="available">Available</option>
                  <option value="focused">Focused</option>
                  <option value="in_meeting">In Meeting</option>
                  <option value="sleeping">Sleeping</option>
                  <option value="away">Away</option>
                  <option value="do_not_disturb">Do Not Disturb</option>
                </select>
              </Field>
            )}
            <Btn
              disabled={busy !== null}
              onClick={() =>
                void act("engine-config", "Proactive engine configuration updated.", async () => {
                  const updated = await updateProactiveEngineConfig(engineConfig);
                  if (updated) setEngineConfig(updated);
                })
              }
            >
              Save Engine Policy
            </Btn>
            {engineStatus && (
              <Btn
                variant={engineStatus.kill_switch ? "primary" : "danger"}
                disabled={busy !== null}
                onClick={() =>
                  void act(
                    "kill-switch",
                    engineStatus.kill_switch
                      ? "Proactive kill-switch disengaged."
                      : "Proactive kill-switch engaged.",
                    async () => {
                      await setProactiveKillSwitch(!engineStatus.kill_switch);
                    },
                  )
                }
              >
                {engineStatus.kill_switch ? "Resume Engine" : "Engage Kill-Switch"}
              </Btn>
            )}
          </div>
        )}

        <div className="flex flex-wrap items-end gap-2 pt-2 border-t border-border/40">
          <Field label="Signal Kind">
            <select
              className={`${inputCls} w-44`}
              value={tickKind}
              onChange={(e) => setTickKind(e.target.value)}
            >
              <option value="automation_failed">automation_failed</option>
              <option value="goal_stalled">goal_stalled</option>
              <option value="ProviderDegraded">ProviderDegraded</option>
              <option value="RoutineCandidate">RoutineCandidate</option>
              <option value="AnomalyDetected">AnomalyDetected</option>
            </select>
          </Field>
          <Field label="Strength">
            <select
              className={`${inputCls} w-28`}
              value={tickStrength}
              onChange={(e) => setTickStrength(e.target.value as "explicit" | "inferred")}
            >
              <option value="explicit">explicit</option>
              <option value="inferred">inferred</option>
            </select>
          </Field>
          <Field label="Signal Summary">
            <input
              className={`${inputCls} w-64`}
              value={tickSummary}
              onChange={(e) => setTickSummary(e.target.value)}
            />
          </Field>
          <Btn
            disabled={busy !== null || !tickSummary.trim()}
            onClick={() =>
              void act(
                "proactive-tick",
                "Signal evaluated through ProactiveEngine and dispatched to Kanban.",
                async () => {
                  await triggerProactiveTick({
                    kind: tickKind,
                    severity: "urgent",
                    summary: tickSummary,
                    detail: tickDetail,
                    strength: tickStrength,
                  });
                },
              )
            }
          >
            Emit Signal &amp; Dispatch Ticket
          </Btn>
        </div>
      </div>

      {/* Notification policy */}
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <h3 className="text-sm font-semibold">Notification policy</h3>
          <span className="text-[11px] text-muted-foreground">
            Quiet hours defer delivery; they never change candidate state or authorize actions.
          </span>
        </div>
        {resourceErrors["notification policy"] && (
          <ErrorBox message={`Notification policy unavailable: ${resourceErrors["notification policy"]}`} />
        )}
        {preferences ? (
          <>
            <div className="flex flex-wrap items-end gap-2">
              <label className="inline-flex items-center gap-2 text-xs">
                <input
                  type="checkbox"
                  checked={preferences.enabled}
                  onChange={(event) =>
                    setPreferences({ ...preferences, enabled: event.target.checked })
                  }
                />
                Notifications enabled
              </label>
              <Field label="Minimum priority">
                <input
                  type="number"
                  min={0}
                  max={100}
                  step={1}
                  className={`${inputCls} w-24`}
                  value={preferences.minimum_priority}
                  onChange={(event) =>
                    setPreferences({ ...preferences, minimum_priority: Number(event.target.value) })
                  }
                />
              </Field>
              <Field label="Quiet start">
                <input
                  type="time"
                  className={`${inputCls} w-32`}
                  value={preferences.quiet_start ?? ""}
                  onChange={(event) =>
                    setPreferences({
                      ...preferences,
                      quiet_start: event.target.value || null,
                      quiet_end: event.target.value ? preferences.quiet_end : null,
                    })
                  }
                />
              </Field>
              <Field label="Quiet end">
                <input
                  type="time"
                  className={`${inputCls} w-32`}
                  value={preferences.quiet_end ?? ""}
                  onChange={(event) =>
                    setPreferences({
                      ...preferences,
                      quiet_end: event.target.value || null,
                      quiet_start: event.target.value ? preferences.quiet_start : null,
                    })
                  }
                />
              </Field>
              <Field label="Timezone">
                <input
                  className={`${inputCls} w-40`}
                  placeholder="Asia/Kolkata"
                  value={preferences.timezone}
                  onChange={(event) => setPreferences({ ...preferences, timezone: event.target.value })}
                />
              </Field>
              <Btn
                disabled={busy !== null}
                onClick={() =>
                  void act("notification-preferences", "Notification policy saved.", async () => {
                    const saved = await saveNotificationPreferences(preferences);
                    if (saved) setPreferences(saved);
                  })
                }
              >
                Save policy
              </Btn>
            </div>
            <p className="text-[11px] text-muted-foreground">
              Last updated {when(preferences.updated_at)}
            </p>
          </>
        ) : !loaded ? (
          <p className="text-xs text-muted-foreground">Reading the notification policy…</p>
        ) : (
          !resourceErrors["notification policy"] && (
            <p className="text-xs text-muted-foreground">
              Notification policy is unavailable until the proactive SurrealDB API is connected.
            </p>
          )
        )}

        <h4 className="text-xs font-semibold pt-1">Delivery receipts</h4>
        {resourceErrors["notification receipts"] && (
          <ErrorBox message={`Notification receipts unavailable: ${resourceErrors["notification receipts"]}`} />
        )}
        {receipts.length === 0 ? (
          <p className="text-xs text-muted-foreground">
            No notifications queued. Outbox records appear after the proactive scheduler enqueues
            eligible candidates.
          </p>
        ) : (
          <ul className="space-y-1">
            {receipts.map((receipt) => (
              <li key={receipt.id} className="text-xs rounded-lg border border-border/50 px-2 py-1.5">
                <Badge tone={statusTone(receipt.state)}>{receipt.state}</Badge>{" "}
                {receipt.channel} · candidate <code>{receipt.candidate_id}</code> · available{" "}
                {when(receipt.available_at)}
                {receipt.last_error && (
                  <p className="text-[11px] text-destructive mt-1">{receipt.last_error}</p>
                )}
              </li>
            ))}
          </ul>
        )}
      </div>

      {/* Agenda */}
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-3">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <h3 className="text-sm font-semibold">Proactive agenda</h3>
          <label className="text-xs inline-flex items-center gap-2">
            View
            <select
              className={`${inputCls} w-32`}
              value={status}
              onChange={(event) => setStatus(event.target.value as ProactiveCandidateStatusFilter)}
            >
              {STATUS_FILTERS.map((value) => (
                <option key={value} value={value}>
                  {value}
                </option>
              ))}
            </select>
          </label>
        </div>

        {resourceErrors.agenda && <ErrorBox message={`Agenda unavailable: ${resourceErrors.agenda}`} />}
        {resourceErrors.metrics && <ErrorBox message={`Metrics unavailable: ${resourceErrors.metrics}`} />}

        {metricsView && (
          <div className="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-6 gap-2">
            {metricsView.map((entry) => (
              <StatCard key={entry.label} label={entry.label} value={String(entry.value)} />
            ))}
          </div>
        )}

        {!loaded ? (
          <SkeletonList rows={3} />
        ) : items.length === 0 ? (
          <EmptyState
            title="No candidates in this view"
            hint="An empty agenda means the server listed no candidates for this status — if the agenda could not be read, its error is shown above."
          />
        ) : (
          <div className="space-y-2">
            {items.map((item) => (
              <article key={item.id} className="rounded-xl border border-border/60 p-3 space-y-2">
                <div className="flex items-start justify-between gap-2 flex-wrap">
                  <div className="min-w-0">
                    <h4 className="text-sm font-semibold break-words">{item.title}</h4>
                    <p className="text-xs text-muted-foreground">{item.summary}</p>
                  </div>
                  <Badge tone={statusTone(item.status)}>{item.status}</Badge>
                </div>

                <div className="flex flex-wrap gap-3 text-[11px] text-muted-foreground">
                  <span>
                    Priority <strong>{item.priority.toFixed(1)}</strong>/100
                  </span>
                  <span>
                    Source <strong>{item.source}</strong>
                  </span>
                  <span>Expires {when(item.expires_at)}</span>
                </div>

                <details className="text-xs">
                  <summary className="cursor-pointer">Evidence and ranking</summary>
                  <Pre value={item.evidence} />
                  <p className="text-muted-foreground mt-1">{item.rationale}</p>
                  <p className="font-mono text-[10px] text-muted-foreground">
                    Key: {item.dedup_key} · Last seen: {item.last_seen_at}
                  </p>
                </details>

                {item.goal_id && (
                  <p className="text-[11px] text-muted-foreground">
                    Related goal: <code>{item.goal_id}</code>
                  </p>
                )}
                {item.promoted_goal_id && (
                  <p className="text-[11px] text-muted-foreground">
                    Promoted draft: <code>{item.promoted_goal_id}</code>
                  </p>
                )}
                {item.promoted_goal_id && (
                  <Btn variant="ghost" onClick={() => void toggleGoalEvents(item)}>
                    {goalEvents[item.promoted_goal_id] ? "Hide goal audit" : "Goal audit"}
                  </Btn>
                )}
                {item.promoted_goal_id && goalEvents[item.promoted_goal_id] && (
                  <ol className="space-y-1">
                    {goalEvents[item.promoted_goal_id]?.map((entry) => (
                      <li key={entry.id} className="text-[11px] rounded-lg border border-border/50 px-2 py-1">
                        <strong>{entry.kind}</strong> · #{entry.sequence} ·{" "}
                        {entry.from_state ?? "—"} → {entry.to_state ?? "—"}
                        <span className="text-muted-foreground"> · {when(entry.created_at)}</span>
                        <Pre value={entry.detail} />
                      </li>
                    ))}
                  </ol>
                )}

                <div className="flex flex-wrap gap-1.5">
                  {(
                    [
                      ["useful", "Useful"],
                      ["not_useful", "Not useful"],
                      ["false_positive", "False positive"],
                    ] as const
                  ).map(([kind, label]) => (
                    <Btn
                      key={kind}
                      variant="ghost"
                      disabled={busy !== null}
                      onClick={() => void act(item.id, `Feedback recorded: ${label.toLowerCase()}.`, async () => {
                        await recordOutcome(item.id, kind);
                        setOutcomes((current) => {
                          const next = { ...current };
                          delete next[item.id];
                          return next;
                        });
                      })}
                    >
                      {label}
                    </Btn>
                  ))}

                  {item.status === "proposed" && (
                    <>
                      <Btn
                        disabled={busy !== null}
                        onClick={() =>
                          void act(item.id, "Candidate accepted. Promote it to create a draft goal.", () =>
                            candidateDecision(item.id, "accept"),
                          )
                        }
                      >
                        Accept
                      </Btn>
                      <Btn
                        variant="ghost"
                        disabled={busy !== null}
                        onClick={() =>
                          void act(item.id, "Candidate snoozed for one day.", () =>
                            candidateDecision(item.id, "snooze", {
                              snoozed_until: new Date(Date.now() + 86_400_000).toISOString(),
                            }),
                          )
                        }
                      >
                        Snooze 1 day
                      </Btn>
                      <Btn
                        variant="ghost"
                        disabled={busy !== null}
                        onClick={() =>
                          void act(item.id, "Candidate dismissed.", () =>
                            candidateDecision(item.id, "dismiss"),
                          )
                        }
                      >
                        Dismiss
                      </Btn>
                    </>
                  )}

                  {item.status === "accepted" && (
                    <>
                      <Btn
                        disabled={busy !== null}
                        onClick={() =>
                          void act(item.id, "Draft goal created from the candidate.", () =>
                            promoteCandidate(item.id, false),
                          )
                        }
                      >
                        Create draft goal
                      </Btn>
                      <Btn
                        variant="ghost"
                        disabled={busy !== null}
                        onClick={() =>
                          void act(item.id, "Draft goal and plan created.", () =>
                            promoteCandidate(item.id, true),
                          )
                        }
                      >
                        Create goal and draft plan
                      </Btn>
                      {item.promoted_goal_id && (
                        <Btn variant="ghost" disabled={busy !== null} onClick={() => void reviewPlan(item)}>
                          Review plan digest
                        </Btn>
                      )}
                      {planDigests[item.id] && (
                        <div className="w-full rounded-xl border border-border/60 bg-muted/30 p-2 space-y-1">
                          <p className="text-[11px] text-muted-foreground">
                            Current plan digest: <code>{planDigests[item.id]}</code>. Approval applies
                            only to this persisted plan and task graph.
                          </p>
                          {planBudgets[item.id] && (
                            <p className="text-[11px] text-muted-foreground">
                              Execution budget: <code>{JSON.stringify(planBudgets[item.id])}</code>
                            </p>
                          )}
                          {planPreviews[item.id] && (
                            <details className="text-[11px]">
                              <summary className="cursor-pointer">
                                Reviewed task graph ({planPreviews[item.id].tasks.length} tasks)
                              </summary>
                              <ol className="mt-1 space-y-1">
                                {planPreviews[item.id].tasks.map((task) => (
                                  <li key={task.id} className="rounded-lg border border-border/50 px-2 py-1">
                                    <div className="flex flex-wrap items-center justify-between gap-1.5">
                                      <span>
                                        <strong>{task.title}</strong> · {task.role ?? "general"} · priority{" "}
                                        {task.priority}
                                      </span>
                                      {confirmingTask === task.id ? (
                                        <span className="flex items-center gap-1">
                                          <button
                                            type="button"
                                            disabled={busy !== null}
                                            onClick={() => void removeTask(item, task)}
                                            className="rounded-md border border-destructive/40 px-1.5 py-0.5 text-[10px] text-destructive hover:bg-destructive/10 disabled:opacity-50"
                                          >
                                            {busy === `task:${task.id}` ? "Deleting…" : "Confirm delete"}
                                          </button>
                                          <button
                                            type="button"
                                            disabled={busy !== null}
                                            onClick={() => setConfirmingTask(null)}
                                            className="rounded-md border border-border/60 px-1.5 py-0.5 text-[10px] hover:bg-muted/40 disabled:opacity-50"
                                          >
                                            Keep
                                          </button>
                                        </span>
                                      ) : (
                                        <button
                                          type="button"
                                          disabled={busy !== null}
                                          onClick={() => setConfirmingTask(task.id)}
                                          className="rounded-md border border-border/60 px-1.5 py-0.5 text-[10px] text-muted-foreground hover:bg-muted/40 hover:text-destructive disabled:opacity-50"
                                          title="Delete this task from the goal's plan (children are detached, the goal stays)"
                                        >
                                          Delete
                                        </button>
                                      )}
                                    </div>
                                    <p className="text-muted-foreground">
                                      {task.acceptance ?? "No acceptance criteria"}
                                    </p>
                                  </li>
                                ))}
                              </ol>
                              <Pre value={planPreviews[item.id].workflow} />
                            </details>
                          )}
                          {!approvedPlans[item.id] ? (
                            <Btn
                              disabled={busy !== null}
                              onClick={() =>
                                void act(item.id, "This exact plan is approved. Activation is a separate decision.", async () => {
                                  await approvePlan(item.id, item.promoted_goal_id!, planDigests[item.id]);
                                  setApprovedPlans((current) => ({ ...current, [item.id]: true }));
                                })
                              }
                            >
                              Approve this exact plan
                            </Btn>
                          ) : (
                            <Btn
                              disabled={busy !== null}
                              onClick={() =>
                                void act(
                                  item.id,
                                  `Approved plan activated under its reviewed limits: ${JSON.stringify(
                                    planBudgets[item.id],
                                  )}. Task execution is now eligible under the existing policy gates.`,
                                  () => activatePlan(item.id, item.promoted_goal_id!, planDigests[item.id]),
                                )
                              }
                            >
                              Activate approved plan
                            </Btn>
                          )}
                        </div>
                      )}
                      <Btn
                        variant="ghost"
                        disabled={busy !== null}
                        onClick={() =>
                          void act(item.id, "Candidate marked complete.", () =>
                            candidateDecision(item.id, "complete"),
                          )
                        }
                      >
                        Mark complete
                      </Btn>
                      <Btn
                        variant="ghost"
                        disabled={busy !== null}
                        onClick={() =>
                          void act(item.id, "Candidate dismissed.", () =>
                            candidateDecision(item.id, "dismiss"),
                          )
                        }
                      >
                        Dismiss
                      </Btn>
                    </>
                  )}

                  {item.status === "snoozed" && (
                    <Btn
                      disabled={busy !== null}
                      onClick={() =>
                        void act(item.id, "Candidate returned to the agenda.", () =>
                          candidateDecision(item.id, "unsnooze"),
                        )
                      }
                    >
                      Unsnooze
                    </Btn>
                  )}

                  <Btn variant="ghost" onClick={() => void toggleEvents(item)}>
                    {events[item.id] ? "Hide history" : "History"}
                  </Btn>
                  <Btn variant="ghost" onClick={() => void toggleOutcomes(item)}>
                    {outcomes[item.id] ? "Hide feedback" : "Feedback"}
                  </Btn>
                </div>

                {outcomes[item.id] && (
                  <ul className="space-y-1">
                    {outcomes[item.id]?.map((outcome) => (
                      <li key={outcome.id} className="text-[11px] text-muted-foreground">
                        <strong>{outcome.kind}</strong> · {outcome.source} · {when(outcome.created_at)}
                      </li>
                    ))}
                  </ul>
                )}

                {events[item.id] && (
                  <ol className="space-y-1">
                    {events[item.id]?.map((entry) => (
                      <li key={entry.id} className="text-[11px] rounded-lg border border-border/50 px-2 py-1">
                        <strong>{entry.event_type}</strong>{" "}
                        {entry.from_status ? `${entry.from_status} → ` : ""}
                        {entry.to_status ?? ""}
                        <span className="text-muted-foreground"> · {when(entry.created_at)}</span>
                        <Pre value={entry.details} />
                      </li>
                    ))}
                  </ol>
                )}
              </article>
            ))}
          </div>
        )}
      </div>

      {/* Signal inbox */}
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div>
            <h3 className="text-sm font-semibold">Signal processing</h3>
            <p className="text-[11px] text-muted-foreground">
              Durable SurrealDB inbox state. Failed signals keep a bounded diagnostic and can be
              replayed after review.
            </p>
          </div>
          <Btn variant="ghost" disabled={busy !== null} onClick={() => void load()}>
            Refresh
          </Btn>
        </div>
        {resourceErrors.signals && <ErrorBox message={`Signal inbox unavailable: ${resourceErrors.signals}`} />}
        {signals.length === 0 ? (
          <p className="text-xs text-muted-foreground">No durable signals have been received.</p>
        ) : (
          <div className="space-y-2">
            {signals.map((signal) => (
              <article key={signal.id} className="rounded-xl border border-border/60 p-2.5 space-y-1">
                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <strong className="text-xs">
                    {signal.source} · {signal.source_event_id}
                  </strong>
                  <Badge tone={statusTone(signal.status)}>{signal.status}</Badge>
                </div>
                <p className="font-mono text-[10px] text-muted-foreground">
                  {signal.id} · attempts: {signal.attempts} · retry cycles: {signal.retry_cycles}/3 ·
                  updated: {when(signal.updated_at)}
                </p>
                {signal.last_error && <Pre value={signal.last_error} />}
                <div className="flex flex-wrap gap-1.5">
                  {signal.status === "dead" && signal.retry_cycles < 3 && (
                    <Btn
                      disabled={busy !== null}
                      onClick={() =>
                        void act(signal.id, "Signal queued for another attempt.", () =>
                          retrySignal(signal.id),
                        )
                      }
                    >
                      Retry signal
                    </Btn>
                  )}
                  <Btn variant="ghost" onClick={() => void toggleSignalEvents(signal)}>
                    {signalEvents[signal.id] ? "Hide history" : "Signal history"}
                  </Btn>
                </div>
                {signalEvents[signal.id] && (
                  <ol className="space-y-1">
                    {signalEvents[signal.id]?.map((event) => (
                      <li key={event.id} className="text-[11px] rounded-lg border border-border/50 px-2 py-1">
                        <strong>{event.event_type}</strong>
                        <span className="text-muted-foreground"> · {when(event.created_at)}</span>
                        <Pre value={event.details} />
                      </li>
                    ))}
                  </ol>
                )}
              </article>
            ))}
          </div>
        )}
      </div>

      {/* Record a proposal */}
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <h3 className="text-sm font-semibold">Record a proposal</h3>
        <p className="text-[11px] text-muted-foreground">
          This creates a review item only. Supply a stable key so repeat signals refresh the same
          candidate.
        </p>
        <div className="grid gap-2 sm:grid-cols-3">
          <Field label="Title">
            <input className={inputCls} value={title} onChange={(event) => setTitle(event.target.value)} />
          </Field>
          <Field label="Stable deduplication key">
            <input className={inputCls} value={dedupKey} onChange={(event) => setDedupKey(event.target.value)} />
          </Field>
          <Field label="Source">
            <input className={inputCls} value={source} onChange={(event) => setSource(event.target.value)} />
          </Field>
        </div>
        <Field label="Why should this be reviewed?">
          <textarea
            className={`${inputCls} min-h-16`}
            value={summary}
            onChange={(event) => setSummary(event.target.value)}
          />
        </Field>
        <Field label="Evidence (JSON)" hint="Stored verbatim with the candidate and shown on the card.">
          <textarea
            className={`${inputCls} min-h-20 font-mono`}
            aria-label="Evidence JSON"
            value={evidence}
            onChange={(event) => setEvidence(event.target.value)}
          />
        </Field>
        <div className="flex items-center gap-2 flex-wrap">
          <Btn
            disabled={busy !== null || !title.trim() || !summary.trim() || !dedupKey.trim()}
            onClick={() => void addToAgenda()}
          >
            Add to agenda
          </Btn>
          <span className="text-[11px] text-muted-foreground">
            Invalid or unavailable data stays visible as an error; it is never treated as an
            empty-success state.
          </span>
        </div>
      </div>
    </Section>
  );
}
