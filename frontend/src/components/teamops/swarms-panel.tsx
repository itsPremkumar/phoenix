"use client";

import { Network, Play, Send } from "lucide-react";
import { useCallback, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { StateBoundary } from "@/components/patterns";
import { OpsCard, type ReadErrorMap, rowStamp, swarmActions } from "@/components/teamops/shared";
import { Badge, Btn, EmptyState, ErrorBox, Field, inputCls, SkeletonList } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  type SwarmStructureView,
  swarmModeBadge,
  swarmStructureView,
  swarmTelemetryView,
} from "@/lib/swarm-structure-view";
import { fetchRunTasks, type RunTasksProjection } from "@/lib/tasks";
import {
  createSwarm,
  isRestartRecoverable,
  publishSwarmMessage,
  SWARM_MESSAGE_WINDOW,
  type Swarm,
  type SwarmAction,
  type SwarmCostProjection,
  type SwarmMessage,
  swarmAction,
  swarmDetails,
  swarmEvents,
  swarmLeader,
  swarmMessages,
  swarmMetrics,
  swarmProgress,
  swarmProgressLabel,
  type WorkerFleet,
} from "@/lib/teamops";
import { swarmProgressView } from "@/lib/teamops-progress";
import { absoluteStamp } from "@/lib/time";

/** The Swarms subtab: plan creation, the swarm list, and each swarm's
 * structure panel and blackboard. */
export function SwarmsPanel(props: {
  loading: boolean;
  readErrors: ReadErrorMap;
  load: () => Promise<void>;
  act: (fn: () => Promise<void>, ok?: string) => Promise<void>;
  setError: (value: string | null) => void;
  swarms: Swarm[];
  workerFleet: WorkerFleet | null;
}) {
  const { loading, readErrors, load, act, setError, swarms, workerFleet } = props;
  const [swarmObjective, setSwarmObjective] = useState("");
  const [swarmItemsInput, setSwarmItemsInput] = useState("");
  const [swarmMode, setSwarmMode] = useState("auto");
  const [swarmConcurrency, setSwarmConcurrency] = useState(4);
  const [lastSwarmProjection, setLastSwarmProjection] = useState<{
    goal: string;
    projection: SwarmCostProjection | null;
  } | null>(null);
  const [openSwarmBoard, setOpenSwarmBoard] = useState<string | null>(null);
  /**
   * Which swarm's structure panel is open.
   *
   * This panel exists because the data was already on the wire and unread:
   * `swarmDetails()` and `swarmMetrics()` were exported from `lib/teamops.ts`
   * with **no importer anywhere**, so a swarm rendered as one line of aggregate
   * counters. The task DAG, the assigned workers, the elected leader and the
   * event log were all being fetched by nobody.
   */
  const [openSwarmStructure, setOpenSwarmStructure] = useState<string | null>(null);
  /**
   * Swarm whose lifecycle request is in flight.
   *
   * `swarmAction` had no guard at all: every verb was `onClick={() => act(…)}`
   * against a plain `Btn`, which disables only on an empty draft it never
   * had. `POST /swarms/{id}/run-async` starts a background runner and
   * `POST /swarms/{id}/step` advances one scheduler tick, so a double-click
   * on "Run" started a second runner and on "Step" advanced the DAG twice —
   * on the one surface whose job is running many agents at once. One request
   * at a time: this names the acting swarm for its own label, and every
   * swarm's verbs disable while it is set because the guard refuses them.
   */
  const [busySwarm, setBusySwarm] = useState<string | null>(null);

  const submitSwarmPlan = () => {
    const goal = swarmObjective.trim();
    if (!goal) return;
    const items = swarmItemsInput
      .split(/\r?\n/)
      .map((item) => item.trim())
      .filter(Boolean);
    if (items.length > 1000) {
      setError("A swarm can contain at most 1,000 work items.");
      return;
    }
    return act(async () => {
      const projection = await createSwarm(goal, {
        mode: swarmMode,
        maxConcurrency: swarmConcurrency,
        ...(items.length ? { items } : {}),
        // Map/reduce adds one gather task after the item workers.
        ...(items.length ? { maxTasks: Math.max(256, items.length + 1) } : {}),
      });
      setLastSwarmProjection({ goal, projection });
      setSwarmObjective("");
      setSwarmItemsInput("");
    }, "Swarm plan created. Use Run to start execution.");
  };

  /**
   * One swarm lifecycle verb, with the control disabled for the round trip.
   *
   * The re-read happens in `finally`, so a failed press still leaves the row in
   * its real state and the control usable again — the busy flag is a UI lock,
   * not a claim that anything succeeded.
   */
  const runSwarmAction = async (
    id: string,
    action: SwarmAction,
    body: Record<string, unknown> = {},
  ) => {
    if (busySwarm) return;
    setBusySwarm(id);
    setError(null);
    try {
      await swarmAction(id, action, body);
      await load();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusySwarm(null);
    }
  };

  return (
    <div role="tabpanel" aria-label="Swarms" className="space-y-3 focus-visible:outline-none">
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <Field
          label="Create a swarm plan"
          hint="Create a bounded DAG, then run it explicitly when you are ready."
        >
          <div className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_auto_auto_auto]">
            <input
              value={swarmObjective}
              onChange={(e) => setSwarmObjective(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void submitSwarmPlan();
              }}
              placeholder="Objective…"
              className={inputCls}
              aria-label="Swarm objective"
            />
            <label className="sr-only" htmlFor="swarm-mode">
              Swarm coordination mode
            </label>
            <select
              id="swarm-mode"
              aria-label="Swarm coordination mode"
              title="Choose the swarm topology; Auto routes from the goal and task graph"
              value={swarmMode}
              onChange={(event) => setSwarmMode(event.target.value)}
              className={inputCls}
            >
              {SWARM_MODES.map(([value, label]) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
            <label className="sr-only" htmlFor="swarm-concurrency">
              Maximum concurrent swarm tasks
            </label>
            <input
              id="swarm-concurrency"
              type="number"
              min={1}
              max={16}
              value={swarmConcurrency}
              aria-label="Maximum concurrent swarm tasks; current server ceiling is 16"
              title="Requested active task ceiling. The current Phoenix storage contract caps each swarm at 16 concurrent tasks; graph width, provider capacity and budget may lower actual parallelism."
              onChange={(event) => {
                const value = Number(event.target.value);
                if (Number.isInteger(value) && value >= 1 && value <= 16)
                  setSwarmConcurrency(value);
              }}
              className={inputCls}
            />
            <Btn onClick={() => void submitSwarmPlan()} disabled={!swarmObjective.trim()}>
              <Play className="size-3.5" /> Create plan
            </Btn>
          </div>
          <details className="mt-2 text-xs text-muted-foreground">
            <summary className="cursor-pointer">Optional fan-out work items</summary>
            <label className="mt-2 block" htmlFor="swarm-items">
              Add one independent work item per line (up to 1,000). Map–Reduce creates a gather task
              after the workers.
            </label>
            <textarea
              id="swarm-items"
              value={swarmItemsInput}
              onChange={(event) => setSwarmItemsInput(event.target.value)}
              rows={4}
              maxLength={1_000_000}
              placeholder="Item 1\nItem 2\nItem 3"
              className={`${inputCls} mt-1 w-full font-mono`}
            />
            <p>
              {
                swarmItemsInput
                  .split(/\r?\n/)
                  .map((item) => item.trim())
                  .filter(Boolean).length
              }{" "}
              / 1,000 work items · Requested concurrency is a ceiling; task graph width,
              runtime/provider limits and budget determine actual parallelism.
            </p>
          </details>
          {lastSwarmProjection && (
            <div
              className="mt-3 rounded-lg border border-border/60 bg-muted/30 p-3 text-xs"
              aria-live="polite"
            >
              <p className="font-semibold">Pre-run estimate · {lastSwarmProjection.goal}</p>
              {lastSwarmProjection.projection ? (
                <>
                  <p className="mt-1 text-muted-foreground">
                    Predicted critical path{" "}
                    {lastSwarmProjection.projection.projected_wall_seconds.toFixed(1)}s
                    {lastSwarmProjection.projection.wall_budget_seconds === null
                      ? " · no wall-clock ceiling was set"
                      : ` · ${lastSwarmProjection.projection.wall_budget_seconds.toFixed(1)}s wall-clock ceiling`}
                    {lastSwarmProjection.projection.estimated_speedup === null
                      ? " · speedup not reported"
                      : ` · estimated speedup ${lastSwarmProjection.projection.estimated_speedup.toFixed(2)}×`}
                  </p>
                  <p className="mt-1 text-muted-foreground">
                    Tokens {lastSwarmProjection.projection.projected_tokens ?? "not estimated"}
                    {" · "}
                    Tool calls{" "}
                    {lastSwarmProjection.projection.projected_tool_calls ?? "not estimated"}
                    {" · "}
                    {lastSwarmProjection.projection.estimate_method}
                  </p>
                </>
              ) : (
                <p className="mt-1 text-agent-status-attention">
                  The Gateway did not return a pre-run cost projection.
                </p>
              )}
            </div>
          )}
        </Field>
      </div>
      <OpsCard
        id="teamops-swarm-list"
        title="Swarm plans"
        description="Each plan keeps its own lifecycle, structure panel and blackboard."
        icon={<Network className="size-4" />}
      >
        {loading ? (
          <SkeletonList rows={3} />
        ) : readErrors.swarms ? (
          <ErrorBox
            message={`Swarms could not be read — this is a fetch failure, not an empty swarm list. (${readErrors.swarms})`}
            onRetry={() => void load()}
          />
        ) : swarms.length === 0 ? (
          <EmptyState
            title="No swarms"
            hint="Create a bounded plan above, then run it when ready."
          />
        ) : (
          swarms.map((s) => {
            const p = swarmProgress(s.progress);
            const progress = swarmProgressView(s.progress);
            // "several agents working at the same time" is the whole point of
            // this surface, so a lifecycle press is disabled for the round
            // trip. `run-async` and `step` are the two that are not
            // idempotent: a second press inside the request window starts a
            // second background runner / advances the DAG a second tick.
            // The guard allows one request at a time, so every swarm's verbs
            // are locked while one is in flight; only the acting one says so.
            const busy = busySwarm === s.id;
            const locked = busySwarm !== null;
            return (
              <div key={s.id} className="rounded-xl border border-border/60 bg-card px-4 py-2.5">
                <div className="flex items-center gap-2 flex-wrap">
                  <p
                    className="text-xs font-mono flex-1 min-w-32 break-all"
                    title={s.id || undefined}
                  >
                    {s.id ? s.id : "id not reported by the server"}
                  </p>
                  <Badge tone={s.status === "running" ? "blue" : "gray"}>
                    {s.status || "status not reported"}
                  </Badge>
                  {s.mode && <Badge tone="gray">{s.mode}</Badge>}
                </div>
                {s.objective ? (
                  <p className="text-xs text-muted-foreground mt-1 line-clamp-2">{s.objective}</p>
                ) : (
                  <p className="text-xs text-muted-foreground mt-1">
                    Objective not reported by the server.
                  </p>
                )}
                <p className="mt-1 text-xs text-muted-foreground">
                  Configured task concurrency ceiling: {s.maxConcurrency ?? "not reported"}
                  {" · "}Roster limit: {s.memberLimit ?? "not reported"} member profiles
                  {" · connected worker count is not reported here"}
                </p>
                {/* Every counter the server reported, each naming its own
                    absence, plus the ratio. The bar alone used to carry the
                    only numbers, in an aria-label nobody reads. */}
                <div className="mt-2">
                  <div
                    className="h-1.5 overflow-hidden rounded-full bg-muted"
                    aria-hidden="true"
                    data-swarm-progress={progress.fraction === null ? "not-reported" : "measured"}
                  >
                    {progress.fraction !== null && (
                      <div
                        className="h-full rounded-full bg-primary transition-all"
                        style={{ width: `${progress.fraction}%` }}
                      />
                    )}
                  </div>
                  <progress
                    className="sr-only"
                    value={progress.fraction === null ? undefined : Math.round(progress.fraction)}
                    max={100}
                    aria-label={swarmProgressLabel(p)}
                    aria-valuetext={progress.label}
                  />
                  <p className="text-xs text-muted-foreground mt-1">
                    {p.measured
                      ? `${p.completed.note} of ${p.total.note} tasks complete`
                      : "Task progress not reported by the server."}
                    {" · "}running {p.running.note}
                    {" · "}pending {p.pending.note}
                    {p.failed.count !== null && p.failed.count > 0 && (
                      <>
                        {" · "}failed {p.failed.note}
                      </>
                    )}
                    {p.cancelled.count !== null && p.cancelled.count > 0 && (
                      <>
                        {" · "}cancelled {p.cancelled.note}
                      </>
                    )}
                  </p>
                </div>
                {s.terminalReason && (
                  <p className="text-xs text-muted-foreground mt-1">
                    Stopped because: {s.terminalReason}
                  </p>
                )}
                {isRestartRecoverable(s) && (
                  <p className="text-xs text-agent-status-attention mt-1" data-swarm-recovered-row>
                    Recovered after a process restart — work was requeued with fresh leases; Resume
                    continues it, Abandon cancels it with that reason recorded.
                  </p>
                )}
                <div className="flex gap-2 mt-2 flex-wrap">
                  <Btn
                    variant="ghost"
                    onClick={() => setOpenSwarmStructure((cur) => (cur === s.id ? null : s.id))}
                    aria-expanded={openSwarmStructure === s.id}
                  >
                    Structure
                  </Btn>
                  <Btn
                    variant="ghost"
                    onClick={() => setOpenSwarmBoard((cur) => (cur === s.id ? null : s.id))}
                    aria-expanded={openSwarmBoard === s.id}
                  >
                    Blackboard
                  </Btn>
                  {isRestartRecoverable(s) && (
                    <Btn
                      variant="ghost"
                      disabled={locked}
                      title={
                        locked
                          ? "A swarm request is still in flight"
                          : "Cancel this recovered swarm; the reason is recorded on the plan"
                      }
                      onClick={() =>
                        void runSwarmAction(s.id, "cancel", { reason: "abandoned_after_restart" })
                      }
                    >
                      Abandon
                    </Btn>
                  )}
                  {swarmActions(s.status).map((a) => (
                    <Btn
                      key={a}
                      variant="ghost"
                      disabled={locked}
                      title={
                        busy
                          ? `A ${SWARM_ACTION_LABEL[a].toLowerCase()} request for this swarm is still in flight`
                          : locked
                            ? "Another swarm's request is still in flight"
                            : undefined
                      }
                      onClick={() => void runSwarmAction(s.id, a)}
                    >
                      {busy ? "Working…" : SWARM_ACTION_LABEL[a]}
                    </Btn>
                  ))}
                </div>
                {openSwarmBoard === s.id && (
                  <SwarmMessagesPanel
                    swarmId={s.id}
                    bots={(workerFleet?.workers ?? []).map((worker) => ({
                      id: worker.id,
                      name: worker.name,
                    }))}
                  />
                )}
                {openSwarmStructure === s.id && <SwarmStructurePanel swarmId={s.id} />}
              </div>
            );
          })
        )}
      </OpsCard>
    </div>
  );
}

const SWARM_MODES = [
  ["auto", "Auto · route from the goal and measured task graph"],
  ["parallel", "Parallel · independent tasks run together"],
  ["map_reduce", "Map–Reduce · split inputs, then combine results"],
  ["scatter_gather", "Scatter–Gather · broad exploration with a collection phase"],
  ["hierarchical", "Hierarchical · delegate planning through task levels"],
  ["debate", "Debate · independent positions challenge one another"],
  ["ensemble", "Ensemble · independent solutions feed a synthesis"],
  ["coding_worktree", "Coding Worktree · isolate coding workers in worktrees"],
  ["read_fanout", "Read Fanout · parallel read-only exploration"],
  ["critical_path_split", "Critical Path Split · shorten the longest dependency chain"],
] as const;

/**
 * Button caption per lifecycle verb. The verbs themselves are the Gateway's
 * route segments and are owned by lib/teamops; only the caption is a UI
 * concern, so it is mapped here.
 */
const SWARM_ACTION_LABEL: Record<SwarmAction, string> = {
  "run-async": "Run",
  step: "Step",
  pause: "Pause",
  resume: "Resume",
  cancel: "Cancel",
};

/**
 * The swarm blackboard (GET /api/swarms/{swarm_id}/messages) plus a composer
 * (POST …/messages).
 *
 * A FAILED read is its own state. The empty state may only be shown for a read
 * that actually succeeded and returned no messages — otherwise an unreachable
 * or renamed route would render as "this swarm has posted nothing", which is a
 * lie about a feature the operator cannot use.
 */
/**
 * One swarm's structure: the task DAG, who is working, who leads, and what
 * happened.
 *
 * The three reads are independent and each can fail alone, so each renders its
 * own reason. A failed detail read must never look like a swarm with no tasks —
 * those are opposite claims, and this is the surface where a reader is trying to
 * find out whether the swarm is actually working.
 */
function SwarmStructurePanel(props: { swarmId: string }) {
  const [view, setView] = useState<SwarmStructureView | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [eventsError, setEventsError] = useState<string | null>(null);
  const [metricsError, setMetricsError] = useState<string | null>(null);
  const [telemetry, setTelemetry] = useState<ReturnType<typeof swarmTelemetryView> | null>(null);
  const [modeBadge, setModeBadge] = useState<ReturnType<typeof swarmModeBadge> | null>(null);
  const [runId, setRunId] = useState<string | null>(null);
  const [runTasks, setRunTasks] = useState<RunTasksProjection | null>(null);
  const [runTasksError, setRunTasksError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    // All reads start together and settle independently. `Promise.allSettled`
    // rather than `all`, because a swarm whose event log 404s still has a DAG
    // worth showing.
    // The leader is its own route: the metrics payload carries no election
    // block, so "no leader reported" from it alone was a claim about a read
    // that never happened.
    const [detail, events, metrics, leader] = await Promise.allSettled([
      swarmDetails(props.swarmId),
      swarmEvents(props.swarmId),
      swarmMetrics(props.swarmId),
      swarmLeader(props.swarmId),
    ]);
    setDetailError(detail.status === "rejected" ? errMsg(detail.reason) : null);
    setEventsError(events.status === "rejected" ? errMsg(events.reason) : null);
    setMetricsError(metrics.status === "rejected" ? errMsg(metrics.reason) : null);
    setTelemetry(metrics.status === "fulfilled" ? swarmTelemetryView(metrics.value) : null);
    if (detail.status === "fulfilled") {
      // The detail read succeeded; whether the Gateway reported a topology is
      // the badge's own disclosure ("not reported" is the honest gray). On a
      // rejected refresh the previously measured badge stays visible, like the
      // other reads.
      const root = (detail.value ?? {}) as Record<string, unknown>;
      setModeBadge(swarmModeBadge(root["mode"]));
      // A plan correlated to a run (Bot Mode 1.x) also gets the run's whole
      // task projection — the one read the graph plane and Team Ops share.
      // It is a separate request settling on its own: a swarm whose run
      // projection fails still has a DAG worth showing.
      const correlated =
        typeof root["run_id"] === "string" && root["run_id"] ? root["run_id"] : null;
      setRunId(correlated);
      if (correlated) {
        const forRun = correlated;
        fetchRunTasks(forRun)
          .then((projection) => setRunTasks(projection))
          .catch((err: unknown) => setRunTasksError(errMsg(err)));
      } else {
        setRunTasks(null);
        setRunTasksError(null);
      }
    }
    setView(
      swarmStructureView(
        detail.status === "fulfilled" ? detail.value : undefined,
        // `undefined` (not `[]`) on failure, so the view reports "could not be
        // read" instead of "the server reported no events".
        events.status === "fulfilled" ? events.value : undefined,
        leader.status === "fulfilled"
          ? { leader: leader.value.leader, error: null }
          : { leader: null, error: errMsg(leader.reason) },
      ),
    );
    setLoading(false);
  }, [props.swarmId]);

  useInitialLoad(load);

  if (loading) {
    return (
      <div className="mt-2 pt-2 border-t border-border/50">
        <SkeletonList rows={3} />
      </div>
    );
  }

  return (
    <div className="mt-2 pt-2 border-t border-border/50 space-y-3">
      {detailError && (
        <ErrorBox
          message={`This swarm's structure could not be read — the DAG below is empty because the read failed, not because the plan has no tasks. (${detailError})`}
          onRetry={() => void load()}
        />
      )}
      {eventsError && (
        <ErrorBox
          message={`This swarm's event log could not be read, so no timeline is shown. (${eventsError})`}
          onRetry={() => void load()}
        />
      )}
      {metricsError && (
        <ErrorBox
          message={`This swarm's measured telemetry could not be read. (${metricsError})`}
          onRetry={() => void load()}
        />
      )}

      {modeBadge && (
        <div className="rounded-lg border border-border/50 px-2.5 py-2" aria-live="polite">
          <p className="text-xs font-semibold">
            {modeBadge.mode ? (
              <>
                Topology: <span className="font-mono">{modeBadge.mode}</span> · {modeBadge.label}
              </>
            ) : (
              modeBadge.label
            )}
          </p>
          <p className="text-xs text-muted-foreground">{modeBadge.note}</p>
        </div>
      )}

      {telemetry && (
        <div className="rounded-lg border border-border/50 px-2.5 py-2 space-y-1">
          <p className="text-xs font-semibold">Measured execution signals</p>
          <p className="text-xs text-muted-foreground">Parallelism: {telemetry.parallelism}</p>
          <p className="text-xs text-muted-foreground">
            Meaningful completion: {telemetry.completion}
          </p>
          <p className="text-xs text-muted-foreground">
            Advisory risks:{" "}
            {telemetry.riskSignals.length > 0 ? telemetry.riskSignals.join(", ") : "none reported"}
          </p>
          <p className="text-xs text-muted-foreground">{telemetry.note}</p>
        </div>
      )}

      {runId && (
        <p className="text-xs text-muted-foreground" data-panel="run-tasks">
          <span className="font-medium text-foreground">Run tasks ({runId}): </span>
          {runTasksError ? (
            <span className="text-destructive">
              could not be read ({runTasksError}); this is not a zero-task answer.
            </span>
          ) : runTasks ? (
            <>
              {runTasks.count === 0
                ? "0 — every engine read clean and reported none."
                : `${runTasks.count} in the neutral contract (${Object.entries(runTasks.engines)
                    .map(([engine, count]) => `${engine} ${count}`)
                    .join(", ")}).`}
              {Object.entries(runTasks.engine_errors).map(([engine, reason]) => (
                <span key={engine} className="text-destructive">
                  {" "}
                  {engine} could not be read ({reason}).
                </span>
              ))}
            </>
          ) : (
            "reading…"
          )}
        </p>
      )}

      {view && (
        <>
          <div className="flex flex-wrap gap-3 text-xs">
            <span className="text-muted-foreground">
              leader{" "}
              {view.leader.leader ? (
                <span className="text-foreground font-medium">{view.leader.leader}</span>
              ) : (
                view.leader.note
              )}
              {view.leader.score !== null && (
                <span className="text-muted-foreground"> · score {view.leader.score}</span>
              )}
            </span>
            <span className="text-muted-foreground">
              {view.team.note
                ? view.team.note
                : `team: ${view.team.assigned} assigned · ${view.team.unassigned} unassigned`}
            </span>
            <span className="text-muted-foreground">
              {view.eventReadNote ?? `${view.events.length} event(s)`}
            </span>
          </div>
          {view.leader.method && (
            <p className="text-xs text-muted-foreground">
              elected by {view.leader.method}
              {view.leader.reason ? ` — ${view.leader.reason}` : ""}
            </p>
          )}

          <div className="space-y-1.5">
            <p className="text-xs font-semibold">Tasks ({view.tasks.length})</p>
            {view.taskReadNote && (
              <p className="text-xs text-muted-foreground">{view.taskReadNote}</p>
            )}
            {view.tasks.map((t) => (
              <div
                key={t.taskId}
                className="rounded-lg border border-border/50 px-2.5 py-2 space-y-1"
              >
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="text-xs font-mono">{t.taskId}</span>
                  <Badge tone={t.stateTone}>{t.state ?? "state not reported"}</Badge>
                  {t.workerType && <Badge tone="gray">{t.workerType}</Badge>}
                  <span className="text-xs text-muted-foreground">
                    {t.worker ? `worker ${t.worker}` : t.workerNote}
                  </span>
                </div>
                <p className="text-xs text-muted-foreground">{t.objective ?? t.objectiveNote}</p>
                <p className="text-xs text-muted-foreground">
                  {t.dependencyNote}
                  {" · "}
                  {t.durationSeconds === null ? t.durationNote : `${t.durationSeconds.toFixed(2)}s`}
                  {" · "}
                  {t.totalTokens === null ? t.tokenNote : `${t.totalTokens} tokens`}
                  {" · "}
                  {t.toolCalls === null ? t.toolCallNote : `${t.toolCalls} tool call(s)`}
                </p>
                <p className="text-xs text-muted-foreground">
                  requested model {t.requestedModel ?? t.requestedModelNote}
                  {" · "}
                  model evidenced{" "}
                  {t.usedModels.length > 0 ? t.usedModels.join(", ") : t.usedModelNote}
                </p>
                {t.error && <p className="text-xs text-destructive">failed: {t.error}</p>}
                <p
                  className={`text-xs ${t.acceptanceVerified === true ? "text-agent-status-online" : t.acceptanceVerified === false ? "text-destructive" : "text-agent-status-attention"}`}
                >
                  {t.acceptanceNote}
                </p>
                {t.citationNote && (
                  <p className="text-xs font-semibold text-agent-status-attention">
                    {t.citationNote}
                  </p>
                )}
                {t.summary && <p className="text-xs text-muted-foreground">{t.summary}</p>}
                {/* Not a summary: the server wrote raw model channel output here.
                    Saying so is the point — quoting it as the worker's answer
                    would present noise as a finding. */}
                {!t.summary &&
                  t.summaryNote ===
                    "the server stored raw model output here, not a summary written for display" && (
                    <p className="text-xs text-agent-status-attention">{t.summaryNote}</p>
                  )}
              </div>
            ))}
          </div>

          {view.events.length > 0 && (
            <div className="space-y-1">
              <p className="text-xs font-semibold">Events ({view.events.length})</p>
              <div className="space-y-0.5">
                {view.events.map((e) => (
                  <p
                    key={`${e.sequence ?? "noseq"}-${e.eventType}-${e.at ?? ""}-${e.taskId ?? ""}`}
                    className="text-xs text-muted-foreground font-mono"
                  >
                    {e.sequence === null ? "—" : e.sequence}{" "}
                    <span className="text-foreground">{e.eventType}</span>
                    {e.taskId ? ` · ${e.taskId}` : ""}
                    {e.worker ? ` · ${e.worker}` : ""}
                    {e.at ? ` · ${absoluteStamp(e.at) ?? e.at}` : ""}
                  </p>
                ))}
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function SwarmMessagesPanel(props: { swarmId: string; bots: Array<{ id: string; name: string }> }) {
  const [messages, setMessages] = useState<SwarmMessage[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [draft, setDraft] = useState("");
  const [sender, setSender] = useState("");
  const [postError, setPostError] = useState<string | null>(null);
  const [posting, setPosting] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setMessages(await swarmMessages(props.swarmId));
      setLoadError(null);
    } catch (e) {
      setMessages([]);
      setLoadError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [props.swarmId]);

  useInitialLoad(load);

  const post = async () => {
    const text = draft.trim();
    if (!text || !sender) return;
    setPosting(true);
    try {
      // The route attributes every message to a bot it can resolve (`from`)
      // and reads the body as `message`; the draft is cleared only after the
      // POST answered, so a refusal never looks like a sent message.
      await publishSwarmMessage(props.swarmId, { from: sender, content: text, topic: "general" });
      setDraft("");
      setPostError(null);
      await load();
    } catch (e) {
      setPostError(errMsg(e));
    } finally {
      setPosting(false);
    }
  };

  return (
    <div className="mt-2 pt-2 border-t border-border/50 space-y-2">
      <StateBoundary
        loading={loading}
        error={loadError ? `Blackboard unavailable: ${loadError}` : null}
        empty={messages.length === 0}
        emptyState={
          <p className="text-xs text-muted-foreground">No messages on this swarm blackboard yet.</p>
        }
        skeleton={<SkeletonList rows={2} />}
        onRetry={() => void load()}
      >
        <div className="space-y-1.5 max-h-56 overflow-y-auto">
          {messages.map((m, index) => (
            <div
              key={m.id || `${index}-${m.createdAt ?? ""}`}
              className="text-xs rounded-lg bg-muted/40 px-2.5 py-1.5"
            >
              <p className="font-semibold">
                {m.fromBot ?? "sender not reported"}
                {m.toBot ? (
                  <span className="font-normal text-muted-foreground"> → {m.toBot}</span>
                ) : null}
                {m.topic ? (
                  <span className="font-normal text-muted-foreground"> · {m.topic}</span>
                ) : null}
                {m.kind ? (
                  <span className="font-normal text-muted-foreground"> · {m.kind}</span>
                ) : null}
                {rowStamp(m.createdAt)}
              </p>
              <p className="whitespace-pre-wrap break-words">{m.content}</p>
            </div>
          ))}
        </div>
        <p className="text-xs text-muted-foreground">
          The gateway serves the newest {SWARM_MESSAGE_WINDOW} messages; older entries are not
          shown.
        </p>
      </StateBoundary>
      {postError && (
        <ErrorBox message={`Could not post: ${postError}`} onRetry={() => void post()} />
      )}
      {props.bots.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          No bot identity is available to post as: the route attributes every message to an existing
          bot (<span className="font-mono">from</span>), and no bots were read.
        </p>
      ) : (
        <label className="flex items-center gap-1.5 text-xs text-muted-foreground">
          Post as
          <select
            value={sender}
            onChange={(e) => setSender(e.target.value)}
            className={inputCls}
            aria-label={`Bot to post as on swarm ${props.swarmId}`}
          >
            <option value="">choose a bot…</option>
            {props.bots.map((bot, index) => (
              <option key={bot.id || bot.name || index} value={bot.id || bot.name}>
                {bot.name || bot.id || "unnamed bot"}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="flex gap-2">
        <input
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void post();
          }}
          placeholder="Post to the blackboard…"
          className={inputCls}
          aria-label={`Post to the blackboard of swarm ${props.swarmId}`}
        />
        <Btn onClick={() => void post()} disabled={posting || !draft.trim() || !sender}>
          <Send className="size-3.5" /> Post
        </Btn>
      </div>
    </div>
  );
}
