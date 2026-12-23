"use client";
import { useNoticeTimer } from "@/lib/use-notice";
import { stampOr } from "@/lib/time";

import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  listWorkflows,
  createWorkflow,
  getWorkflow,
  listWorkflowRuns,
  getWorkflowRun,
  startWorkflowRun,
  stepWorkflowRun,
  resolveRunApproval,
  replanWorkflowRun,
  compensateWorkflowRun,
  perceiveDynamicWorkflow,
  executeDynamicWorkflow,
  runWorkflowTurn,
  getRunEvents,
  getDurableRunEvents,
  replayWorkflowRun,
  projectWorkflowRun,
  patchWorkflowRun,
  getDurabilityStatus,
  hydrateWorkflowEngine,
  listWorkflowPlans,
  recordWorkflowPlan,
  listCheckpoints,
  createCheckpoint,
  getCheckpointDiff,
  rollbackCheckpoint,
  listJobs,
  submitJob,
  getJobLogs,
  cancelJob,
} from "@/lib/workflows";
import type {
  WorkflowListItem,
  WorkflowDefinition,
  WorkflowRun,
  DynamicPerceiveResult,
  DynamicExecuteResult,
  TurnOutcome,
  RunEvents,
  DurableRunEvents,
  ReplayReport,
  ProjectReport,
  DurabilityStatus,
  HydrationReport,
  PlanHistory,
  Checkpoint,
  CheckpointDiff,
  JobRecord,
  JobLogs,
} from "@/lib/workflows";
import {
  listGoalContracts,
  createGoalContract,
  createGoalPlan,
  approveGoalPlan,
  createGoalAttempt,
  transitionGoalAttempt,
  auditGoalIntegrity,
  listMissions,
  createMission,
  transitionMission,
  attachMissionThread,
  ATTEMPT_STATUSES,
  MISSION_TRANSITION_TARGETS,
} from "@/lib/goals";
import type {
  GoalContract,
  PlanVersion,
  TaskAttempt,
  IntegrityReport,
  Mission,
  AttemptStatus,
} from "@/lib/goals";
import {
  EmptyState,
  ErrorBox,
  Notice,
  Btn,
  Badge,
  Field,
  SkeletonList,
  SubTabs,
  subTabIds,
  inputCls,
} from "@/components/ui";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { WorkflowRunInspector } from "@/components/sections/WorkflowRunInspector";
import { errMsg } from "@/lib/http";
import { optStr } from "@/lib/api-envelope";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import {
  RefreshCw,
  Plus,
  Check,
  X,
  Zap,
  Search,
  ScrollText,
  RotateCcw,
  GitCompare,
  Rocket,
  Eye,
  Wrench,
} from "lucide-react";

type Tone =
  "green" | "amber" | "gray" | "blue" | "red" | "purple" | "cyan" | "indigo";

/** Badge tone per server-observed status; unknown values render neutral gray. */
const STATUS_TONES: Record<string, Tone> = {
  // Workflow run + node statuses (alpha/workflow/models.py)
  completed: "green",
  running: "blue",
  waiting_approval: "amber",
  waiting_event: "amber",
  suspended: "amber",
  failed: "red",
  cancelled: "gray",
  budget_exhausted: "red",
  pending: "gray",
  waiting: "amber",
  ready: "blue",
  succeeded: "green",
  retrying: "amber",
  skipped: "gray",
  compensating: "purple",
  // Job statuses (alpha/jobs/models.py)
  queued: "gray",
  timed_out: "red",
  // Goal contract / plan / attempt statuses (alpha/goals/models.py)
  active: "blue",
  achieved: "green",
  abandoned: "gray",
  draft: "gray",
  approved: "green",
  superseded: "amber",
  // Mission statuses (alpha/missions/store.py)
  paused: "amber",
  // Hydration report status (alpha/workflow/schemas.py)
  ok: "green",
  empty: "gray",
  degraded: "amber",
};

function statusTone(status: string): Tone {
  return STATUS_TONES[status] ?? "gray";
}

function fmtEpoch(sec: number | null | undefined): string {
  if (!sec || !Number.isFinite(sec) || sec <= 0) return "—";
  return stampOr(sec * 1000) ?? "—";
}

function fmtIso(iso: string | null | undefined): string {
  if (!iso) return "—";
  return stampOr(iso, "raw") ?? iso;
}

/** Parse user-entered JSON honestly; throws with the real parse error. */
function parseJson(text: string, what: string): unknown {
  try {
    return JSON.parse(text);
  } catch (e) {
    throw new Error(
      `${what} must be valid JSON — ${e instanceof Error ? e.message : String(e)}`,
    );
  }
}

/**
 * A titled card for one independent block inside a tab.
 *
 * `SettingsCard` is for settings-shaped content; a read or a result needs a
 * header that can carry badges and actions beside its title, which is why this
 * stays local to the page.
 */
function Block(props: {
  title: string;
  description?: string;
  aside?: React.ReactNode;
  children: React.ReactNode;
}) {
  const titleId = React.useId();
  return (
    <section
      aria-labelledby={titleId}
      className="overflow-hidden rounded-2xl border border-agent-line-subtle bg-agent-surface-panel"
    >
      <header className="flex flex-wrap items-start justify-between gap-2 border-b border-agent-line-subtle px-4 py-3">
        <div className="min-w-0">
          <h2
            id={titleId}
            className="text-sm font-semibold text-agent-ink-primary"
          >
            {props.title}
          </h2>
          {props.description ? (
            <p className="mt-1 text-xs text-agent-ink-secondary">
              {props.description}
            </p>
          ) : null}
        </div>
        {props.aside ? (
          <div className="flex flex-wrap items-center gap-2">{props.aside}</div>
        ) : null}
      </header>
      <div className="space-y-3 px-4 py-3">{props.children}</div>
    </section>
  );
}

type PanelId =
  | "workflows"
  | "dynamic"
  | "runs"
  | "goals"
  | "missions"
  | "operations";

type WorkflowView = "definitions" | "dynamic" | "runs";

type GoalsView = "goals" | "missions";

const PANELS: Array<{ id: PanelId; label: string }> = [
  { id: "workflows", label: "Workflows" },
  { id: "dynamic", label: "Dynamic graph" },
  { id: "runs", label: "Runs & events" },
  { id: "goals", label: "Goals" },
  { id: "missions", label: "Missions" },
  { id: "operations", label: "Checkpoints & jobs" },
];

/** The tab title for the panel currently rendered. */
function panelLabel(id: PanelId): string {
  return PANELS.find((panel) => panel.id === id)?.label ?? "Workflows";
}

export function WorkflowsSection() {
  const [panel, setPanel] = useState<PanelId>("workflows");
  const [notice, setNotice] = useState<string | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);
  const [showCreate, setShowCreate] = useState(false);

  const { flash } = useNoticeTimer(setNotice, 6000);

  const workflowView: WorkflowView | null =
    panel === "workflows"
      ? "definitions"
      : panel === "dynamic"
        ? "dynamic"
        : panel === "runs"
          ? "runs"
          : null;

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Workflows"
          description="Dynamic workflow engine, goal contracts, missions, checkpoints & background jobs — every value below comes straight from the gateway APIs."
          actions={
            <>
              <Btn variant="ghost" onClick={() => setRefreshKey((k) => k + 1)}>
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
              <Btn
                onClick={() => {
                  setPanel("workflows");
                  setShowCreate((v) => !v);
                }}
              >
                <Plus className="size-3.5" /> Register workflow
              </Btn>
            </>
          }
          tabs={
            <PageTabs
              aria-label="Workflow domains"
              value={panel}
              onChange={(id) => setPanel(id as PanelId)}
              items={PANELS}
            />
          }
        />
        {notice && <Notice message={notice} />}
        <div
          role="tabpanel"
          aria-label={panelLabel(panel)}
          className="min-w-0"
        >
          {workflowView && (
            <WorkflowsPanel
              view={workflowView}
              refreshKey={refreshKey}
              onNotice={flash}
              showCreate={showCreate}
              onShowCreateChange={setShowCreate}
            />
          )}
          {panel === "goals" && (
            <GoalsPanel view="goals" refreshKey={refreshKey} onNotice={flash} />
          )}
          {panel === "missions" && (
            <GoalsPanel
              view="missions"
              refreshKey={refreshKey}
              onNotice={flash}
            />
          )}
          {panel === "operations" && (
            <OpsPanel refreshKey={refreshKey} onNotice={flash} />
          )}
        </div>
      </div>
    </div>
  );
}

/* ══ Panel 1: Workflows ═════════════════════════════════════════════ */

function WorkflowsPanel(props: {
  view: WorkflowView;
  refreshKey: number;
  onNotice: (m: string) => void;
  showCreate: boolean;
  onShowCreateChange: (show: boolean) => void;
}) {
  const [workflows, setWorkflows] = useState<WorkflowListItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [durability, setDurability] = useState<DurabilityStatus | null>(null);
  const [durabilityError, setDurabilityError] = useState<string | null>(null);
  const [hydrateReport, setHydrateReport] = useState<HydrationReport | null>(
    null,
  );
  const [hydrating, setHydrating] = useState(false);
  const [draft, setDraft] = useState({
    id: "",
    name: "",
    description: "",
    graphJson: "",
  });
  const [plans, setPlans] = useState<Record<string, PlanHistory>>({});
  const [definition, setDefinition] = useState<WorkflowDefinition | null>(null);
  const [runs, setRuns] = useState<Record<string, WorkflowRun>>({});
  const [runErrors, setRunErrors] = useState<Record<string, string>>({});
  // Per-run event-log read failures. Kept apart from `runErrors`: the run row
  // itself was read, only its approval revision could not be.
  const [approvalRevisionErrors, setApprovalRevisionErrors] = useState<
    Record<string, string>
  >({});
  // The persisted run-list read's own failure. Kept apart from `error` (the
  // workflow-definition read) and from `runErrors` (per-run detail reads): a
  // failed list is not "no runs", and it must not blank the runs already known.
  const [runsListError, setRunsListError] = useState<string | null>(null);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  // The mount-time read uses `load`, which must not re-run on every run
  // selection; the read still needs the live selection, so it reads this ref.
  const activeRunIdRef = useRef(activeRunId);
  useEffect(() => {
    activeRunIdRef.current = activeRunId;
  }, [activeRunId]);
  const [detailError, setDetailError] = useState<string | null>(null);
  // The action that produced `detailError`, so "Try again" re-runs it. It is
  // set and cleared together with the message: a retry that does not match the
  // error on screen would be worse than no button at all.
  const [detailRetry, setDetailRetry] = useState<(() => void) | null>(null);
  const [events, setEvents] = useState<RunEvents | null>(null);
  const [durableEvents, setDurableEvents] = useState<DurableRunEvents | null>(
    null,
  );
  const [replay, setReplay] = useState<ReplayReport | null>(null);
  const [project, setProject] = useState<ProjectReport | null>(null);
  const [approvalFeedback, setApprovalFeedback] = useState("");
  const [patchText, setPatchText] = useState("");
  const [turnRunId, setTurnRunId] = useState("");
  const [turnOutcome, setTurnOutcome] = useState<TurnOutcome | null>(null);
  const [hydrateWorkflowId, setHydrateWorkflowId] = useState("");
  const [dynamicPrompt, setDynamicPrompt] = useState("");
  const [dynamicPreview, setDynamicPreview] =
    useState<DynamicPerceiveResult | null>(null);
  const [dynamicExecuting, setDynamicExecuting] = useState(false);
  const [dynamicResult, setDynamicResult] =
    useState<DynamicExecuteResult | null>(null);

  const clearDetailError = useCallback(() => {
    setDetailError(null);
    setDetailRetry(null);
  }, []);

  /**
   * Record a failure and the action that can retry it.
   *
   * A function is React's updater form, so storing one takes the wrapping
   * updater: `setDetailRetry(() => retry)` stores `retry` itself.
   */
  const failDetail = (e: unknown, retry?: () => void) => {
    setDetailError(errMsg(e));
    setDetailRetry(retry ? () => retry : null);
  };

  const loadRun = useCallback(
    async (runId: string): Promise<WorkflowRun | null> => {
      setActiveRunId(runId);
      clearDetailError();
      setEvents(null);
      setDurableEvents(null);
      setReplay(null);
      setProject(null);
      let run: WorkflowRun;
      try {
        run = await getWorkflowRun(runId);
      } catch (e) {
        setRunErrors((prev) => ({ ...prev, [runId]: errMsg(e) }));
        return null;
      }
      // The run row itself was read: show it even if the event read below
      // fails. A failed revision read is not a failed run read.
      setRuns((prev) => ({ ...prev, [runId]: run }));
      setRunErrors((prev) => {
        const next = { ...prev };
        delete next[runId];
        return next;
      });
      if (run.status !== "waiting_approval") {
        setApprovalRevisionErrors((prev) => {
          const next = { ...prev };
          delete next[runId];
          return next;
        });
        return run;
      }
      // The approval revision is the seq of the durable run.awaiting_approval
      // event; the decision route fences on exactly that number.
      try {
        const runEvents = await getRunEvents(runId);
        const approvalRevisions: Record<string, number> = {};
        for (const event of runEvents.events) {
          const existingRevision = event.node
            ? approvalRevisions[event.node]
            : undefined;
          if (
            event.event_type === "run.awaiting_approval" &&
            event.node &&
            event.seq !== null &&
            (existingRevision === undefined || event.seq > existingRevision)
          ) {
            approvalRevisions[event.node] = event.seq;
          }
        }
        setRuns((prev) => {
          const current = prev[runId];
          if (!current) return prev;
          return {
            ...prev,
            [runId]: { ...current, approval_revisions: approvalRevisions },
          };
        });
        setApprovalRevisionErrors((prev) => {
          const next = { ...prev };
          delete next[runId];
          return next;
        });
      } catch (e) {
        // Keep the run on screen; record which read failed so the approval
        // controls can say why they are disabled instead of vanishing.
        setApprovalRevisionErrors((prev) => ({ ...prev, [runId]: errMsg(e) }));
      }
      return run;
    },
    [clearDetailError],
  );

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setWorkflows(await listWorkflows());
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
    try {
      const rl = await listWorkflowRuns();
      setRunsListError(null);
      setRuns((prev) => {
        const next = { ...prev };
        for (const r of rl) {
          const existing = next[r.run_id];
          if (!existing) {
            next[r.run_id] = {
              run_id: r.run_id,
              workflow_id: r.workflow_id,
              graph_version: r.graph_version,
              status: r.status,
              state: {},
              node_states: {},
              active_nodes: r.active_nodes,
              completed_nodes: r.completed_nodes,
              failed_nodes: r.failed_nodes,
              waiting_nodes: r.waiting_nodes,
              iteration_counts: {},
              metrics: {},
              history: [],
              waiting_reason: r.waiting_reason,
              approval_revisions: {},
              approval_request_id: null,
              created_at: r.created_at,
              updated_at: r.updated_at,
            };
            continue;
          }
          // A re-read of the list is the freshest reading of the run's own
          // status, so it updates the row instead of being ignored once the
          // run is known (a finished run used to keep its "running" tab
          // forever). Detail-only fields loaded by `loadRun` are kept, and a
          // changed waiting step drops the cached approval revision - it is
          // bound to one step and would be refused as stale anyway.
          const waitingChanged =
            existing.waiting_nodes.join("\u0000") !==
            r.waiting_nodes.join("\u0000");
          next[r.run_id] = {
            ...existing,
            workflow_id: r.workflow_id || existing.workflow_id,
            graph_version: r.graph_version,
            status: r.status,
            active_nodes: r.active_nodes,
            completed_nodes: r.completed_nodes,
            failed_nodes: r.failed_nodes,
            waiting_nodes: r.waiting_nodes,
            waiting_reason: r.waiting_reason,
            approval_revisions: waitingChanged
              ? {}
              : existing.approval_revisions,
            created_at: r.created_at || existing.created_at,
            updated_at: r.updated_at || existing.updated_at,
          };
        }
        return next;
      });
      const currentRunId = activeRunIdRef.current;
      if (currentRunId) await loadRun(currentRunId);
    } catch (e) {
      // This was swallowed as "optional hydration", which rendered a failed
      // read as an empty run list. Keep the runs already known and show why
      // the persisted list is missing.
      setRunsListError(errMsg(e));
    }
    try {
      setDurability(await getDurabilityStatus());
      setDurabilityError(null);
    } catch (e) {
      setDurability(null);
      setDurabilityError(errMsg(e));
    }
  }, [loadRun]);

  useEffect(() => {
    // External reads: the loaders update state only after the API answers.
    // `props.refreshKey` is the header Refresh nonce and is read here so each
    // click re-reads: before this dependency existed the button re-rendered
    // the page but re-read nothing.
    void props.refreshKey;
    void (async () => {
      await load();
    })();
  }, [load, props.refreshKey]);

  const onHydrate = async () => {
    const workflowId = hydrateWorkflowId.trim();
    if (!workflowId) {
      setDetailError("Choose the workflow to hydrate.");
      setDetailRetry(null);
      return;
    }
    setHydrating(true);
    clearDetailError();
    try {
      const report = await hydrateWorkflowEngine(workflowId);
      setHydrateReport(report);
      props.onNotice(
        `Hydration for ${report.workflow_id}: ${report.plans} plan(s), ${report.runs} run(s)${report.hydrated ? "" : " — not hydrated"}.`,
      );
      await load();
    } catch (e) {
      failDetail(e, () => void onHydrate());
    } finally {
      setHydrating(false);
      try {
        setDurability(await getDurabilityStatus());
        setDurabilityError(null);
      } catch (e) {
        setDurability(null);
        setDurabilityError(errMsg(e));
      }
    }
  };

  const onRegister = async () => {
    clearDetailError();
    try {
      // The backend generates the workflow id; only the name is required.
      if (!draft.name.trim())
        throw new Error("Workflow name is required.");
      const graph = draft.graphJson.trim()
        ? (parseJson(draft.graphJson, "Graph") as Record<string, unknown>)
        : undefined;
      const created = await createWorkflow({
        id: draft.id.trim(),
        name: draft.name.trim(),
        description: draft.description,
        ...(graph !== undefined ? { graph } : {}),
      });
      props.onNotice(
        created.version
          ? `Registered "${created.name}" (${created.id}, version ${created.version}).`
          : `Registered "${created.name}" (${created.id}).`,
      );
      setDraft({ id: "", name: "", description: "", graphJson: "" });
      props.onShowCreateChange(false);
      await load();
    } catch (e) {
      failDetail(e, () => void onRegister());
    }
  };

  const onStartRun = async (workflowId: string) => {
    clearDetailError();
    try {
      const run = await startWorkflowRun(workflowId);
      // A response with no run id must not create an "" entry that collapses
      // the runs map (the same guard `applyRun` carries).
      applyRun(run);
      if (run.run_id) setActiveRunId(run.run_id);
      props.onNotice(
        run.run_id
          ? `Run ${run.run_id} started — status "${run.status}".`
          : `Run started, but the Gateway reported no run id (status "${run.status}").`,
      );
    } catch (e) {
      failDetail(e, () => void onStartRun(workflowId));
    }
  };

  const runAct = async (fn: () => Promise<void>) => {
    clearDetailError();
    try {
      await fn();
    } catch (e) {
      failDetail(e, () => void runAct(fn));
    }
  };

  // A response that carries no run id must never create an "" entry that
  // collapses the runs map; the server's run_json always keys `id`.
  const applyRun = (run: WorkflowRun) => {
    if (!run.run_id) return;
    setRuns((prev) => ({ ...prev, [run.run_id]: run }));
  };

  const onStep = () =>
    runAct(async () => {
      if (!activeRunId) return;
      const run = await stepWorkflowRun(activeRunId);
      applyRun(run);
      props.onNotice(`Stepped one wave — status "${run.status}".`);
    });

  const onReplay = () =>
    runAct(async () => {
      if (!activeRunId) return;
      setReplay(await replayWorkflowRun(activeRunId));
    });

  const onEvents = () =>
    runAct(async () => {
      if (!activeRunId) return;
      setEvents(await getRunEvents(activeRunId));
    });

  const onDurableEvents = () =>
    runAct(async () => {
      if (!activeRunId) return;
      setDurableEvents(await getDurableRunEvents(activeRunId));
    });

  const onProject = () =>
    runAct(async () => {
      if (!activeRunId) return;
      const report = await projectWorkflowRun(activeRunId);
      setProject(report);
      props.onNotice(
        `Projection written — ${report.event_count} event(s), last seq ${report.last_seq}.`,
      );
    });

  const onPatch = () =>
    runAct(async () => {
      if (!activeRunId) return;
      const parsed = parseJson(patchText, "Patch");
      if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed))
        throw new Error(
          "Patch JSON must be one object; its keys are merged into the run's results map.",
        );
      const result = await patchWorkflowRun(
        activeRunId,
        parsed as Record<string, unknown>,
      );
      props.onNotice(
        `Results patch merged into run ${result.run_id} — ${Object.keys(result.results).length} result key(s) now recorded.`,
      );
      await loadRun(activeRunId);
    });

  const onApproval = (nodeId: string, approved: boolean) =>
    runAct(async () => {
      if (!activeRunId) return;
      const expectedRevision = runs[activeRunId]?.approval_revisions[nodeId];
      if (expectedRevision === undefined) {
        throw new Error(
          "The displayed approval revision is unavailable. Reload this run before deciding.",
        );
      }
      await resolveRunApproval(
        activeRunId,
        nodeId,
        approved,
        expectedRevision,
        approvalFeedback,
        runs[activeRunId]?.approval_request_id ?? undefined,
      );
      setApprovalFeedback("");
      // The approval route answers with the decision envelope, not the run:
      // writing it into the runs map would replace the real run with an empty
      // one (the defect the sweep-waits path is pinned for). Re-read the run
      // instead, which also refreshes the waiting revision of every node still
      // parked after this decision.
      const refreshed = await loadRun(activeRunId);
      props.onNotice(
        `Node "${nodeId}" ${approved ? "approved" : "denied"}${refreshed ? ` — run "${refreshed.status}"` : ""}.`,
      );
    });

  const onTurn = () =>
    runAct(async () => {
      const runId = turnRunId.trim();
      if (!runId) throw new Error("Enter the run id to count turns for.");
      setTurnOutcome(await runWorkflowTurn({ run_id: runId }));
    });

  const onPerceive = async (promptOverride?: string) => {
    const prompt = (promptOverride ?? dynamicPrompt).trim();
    if (!prompt) {
      setDetailError("Please enter a prompt to perceive.");
      setDetailRetry(null);
      return;
    }
    clearDetailError();
    try {
      const res = await perceiveDynamicWorkflow(prompt);
      setDynamicPreview(res);
      props.onNotice(
        `Perceive observed ${res.observed} registered workflow(s)${res.proposal != null ? " and echoed a graph proposal" : " with no graph proposal"}.`,
      );
    } catch (e) {
      failDetail(e, () => void onPerceive(promptOverride));
    }
  };

  const onDynamicExecute = async (promptOverride?: string) => {
    const prompt = (promptOverride ?? dynamicPrompt).trim();
    if (!prompt) {
      setDetailError("Please enter a prompt to execute.");
      setDetailRetry(null);
      return;
    }
    setDynamicExecuting(true);
    clearDetailError();
    try {
      const res = await executeDynamicWorkflow({ prompt });
      setDynamicResult(res);
      props.onNotice(
        `Workflow ${res.workflow_id} persisted as "${res.name}" (state "${res.state}", executor "${res.executor}"). This route does not start or execute a run.`,
      );
      await load();
    } catch (e) {
      failDetail(e, () => void onDynamicExecute(promptOverride));
    } finally {
      setDynamicExecuting(false);
    }
  };

  const onReplan = async (runId: string) => {
    clearDetailError();
    try {
      const res = await replanWorkflowRun(runId, { resume: true });
      // The ext route records a durable request; it patches no graph and
      // resumes nothing inline, so only the request's own fields are reported.
      props.onNotice(
        `Replan request ${res.request_id || "id not reported"} recorded for run ${
          res.run_id || runId
        } (state "${res.state || "not reported"}"): ${
          res.detail || "no detail reported"
        }.${res.reason ? ` Reason: ${res.reason}.` : ""} The runtime applies it to the live run.`,
      );
      await loadRun(runId);
    } catch (e) {
      failDetail(e, () => void onReplan(runId));
    }
  };

  const onCompensate = async (runId: string) => {
    clearDetailError();
    try {
      const res = await compensateWorkflowRun(runId);
      props.onNotice(
        `Compensation recorded for run ${res.run_id} — ${res.compensated} node(s): ${res.nodes.join(", ") || "none"}.`,
      );
      await loadRun(runId);
    } catch (e) {
      failDetail(e, () => void onCompensate(runId));
    }
  };

  const onLoadPlans = (workflowId: string) =>
    runAct(async () => {
      const history = await listWorkflowPlans(workflowId);
      setPlans((prev) => ({ ...prev, [workflowId]: history }));
    });

  const onRecordPlan = (workflowId: string) =>
    runAct(async () => {
      const record = await recordWorkflowPlan(workflowId, { source: "manual" });
      props.onNotice(
        `Recorded ${record.workflow_id} v${record.version} (source: ${record.source}).`,
      );
      await onLoadPlans(workflowId);
    });

  const onInspect = (workflowId: string) =>
    runAct(async () => {
      setDefinition(await getWorkflow(workflowId));
    });

  const activeRun = activeRunId ? (runs[activeRunId] ?? null) : null;
  const runIds = Array.from(
    new Set([...Object.keys(runs), ...Object.keys(runErrors)]),
  );
  const runLabel = (id: string): string => {
    const run = runs[id];
    return run ? `${id} · ${run.status}` : id;
  };

  return (
    <div className="space-y-4">
      {detailError && (
        <ErrorBox message={detailError} onRetry={detailRetry ?? undefined} />
      )}

      {props.view === "dynamic" && (
        <>
          {/* Dynamic workflow routes — POST /workflows/dynamic/perceive & /execute */}
          <Block
            title="Dynamic workflow routes"
            aside={<Badge tone="gray">observe · persist</Badge>}
          >
            <p className="text-xs text-muted-foreground">
              These routes are thin:{" "}
              <span className="font-mono">/dynamic/perceive</span> reports how
              many workflow definitions it observed and echoes a graph
              proposal; <span className="font-mono">/dynamic/execute</span>{" "}
              persists a workflow definition. Neither one plans, decomposes,
              assembles resources or executes a run.
            </p>
            <div className="flex gap-2 flex-wrap">
              <input
                value={dynamicPrompt}
                onChange={(e) => {
                  setDynamicPrompt(e.target.value);
                  setDynamicPreview(null);
                  setDynamicResult(null);
                }}
                /* A placeholder is not a label — it disappears once the field has content.
                   Measured as `unlabelled_inputs: INPUT[text]` on this view. */
                aria-label="Dynamic workflow name"
                placeholder="Name for the workflow this route persists…"
                className={`${inputCls} flex-1 min-w-[260px]`}
              />
              <Btn
                variant="ghost"
                disabled={dynamicExecuting}
                onClick={() => void onPerceive()}
                title="Count registered workflows and echo a graph proposal"
              >
                <Eye className="size-3.5" /> Perceive
              </Btn>
              <Btn
                disabled={dynamicExecuting}
                onClick={() => void onDynamicExecute()}
                title="Persist a workflow definition from this name"
              >
                <Rocket className="size-3.5" />{" "}
                {dynamicExecuting ? "Saving…" : "Persist dynamic workflow"}
              </Btn>
            </div>

            {dynamicPreview && (
              <div className="rounded-lg border border-border/60 bg-muted/20 p-3 space-y-2 text-xs">
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="font-semibold">Perceive:</span>
                  <Badge tone="gray">
                    {dynamicPreview.observed} workflow(s) observed
                  </Badge>
                </div>
                <p className="text-xs text-muted-foreground">
                  The route returns no intent classification, goal
                  decomposition or resource assembly, so none is shown.
                </p>
                {dynamicPreview.proposal != null && (
                  <details>
                    <summary className="cursor-pointer text-muted-foreground">
                      Graph proposal
                    </summary>
                    <pre className="mt-1 max-h-60 overflow-auto rounded border border-border/40 bg-background/60 p-2 font-mono text-xs">
                      {JSON.stringify(dynamicPreview.proposal, null, 2)}
                    </pre>
                  </details>
                )}
              </div>
            )}

            {dynamicResult && (
              <div className="rounded-lg border border-border/60 bg-muted/20 p-3 space-y-1.5 text-xs">
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="font-semibold">Persisted workflow:</span>
                  <Badge tone={statusTone(dynamicResult.state)}>
                    {dynamicResult.state || "state not reported"}
                  </Badge>
                  <span className="font-mono">
                    {dynamicResult.workflow_id}
                  </span>
                  <span className="font-mono">
                    executor: {dynamicResult.executor || "not reported"}
                  </span>
                </div>
                <p className="text-muted-foreground">
                  name: {dynamicResult.name}
                </p>
                {dynamicResult.description && (
                  <p className="text-muted-foreground">
                    {dynamicResult.description}
                  </p>
                )}
                <p className="text-muted-foreground">
                  This route persisted the definition and returned it. It
                  started no run, so there is no run id, status, wave or
                  acceptance to report.
                </p>
              </div>
            )}
          </Block>
        </>
      )}

      {props.view === "definitions" && (
        <>
          {/* Register a workflow definition */}
          <SettingsCard
            title="Register a workflow"
            description="Create a workflow definition from a graph JSON document."
          >
            <div className="py-3 space-y-3">
              {props.showCreate ? (
                <>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <Field label="Id" hint="Unique id, e.g. nightly-report.">
                      <input
                        value={draft.id}
                        onChange={(e) =>
                          setDraft({ ...draft, id: e.target.value })
                        }
                        placeholder="nightly-report"
                        className={inputCls}
                      />
                    </Field>
                    <Field label="Name">
                      <input
                        value={draft.name}
                        onChange={(e) =>
                          setDraft({ ...draft, name: e.target.value })
                        }
                        placeholder="Nightly report"
                        className={inputCls}
                      />
                    </Field>
                  </div>
                  <Field label="Description">
                    <input
                      value={draft.description}
                      onChange={(e) =>
                        setDraft({ ...draft, description: e.target.value })
                      }
                      placeholder="What this workflow does"
                      className={inputCls}
                    />
                  </Field>
                  <Field
                    label="Graph (JSON, required)"
                    hint='WorkflowGraph shape: {"version":1,"nodes":{...},"edges":[...]}. The server requires at least one node and validates every reference.'
                  >
                    <textarea
                      value={draft.graphJson}
                      onChange={(e) =>
                        setDraft({ ...draft, graphJson: e.target.value })
                      }
                      rows={4}
                      placeholder='{"nodes": {"n1": {"id": "n1", "type": "tool"}}, "edges": []}'
                      className={`${inputCls} font-mono`}
                    />
                  </Field>
                  <div className="flex gap-2">
                    <Btn onClick={() => void onRegister()}>Save workflow</Btn>
                    <Btn
                      variant="ghost"
                      onClick={() => props.onShowCreateChange(false)}
                    >
                      Cancel
                    </Btn>
                  </div>
                </>
              ) : (
                <div className="flex gap-2 flex-wrap">
                  <Btn onClick={() => props.onShowCreateChange(true)}>
                    <Plus className="size-3.5" /> Register workflow
                  </Btn>
                </div>
              )}
            </div>
          </SettingsCard>

          {/* Workflow definitions list */}
          <Block
            title="Workflow definitions"
            description="Registered definitions with their version history and graph inspection."
            aside={
              <Badge tone="gray">
                {workflows.length} definition(s)
              </Badge>
            }
          >
            <StateBoundary
              loading={loading}
              error={error}
              empty={workflows.length === 0}
              onRetry={() => void load()}
              skeleton={<SkeletonList rows={3} />}
              emptyState={
                <EmptyState
                  title="No workflows registered"
                  hint="The dynamic-workflow engine has no definitions yet. Register one above, or run a turn below — the meta-planner expresses prompts as workflows when it can."
                  action={
                    <Btn onClick={() => props.onShowCreateChange(true)}>
                      <Plus className="size-3.5" /> Register workflow
                    </Btn>
                  }
                />
              }
            >
              <div className="space-y-2">
                {workflows.map((w) => {
                  const plan = plans[w.id];
                  return (
                    <div
                      key={w.id}
                      className="rounded-xl border border-border/60 bg-card p-4"
                    >
                      <div className="flex items-center gap-2 flex-wrap">
                        <p className="text-sm font-semibold flex-1 min-w-40">
                          {w.name}
                        </p>
                        {/* The Rust list rows carry neither version nor
                            node_count: a bare "v" badge and "0 node(s)"
                            claimed two measurements the server never made. */}
                        {w.version !== null && (
                          <Badge tone="blue">v{w.version}</Badge>
                        )}
                        {w.node_count !== null ? (
                          <Badge tone="gray">{w.node_count} node(s)</Badge>
                        ) : (
                          <Badge tone="gray">node count not reported</Badge>
                        )}
                      </div>
                      <p className="text-xs font-mono text-muted-foreground mt-0.5">
                        {w.id}
                      </p>
                      {w.description && (
                        <p className="text-xs text-muted-foreground mt-1">
                          {w.description}
                        </p>
                      )}
                      <div className="flex gap-2 mt-2.5 flex-wrap">
                        <Btn onClick={() => void onStartRun(w.id)}>
                          <Zap className="size-3.5" /> Start run
                        </Btn>
                        <Btn variant="ghost" onClick={() => void onLoadPlans(w.id)}>
                          Version history
                        </Btn>
                        <Btn variant="ghost" onClick={() => void onRecordPlan(w.id)}>
                          Record revision
                        </Btn>
                        <Btn variant="ghost" onClick={() => void onInspect(w.id)}>
                          <Search className="size-3.5" /> Inspect
                        </Btn>
                      </div>
                      {plan && (
                        <p className="text-xs text-muted-foreground mt-2">
                          revisions:{" "}
                          {plan.versions.length > 0
                            ? plan.versions.join(", ")
                            : "none"}{" "}
                          · latest source: {plan.latest_source ?? "—"}
                        </p>
                      )}
                      {definition && definition.id === w.id && (
                        <div className="mt-2 rounded-lg border border-border/50 bg-muted/30 p-2.5 space-y-1">
                          <p className="text-xs font-semibold">
                            Graph v{definition.graph.version} —{" "}
                            {Object.keys(definition.graph.nodes).length} node(s),{" "}
                            {definition.graph.edges.length} edge(s)
                          </p>
                          {Object.values(definition.graph.nodes).map((n) => (
                            <p
                              key={n.id}
                              className="text-xs font-mono text-muted-foreground"
                            >
                              {n.id} · {n.type}
                              {n.requires_approval ? " · requires approval" : ""}
                              {n.status ? ` · ${n.status}` : ""}
                            </p>
                          ))}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            </StateBoundary>
          </Block>

          {/* Turn count — POST /workflows/turns reads run_id and counts completed node turns */}
          <Block
            title="Count a run's turns"
            description="POST /workflows/turns reads run_id from the body and counts the run's completed node turns; it does not plan or execute a prompt."
          >
            <Field
              label="Run id"
              hint="Required by the route; a missing run id is a 404 'run not found'."
            >
              <input
                value={turnRunId}
                onChange={(e) => setTurnRunId(e.target.value)}
                placeholder="wfr_…"
                className={inputCls}
              />
            </Field>
            <Btn onClick={() => void onTurn()}>
              <Zap className="size-3.5" /> Count turns
            </Btn>
            {turnOutcome && (
              <div className="rounded-lg border border-border/50 bg-muted/30 p-2.5 space-y-1 text-xs">
                <p className="flex items-center gap-2 flex-wrap">
                  <span className="font-semibold">Turn count</span>
                  <Badge tone="gray">{turnOutcome.turns} turn(s)</Badge>
                  <span className="font-mono">{turnOutcome.run_id}</span>
                </p>
              </div>
            )}
          </Block>
        </>
      )}

      {props.view === "runs" && (
        <>
          {/* Durability status — honest journal health (GET /workflows/system/durability) */}
          <Block
            title="Event-journal durability"
            description="Journal health for the durable run store."
            aside={
              durability ? (
                <>
                  <Badge tone={durability.store.writable ? "green" : "amber"}>
                    store {durability.store.writable ? "writable" : "NOT writable"}
                  </Badge>
                  <Badge tone={durability.dispatcher.attached ? "green" : "amber"}>
                    sink{" "}
                    {durability.dispatcher.attached ? "attached" : "detached"}
                  </Badge>
                  <Badge
                    tone={
                      durability.dispatcher.write_failures > 0 ? "red" : "gray"
                    }
                  >
                    {durability.dispatcher.write_failures} write failure(s)
                  </Badge>
                </>
              ) : null
            }
          >
            <StateBoundary
              loading={!durability && !durabilityError}
              error={
                durabilityError
                  ? `Durability status unavailable: ${durabilityError}`
                  : null
              }
              onRetry={() => void load()}
              skeleton={<SkeletonList rows={2} />}
            >
              {durability && (
                <div className="space-y-1 text-xs text-muted-foreground">
                  <p className="font-mono break-all">
                    store: {durability.store.store_dir || "—"}
                  </p>
                  {durability.store.writable_detail && (
                    <p>detail: {durability.store.writable_detail}</p>
                  )}
                  {durability.dispatcher.last_error && (
                    <p className="text-destructive">
                      last sink error: {durability.dispatcher.last_error}
                    </p>
                  )}
                  <p>
                    persisted runs on disk:{" "}
                    {durability.store.persisted_run_count}
                    {durability.store.persisted_runs.length > 0 &&
                      ` (${durability.store.persisted_runs.slice(0, 8).join(", ")}${durability.store.persisted_runs.length > 8 ? ", …" : ""})`}
                  </p>
                </div>
              )}
            </StateBoundary>
            <SettingsRow
              label="Hydrate a workflow"
              description="Install one workflow's persisted plans and runs into this process (POST /workflows/hydrate requires workflow_id)."
            >
              <div className="flex items-center gap-2 flex-wrap">
                <select
                  value={hydrateWorkflowId}
                  onChange={(e) => setHydrateWorkflowId(e.target.value)}
                  className={`${inputCls} w-auto py-1`}
                  title="Workflow to hydrate"
                >
                  <option value="">choose a workflow…</option>
                  {workflows.map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.name} ({w.id})
                    </option>
                  ))}
                </select>
                <Btn
                  variant="ghost"
                  disabled={hydrating}
                  onClick={() => void onHydrate()}
                  title="Install this workflow's persisted plans and runs (POST /workflows/hydrate)"
                >
                  {hydrating ? "Hydrating…" : "Hydrate workflow"}
                </Btn>
              </div>
            </SettingsRow>
            {hydrateReport && (
              <div className="rounded-lg border border-border/50 bg-muted/30 p-2.5 space-y-1 text-xs">
                <p className="flex items-center gap-2 flex-wrap">
                  <span className="font-semibold">Hydration report:</span>
                  <Badge tone={hydrateReport.hydrated ? "green" : "amber"}>
                    {hydrateReport.hydrated ? "hydrated" : "not hydrated"}
                  </Badge>
                  <span className="font-mono">{hydrateReport.workflow_id}</span>
                  <span>
                    {hydrateReport.plans} plan(s) · {hydrateReport.runs} run(s)
                  </span>
                </p>
              </div>
            )}
          </Block>

          {/* Runs — the persisted list (GET /workflows/runs) merged with runs
              started this session and loaded via durability/hydrate. */}
          <Block
            title="Runs (persisted + this session)"
            description="Persisted runs from GET /workflows/runs, merged with runs started this session and runs loaded via durability/hydrate. A row carries the list's own fields; open it to read the full run record."
            aside={
              runsListError ? (
                <Badge tone="red">persisted list unreadable</Badge>
              ) : (
                <Badge tone="gray">{runIds.length} run(s)</Badge>
              )
            }
          >
            {runsListError && (
              <ErrorBox
                message={`The persisted run list could not be read, so it is unknown rather than empty. Runs already known are still listed below. (${runsListError})`}
                onRetry={() => void load()}
              />
            )}
            {runIds.length === 0 ? (
              runsListError ? null : (
                <EmptyState
                  title="No runs yet"
                  hint="Start a run from a workflow definition, run a turn, or hydrate persisted runs above."
                />
              )
            ) : (
              <>
                <SubTabs
                  id="workflow-runs"
                  ariaLabel="Loaded workflow runs"
                  value={activeRunId ?? ""}
                  onChange={(id) => void loadRun(id)}
                  tabs={runIds.map((id) => ({
                    id,
                    label: runLabel(id),
                    title: "Load this run",
                  }))}
                />
                <div
                  role="tabpanel"
                  id={subTabIds("workflow-runs", activeRunId ?? "").panel}
                  aria-labelledby={
                    activeRunId
                      ? subTabIds("workflow-runs", activeRunId).tab
                      : undefined
                  }
                >
                  {runIds.map((id) =>
                    runErrors[id] ? (
                      <ErrorBox
                        key={id}
                        message={`Run ${id}: ${runErrors[id]}`}
                        onRetry={() => void loadRun(id)}
                      />
                    ) : null,
                  )}
                </div>
              </>
            )}
          </Block>

          {activeRun && (
            <Block
              title="Active run"
              aside={
                <>
                  <Badge tone={statusTone(activeRun.status)}>
                    {activeRun.status}
                  </Badge>
                  <Badge tone="gray">graph v{activeRun.graph_version}</Badge>
                </>
              }
            >
              <div className="flex items-center gap-2 flex-wrap">
                <p className="text-sm font-semibold font-mono flex-1 min-w-40">
                  {activeRun.run_id}
                </p>
              </div>
              <p className="text-xs text-muted-foreground font-mono">
                {activeRun.workflow_id} · updated {fmtIso(activeRun.updated_at)}
              </p>
              {activeRun.waiting_reason && (
                <p className="rounded-lg border border-agent-status-attention/30 bg-agent-status-attention/5 px-2.5 py-1.5 text-xs text-agent-status-attention">
                  {activeRun.waiting_reason}
                </p>
              )}
              <div className="flex gap-2 flex-wrap text-xs text-muted-foreground">
                <span>{activeRun.completed_nodes.length} completed</span>
                <span>{activeRun.failed_nodes.length} failed</span>
                <span>{activeRun.waiting_nodes.length} waiting</span>
                <span>
                  {Object.keys(activeRun.node_states).length} nodes total
                </span>
              </div>
              <div className="space-y-2">
                <p className="text-xs font-semibold">Run actions</p>
                <div className="flex gap-2 flex-wrap">
                  <Btn variant="ghost" onClick={() => void onStep()}>
                    <Zap className="size-3.5" /> Step one wave
                  </Btn>
                  <Btn
                    variant="ghost"
                    onClick={() => void onReplan(activeRun.run_id)}
                    title="Synthesize failure-repair patch and advance (POST /workflows/runs/{id}/replan)"
                  >
                    <Wrench className="size-3.5" /> Auto-Replan
                  </Btn>
                  <Btn
                    variant="ghost"
                    onClick={() => void onCompensate(activeRun.run_id)}
                    title="Record a compensation event for this run's result nodes (POST /workflows/runs/{id}/compensate)"
                  >
                    <RotateCcw className="size-3.5" /> Record compensation
                  </Btn>
                  <Btn
                    variant="ghost"
                    onClick={() => void loadRun(activeRun.run_id)}
                  >
                    <RefreshCw className="size-3.5" /> Reload
                  </Btn>
                  <Btn variant="ghost" onClick={() => void onReplay()}>
                    Replay
                  </Btn>
                  <Btn variant="ghost" onClick={() => void onEvents()}>
                    Events
                  </Btn>
                  <Btn variant="ghost" onClick={() => void onDurableEvents()}>
                    <ScrollText className="size-3.5" /> Durable log
                  </Btn>
                  <Btn variant="ghost" onClick={() => void onProject()}>
                    Write projection
                  </Btn>
                </div>
              </div>

              {/* Human approvals — POST /workflows/runs/{id}/approvals/{node} */}
              {activeRun.waiting_nodes.length > 0 &&
                activeRun.status === "waiting_approval" && (
                  <div className="rounded-lg border border-agent-status-attention/30 bg-agent-status-attention/5 p-2.5 space-y-2">
                    <p className="text-xs font-semibold text-agent-status-attention">
                      Waiting for approval: {activeRun.waiting_nodes.join(", ")}
                    </p>
                    {activeRunId && approvalRevisionErrors[activeRunId] && (
                      <p className="text-xs text-destructive">
                        The run&apos;s event log could not be read (
                        {approvalRevisionErrors[activeRunId]}), so the displayed
                        approval revision is unavailable and a decision is
                        disabled. Reload the run to try the read again.
                      </p>
                    )}
                    <input
                      value={approvalFeedback}
                      onChange={(e) => setApprovalFeedback(e.target.value)}
                      placeholder="Feedback for the approver decision (optional)"
                      className={inputCls}
                    />
                    <div className="flex gap-2 flex-wrap">
                      {activeRun.waiting_nodes.map((nodeId) => {
                        const revision = activeRun.approval_revisions[nodeId];
                        const unavailable = revision === undefined;
                        return (
                          <span key={nodeId} className="flex gap-1.5">
                            <Btn
                              variant="ghost"
                              disabled={unavailable}
                              onClick={() => void onApproval(nodeId, true)}
                              title={
                                unavailable
                                  ? `No approval revision for ${nodeId} is loaded; reload the run before deciding`
                                  : `Approve ${nodeId}`
                              }
                            >
                              <Check className="size-3.5" /> Approve {nodeId}
                            </Btn>
                            <Btn
                              variant="danger"
                              disabled={unavailable}
                              onClick={() => void onApproval(nodeId, false)}
                              title={
                                unavailable
                                  ? `No approval revision for ${nodeId} is loaded; reload the run before deciding`
                                  : `Deny ${nodeId}`
                              }
                            >
                              <X className="size-3.5" /> Deny
                            </Btn>
                          </span>
                        );
                      })}
                    </div>
                  </div>
                )}
              {/* A waiting run whose node list is empty: say the Gateway named
                  none instead of rendering no approval surface at all. */}
              {activeRun.status === "waiting_approval" &&
                activeRun.waiting_nodes.length === 0 && (
                  <p className="text-xs text-muted-foreground">
                    This run is waiting for approval, but the Gateway named no
                    waiting node, so there is nothing to decide here. Reload the
                    run or open its event log.
                  </p>
                )}

              {/* Per-node states (server truth) */}
              <div className="space-y-1">
                <p className="text-xs font-semibold">Node states</p>
                <div className="flex gap-1.5 flex-wrap">
                  {Object.entries(activeRun.node_states).map(
                    ([nodeId, state]) => (
                      <span
                        key={nodeId}
                        className="inline-flex items-center gap-1 rounded-lg border border-border/50 px-2 py-0.5 text-xs font-mono"
                      >
                        {nodeId}
                        <Badge tone={statusTone(state)}>{state}</Badge>
                      </span>
                    ),
                  )}
                </div>
              </div>

              {/* Run history — status transitions journaled by the engine */}
              {activeRun.history.length > 0 && (
                <div className="space-y-0.5">
                  <p className="text-xs font-semibold">History</p>
                  {activeRun.history.map((h) => (
                    <p
                      key={`${optStr(h["from"]) ?? "?"}-${optStr(h["to"]) ?? "?"}-${optStr(h["timestamp"]) ?? ""}`}
                      className="text-xs font-mono text-muted-foreground break-all"
                    >
                      {optStr(h["from"]) ?? "?"} → {optStr(h["to"]) ?? "?"}
                      {typeof h["reason"] === "string" ? ` — ${h["reason"]}` : ""}
                      {typeof h["timestamp"] === "string"
                        ? ` · ${fmtIso(h["timestamp"])}`
                        : ""}
                    </p>
                  ))}
                </div>
              )}

              {/* Patch results — the posted object is merged into the run's results map */}
              <details className="rounded-lg border border-border/50 p-2.5">
                <summary className="text-xs font-semibold cursor-pointer">
                  Patch run results (advanced)
                </summary>
                <div className="mt-2 space-y-2">
                  <p className="text-xs text-muted-foreground">
                    Provide one JSON object; each key is merged into the run&apos;s
                    results map (node id → result). This route does not edit the
                    graph, so there is no patch status or new graph version.
                  </p>
                  <textarea
                    value={patchText}
                    onChange={(e) => setPatchText(e.target.value)}
                    rows={4}
                    placeholder='{"n1": {"status": "skipped"}}'
                    className={`${inputCls} font-mono`}
                  />
                  <Btn variant="ghost" onClick={() => void onPatch()}>
                    Merge results patch
                  </Btn>
                </div>
              </details>

              {/* Event log (in-memory) */}
              {events && (
                <div className="space-y-1">
                  <p className="text-xs font-semibold">
                    Events: {events.count} recorded
                  </p>
                  {[...events.events]
                    .reverse()
                    .slice(0, 50)
                    .map((e) => (
                      <p
                        key={e.event_id}
                        className="text-xs font-mono text-muted-foreground break-all"
                        title={JSON.stringify(e.payload)}
                      >
                        {fmtIso(e.timestamp)} · {e.event_type}
                      </p>
                    ))}
                  {events.count > 50 && (
                    <p className="text-xs text-muted-foreground">
                      showing newest 50 of {events.count}
                    </p>
                  )}
                </div>
              )}

              {/* Durable (JSONL) event log + corrupt-tail disclosures */}
              {durableEvents && (
                <div className="space-y-1">
                  <p className="text-xs font-semibold">
                    Durable log: {durableEvents.count} record(s)
                  </p>
                  {durableEvents.corrupt_tail.length > 0 &&
                    durableEvents.corrupt_tail.map((c) => (
                      <p
                        key={`${optStr(c["line_number"], { coerce: true, fallback: "" }) || "line"}-${optStr(c["error"]) ?? JSON.stringify(c) ?? ""}`}
                        className="text-xs text-destructive break-all"
                      >
                        corrupt tail
                        {typeof c["line_number"] === "number"
                          ? ` line ${c["line_number"]}`
                          : ""}
                        : {optStr(c["error"]) ?? JSON.stringify(c) ?? ""}
                      </p>
                    ))}
                  {[...durableEvents.events]
                    .reverse()
                    .slice(0, 50)
                    .map((e) => (
                      <p
                        key={JSON.stringify(e)}
                        className="text-xs font-mono text-muted-foreground break-all"
                        title={JSON.stringify(e)}
                      >
                        {JSON.stringify(e).slice(0, 160)}
                      </p>
                    ))}
                </div>
              )}

              {/* Run inspector: report, history, executors, fork, dry run,
                  suspend/resume, and external signals. Rendered here rather
                  than as its own workspace view so it is reachable for
                  whichever run is selected. */}
              {activeRunId && activeRun && (
                <WorkflowRunInspector
                  runId={activeRunId}
                  workflowId={activeRun.workflow_id}
                  run={activeRun}
                  onRunChange={(next) => {
                    // A response without a run id must never create an "" entry.
                    if (next.run_id)
                      setRuns((prev) => ({ ...prev, [next.run_id]: next }));
                  }}
                  onNotice={props.onNotice}
                />
              )}

              {/* Replay report */}
              {replay && (
                <div className="rounded-lg border border-border/50 bg-muted/30 p-2.5 space-y-1 text-xs">
                  <p className="flex items-center gap-2 flex-wrap">
                    <span className="font-semibold">Replay report</span>
                    <Badge tone={replay.replayable ? "green" : "amber"}>
                      {replay.replayable ? "replayable" : "not replayable"}
                    </Badge>
                    <span>{replay.events} event(s) in the run log</span>
                  </p>
                  <p className="text-muted-foreground">
                    This route reports replayability and lists the event log; it
                    does not compare a folded replay against the live run, so no
                    match/mismatch verdict is shown.
                  </p>
                  {replay.history.length > 0 && (
                    <details>
                      <summary className="cursor-pointer text-muted-foreground">
                        History ({replay.history.length})
                      </summary>
                      {replay.history.map((e) => (
                        <p
                          key={`${e.seq}-${e.event_id}`}
                          className="text-xs font-mono text-muted-foreground break-all"
                        >
                          {e.seq} · {e.event_type} · {e.node_id ?? "—"} ·{" "}
                          {e.created_at}
                        </p>
                      ))}
                    </details>
                  )}
                </div>
              )}

              {/* Projection report */}
              {project && (
                <p className="text-xs text-muted-foreground">
                  Projection: status {project.status} · last seq{" "}
                  {project.last_seq} · {project.event_count} event(s) · graphs [
                  {project.graph_versions.join(", ")}] · definition recorded:{" "}
                  {project.definition_recorded ? "yes" : "no"}
                </p>
              )}
            </Block>
          )}
        </>
      )}
    </div>
  );
}

/* ══ Panel 2: Goals & Missions ══════════════════════════════════════ */

function GoalsPanel(props: {
  view: GoalsView;
  refreshKey: number;
  onNotice: (m: string) => void;
}) {
  const [contracts, setContracts] = useState<GoalContract[]>([]);
  const [contractsLoading, setContractsLoading] = useState(true);
  const [contractsError, setContractsError] = useState<string | null>(null);
  const [missions, setMissions] = useState<Mission[]>([]);
  const [missionsLoading, setMissionsLoading] = useState(true);
  const [missionsError, setMissionsError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  // The action that produced `actionError`, so "Try again" re-runs it rather
  // than merely dismissing the message.
  const [actionRetry, setActionRetry] = useState<(() => void) | null>(null);
  const [showCreateContract, setShowCreateContract] = useState(false);
  const [newObjective, setNewObjective] = useState("");
  const [plansByContract, setPlansByContract] = useState<
    Record<string, PlanVersion[]>
  >({});
  const [attemptsByPlan, setAttemptsByPlan] = useState<
    Record<string, TaskAttempt[]>
  >({});
  const [planDrafts, setPlanDrafts] = useState<Record<string, string>>({});
  const [intentDrafts, setIntentDrafts] = useState<Record<string, string>>({});
  const [attemptTarget, setAttemptTarget] = useState<
    Record<string, AttemptStatus>
  >({});
  const [missionTarget, setMissionTarget] = useState<Record<string, string>>(
    {},
  );
  const [threadDrafts, setThreadDrafts] = useState<Record<string, string>>({});
  const [audit, setAudit] = useState({ goal: "", subtasks: "" });
  const [report, setReport] = useState<IntegrityReport | null>(null);
  const [auditing, setAuditing] = useState(false);

  const loadContracts = useCallback(async () => {
    setContractsLoading(true);
    setContractsError(null);
    try {
      setContracts(await listGoalContracts());
    } catch (e) {
      setContractsError(errMsg(e));
    } finally {
      setContractsLoading(false);
    }
  }, []);

  const loadMissions = useCallback(async () => {
    setMissionsLoading(true);
    setMissionsError(null);
    try {
      setMissions(await listMissions());
    } catch (e) {
      setMissionsError(errMsg(e));
    } finally {
      setMissionsLoading(false);
    }
  }, []);

  useEffect(() => {
    // External reads: the loaders update state only after the API answers.
    // `props.refreshKey` is the header Refresh nonce; reading it here keeps
    // the dependency honest (each click re-reads).
    void props.refreshKey;
    void (async () => {
      await Promise.all([loadContracts(), loadMissions()]);
    })();
  }, [loadMissions, loadContracts, props.refreshKey]);

  const act = async (fn: () => Promise<void>) => {
    setActionError(null);
    setActionRetry(null);
    try {
      await fn();
    } catch (e) {
      setActionError(errMsg(e));
      setActionRetry(() => () => void act(fn));
    }
  };

  const onAddContract = () =>
    act(async () => {
      if (!newObjective.trim()) throw new Error("Write the objective first.");
      const contract = await createGoalContract(newObjective.trim());
      props.onNotice(
        `Contract created — "${contract.objective}" (${contract.status}).`,
      );
      setNewObjective("");
      setShowCreateContract(false);
      await loadContracts();
    });

  const onSavePlan = (contractId: string) =>
    act(async () => {
      const raw = planDrafts[contractId]?.trim();
      if (!raw)
        throw new Error('Plan content is required, e.g. {"steps": ["…"]}.');
      const parsed = parseJson(raw, "Plan content") as Record<string, unknown>;
      const plan = await createGoalPlan(contractId, parsed);
      setPlansByContract((prev) => ({
        ...prev,
        [contractId]: [...(prev[contractId] ?? []), plan],
      }));
      setPlanDrafts((prev) => ({ ...prev, [contractId]: "" }));
      props.onNotice(`Plan v${plan.version} created (${plan.status}).`);
    });

  const onApprovePlan = (contractId: string, version: number) =>
    act(async () => {
      const plan = await approveGoalPlan(contractId, version);
      setPlansByContract((prev) => ({
        ...prev,
        [contractId]: (prev[contractId] ?? []).map((p) =>
          p.id === plan.id ? plan : p,
        ),
      }));
      props.onNotice(`Plan v${plan.version} is now "${plan.status}".`);
    });

  const onStartAttempt = (contractId: string, planId: string) =>
    act(async () => {
      const intent = (intentDrafts[planId] ?? "").trim();
      if (!intent) throw new Error("Describe the attempt's intent first.");
      const attempt = await createGoalAttempt(contractId, planId, intent);
      setAttemptsByPlan((prev) => ({
        ...prev,
        [planId]: [...(prev[planId] ?? []), attempt],
      }));
      setIntentDrafts((prev) => ({ ...prev, [planId]: "" }));
      props.onNotice(`Attempt ${attempt.id} created (${attempt.status}).`);
    });

  const onAttemptTransition = (contractId: string, attempt: TaskAttempt) =>
    act(async () => {
      const to = attemptTarget[attempt.id] ?? "running";
      const updated = await transitionGoalAttempt(contractId, attempt.id, to);
      setAttemptsByPlan((prev) => ({
        ...prev,
        [updated.plan_id]: (prev[updated.plan_id] ?? []).map((a) =>
          a.id === updated.id ? updated : a,
        ),
      }));
      props.onNotice(`Attempt ${updated.id} → "${updated.status}".`);
    });

  const onAudit = () =>
    act(async () => {
      const goal = audit.goal.trim();
      if (!goal) throw new Error("Write the mission goal to audit against.");
      const subtasks = audit.subtasks
        .split("\n")
        .map((s) => s.trim())
        .filter(Boolean);
      setAuditing(true);
      try {
        setReport(await auditGoalIntegrity(goal, subtasks));
      } finally {
        setAuditing(false);
      }
    });

  const onAddMission = () =>
    act(async () => {
      if (!newObjective.trim())
        throw new Error("Write the mission objective first.");
      const mission = await createMission(newObjective.trim());
      props.onNotice(
        `Mission ${mission.mission_id} created (${mission.status}).`,
      );
      await loadMissions();
    });

  const onMissionTransition = (mission: Mission) =>
    act(async () => {
      const to = missionTarget[mission.mission_id] ?? "active";
      const updated = await transitionMission(mission.mission_id, to);
      props.onNotice(`Mission ${updated.mission_id} → "${updated.status}".`);
      await loadMissions();
    });

  const onAttachThread = (missionId: string) =>
    act(async () => {
      const threadId = (threadDrafts[missionId] ?? "").trim();
      if (!threadId) throw new Error("Paste the thread id to attach.");
      const updated = await attachMissionThread(missionId, threadId);
      setThreadDrafts((prev) => ({ ...prev, [missionId]: "" }));
      props.onNotice(
        `Thread attached — mission now has ${updated.thread_ids.length} thread(s).`,
      );
      await loadMissions();
    });

  return (
    <div className="space-y-4">
      {actionError && (
        <ErrorBox message={actionError} onRetry={actionRetry ?? undefined} />
      )}

      {props.view === "goals" && (
        <>
          {/* Goal contracts — /goals/contracts */}
          <Block title="Goal contracts">
            <div className="flex items-center gap-2 flex-wrap">
              <Btn onClick={() => setShowCreateContract((v) => !v)}>
                <Plus className="size-3.5" /> New contract
              </Btn>
            </div>
            {showCreateContract && (
              <div className="flex gap-2 items-end flex-wrap">
                <div className="flex-1 min-w-56">
                  <Field
                    label="Objective"
                    hint="The goal this contract commits to."
                  >
                    <input
                      value={newObjective}
                      onChange={(e) => setNewObjective(e.target.value)}
                      placeholder="Ship the weekly digest feature"
                      className={inputCls}
                    />
                  </Field>
                </div>
                <Btn onClick={() => void onAddContract()}>Create</Btn>
              </div>
            )}
            <StateBoundary
              loading={contractsLoading}
              error={contractsError}
              empty={contracts.length === 0}
              onRetry={() => void loadContracts()}
              skeleton={<SkeletonList rows={2} />}
              emptyState={
                <EmptyState
                  title="No goal contracts yet"
                  hint="A contract pins an objective you can plan against and track attempts on."
                  action={
                    <Btn onClick={() => setShowCreateContract(true)}>
                      <Plus className="size-3.5" /> New contract
                    </Btn>
                  }
                />
              }
            >
              <div className="space-y-2">
                {contracts.map((c) => (
                  <div
                    key={c.id}
                    className="rounded-lg border border-border/50 p-3 space-y-2"
                  >
                    <div className="flex items-center gap-2 flex-wrap">
                      <p className="text-xs font-semibold flex-1 min-w-40">
                        {c.objective}
                      </p>
                      <Badge tone={statusTone(c.status)}>{c.status}</Badge>
                    </div>
                    <p className="text-xs font-mono text-muted-foreground">
                      {c.id} · created {fmtEpoch(c.created_at)}
                    </p>

                    {/* Plans created this session (API has no list-plans route) */}
                    {(plansByContract[c.id] ?? []).map((p) => (
                      <div
                        key={p.id}
                        className="rounded-md border border-border/40 bg-muted/20 p-2 space-y-1.5"
                      >
                        <p className="text-xs flex items-center gap-2 flex-wrap">
                          <span className="font-mono font-semibold">
                            plan v{p.version}
                          </span>
                          <Badge tone={statusTone(p.status)}>{p.status}</Badge>
                        </p>
                        <p
                          className="text-xs font-mono text-muted-foreground break-all"
                          title={JSON.stringify(p.content)}
                        >
                          {JSON.stringify(p.content).slice(0, 140)}
                        </p>
                        <div className="flex gap-2 flex-wrap items-end">
                          {p.status === "draft" && (
                            <Btn
                              variant="ghost"
                              onClick={() => void onApprovePlan(c.id, p.version)}
                            >
                              <Check className="size-3.5" /> Approve v{p.version}
                            </Btn>
                          )}
                          <div className="flex-1 min-w-44">
                            <Field label="New attempt intent">
                              <input
                                value={intentDrafts[p.id] ?? ""}
                                onChange={(e) =>
                                  setIntentDrafts((prev) => ({
                                    ...prev,
                                    [p.id]: e.target.value,
                                  }))
                                }
                                placeholder="What this attempt will do"
                                className={inputCls}
                              />
                            </Field>
                          </div>
                          <Btn
                            variant="ghost"
                            onClick={() => void onStartAttempt(c.id, p.id)}
                          >
                            Start attempt
                          </Btn>
                        </div>
                        {(attemptsByPlan[p.id] ?? []).map((a) => (
                          <div
                            key={a.id}
                            className="flex items-center gap-2 flex-wrap text-xs"
                          >
                            <span className="font-mono">{a.id}</span>
                            <Badge tone={statusTone(a.status)}>{a.status}</Badge>
                            <span
                              className="text-muted-foreground flex-1 min-w-24 truncate"
                              title={a.intent}
                            >
                              {a.intent}
                            </span>
                            <select
                              value={attemptTarget[a.id] ?? a.status}
                              onChange={(e) =>
                                setAttemptTarget((prev) => ({
                                  ...prev,
                                  [a.id]: e.target.value as AttemptStatus,
                                }))
                              }
                              className={`${inputCls} w-auto py-1`}
                            >
                              {ATTEMPT_STATUSES.map((s) => (
                                <option key={s} value={s}>
                                  {s}
                                </option>
                              ))}
                            </select>
                            <Btn
                              variant="ghost"
                              onClick={() => void onAttemptTransition(c.id, a)}
                            >
                              Apply
                            </Btn>
                          </div>
                        ))}
                      </div>
                    ))}

                    {/* Create plan (content JSON) */}
                    <div className="space-y-1.5">
                      <Field
                        label="Plan content (JSON)"
                        hint='The server stores exactly this object, e.g. {"steps": […]}.'
                      >
                        <textarea
                          value={planDrafts[c.id] ?? ""}
                          onChange={(e) =>
                            setPlanDrafts((prev) => ({
                              ...prev,
                              [c.id]: e.target.value,
                            }))
                          }
                          rows={2}
                          placeholder='{"steps": ["design", "build", "verify"]}'
                          className={`${inputCls} font-mono`}
                        />
                      </Field>
                      <Btn variant="ghost" onClick={() => void onSavePlan(c.id)}>
                        Save plan version
                      </Btn>
                    </div>
                  </div>
                ))}
                <p className="text-xs text-muted-foreground">
                  Note: the API exposes no “list plans/attempts” route
                  (goal_contracts.py has no GET for them), so plans and attempts
                  appear here only after you create them in this session — ids
                  come from the create responses.
                </p>
              </div>
            </StateBoundary>
          </Block>

          {/* Goal integrity audit — POST /goal-integrity/audit */}
          <Block
            title="Goal-integrity audit"
            description="Check proposed subtasks against a mission for semantic drift, scope creep and overengineering — scored by the server (0.0 aligned → 1.0 diverged)."
          >
            <Field label="Mission goal">
              <textarea
                value={audit.goal}
                onChange={(e) => setAudit({ ...audit, goal: e.target.value })}
                rows={2}
                placeholder="Ship a weekly customer digest email"
                className={inputCls}
              />
            </Field>
            <Field label="Subtasks" hint="One per line.">
              <textarea
                value={audit.subtasks}
                onChange={(e) =>
                  setAudit({ ...audit, subtasks: e.target.value })
                }
                rows={3}
                placeholder={
                  "Build the email template\nAdd a kafka event stream\nWrite tests"
                }
                className={inputCls}
              />
            </Field>
            <Btn onClick={() => void onAudit()} disabled={auditing}>
              {auditing ? "Auditing…" : "Audit subtasks"}
            </Btn>
            {report && (
              <div className="rounded-lg border border-border/50 bg-muted/30 p-2.5 space-y-1.5 text-xs">
                <p className="flex items-center gap-2 flex-wrap">
                  <span className="font-semibold">Report</span>
                  <Badge tone={report.is_aligned ? "green" : "red"}>
                    {report.is_aligned ? "aligned" : "MISALIGNED"}
                  </Badge>
                  <Badge tone={report.scope_creep_detected ? "amber" : "gray"}>
                    {report.scope_creep_detected
                      ? "scope creep detected"
                      : "no scope creep"}
                  </Badge>
                  <Badge
                    tone={report.overengineering_detected ? "amber" : "gray"}
                  >
                    {report.overengineering_detected
                      ? "overengineering detected"
                      : "no overengineering"}
                  </Badge>
                  <span>
                    drift score {report.drift_score} ·{" "}
                    {report.audited_subtasks_count} subtask(s)
                  </span>
                </p>
                {report.findings.map((f) => (
                  <p key={f} className="text-muted-foreground">
                    • {f}
                  </p>
                ))}
                {report.recommendations.map((r) => (
                  <p key={r} className="text-agent-status-attention">
                    → {r}
                  </p>
                ))}
                {report.flagged_tasks.map((t) => (
                  <p key={t.task_id} className="text-destructive break-all">
                    {t.task_id}: {t.reason} — “{t.description}”
                  </p>
                ))}
              </div>
            )}
          </Block>
        </>
      )}

      {props.view === "missions" && (
        <>
          {/* Missions — /missions */}
          <Block title="Missions">
            <div className="flex gap-2 items-end flex-wrap">
              <div className="flex-1 min-w-56">
                <Field
                  label="New mission objective"
                  hint="3–5000 chars (server limit)."
                >
                  <input
                    value={newObjective}
                    onChange={(e) => setNewObjective(e.target.value)}
                    placeholder="Migrate the billing service to the new API"
                    className={inputCls}
                  />
                </Field>
              </div>
              <Btn onClick={() => void onAddMission()}>
                <Plus className="size-3.5" /> Create mission
              </Btn>
            </div>
            <StateBoundary
              loading={missionsLoading}
              error={missionsError}
              empty={missions.length === 0}
              onRetry={() => void loadMissions()}
              skeleton={<SkeletonList rows={2} />}
              emptyState={
                <EmptyState
                  title="No missions yet"
                  hint="A mission is a long-lived objective above threads — it survives restarts and links the threads working toward it."
                />
              }
            >
              <div className="space-y-2">
                {missions.map((m) => (
                  <div
                    key={m.mission_id}
                    className="rounded-lg border border-border/50 p-3 space-y-2"
                  >
                    <div className="flex items-center gap-2 flex-wrap">
                      <p className="text-xs font-semibold flex-1 min-w-40">
                        {m.objective}
                      </p>
                      <Badge tone={statusTone(m.status)}>{m.status}</Badge>
                    </div>
                    <p className="text-xs font-mono text-muted-foreground">
                      {m.mission_id} · {m.thread_ids.length} thread(s) ·{" "}
                      {m.artifacts.length} artifact(s) · created{" "}
                      {fmtEpoch(m.created_at)}
                    </p>
                    {m.thread_ids.length > 0 && (
                      <p className="text-xs font-mono text-muted-foreground break-all">
                        threads: {m.thread_ids.join(", ")}
                      </p>
                    )}
                    <div className="flex gap-2 flex-wrap items-end">
                      <select
                        value={missionTarget[m.mission_id] ?? "active"}
                        onChange={(e) =>
                          setMissionTarget((prev) => ({
                            ...prev,
                            [m.mission_id]: e.target.value,
                          }))
                        }
                        className={`${inputCls} w-auto py-1`}
                        title="Values accepted by the transition route; the store rejects illegal transitions"
                      >
                        {MISSION_TRANSITION_TARGETS.map((t) => (
                          <option key={t} value={t}>
                            {t}
                          </option>
                        ))}
                      </select>
                      <Btn
                        variant="ghost"
                        onClick={() => void onMissionTransition(m)}
                      >
                        Transition
                      </Btn>
                      <div className="flex-1 min-w-44">
                        <Field label="Attach thread id">
                          <input
                            value={threadDrafts[m.mission_id] ?? ""}
                            onChange={(e) =>
                              setThreadDrafts((prev) => ({
                                ...prev,
                                [m.mission_id]: e.target.value,
                              }))
                            }
                            placeholder="thr-…"
                            className={inputCls}
                          />
                        </Field>
                      </div>
                      <Btn
                        variant="ghost"
                        onClick={() => void onAttachThread(m.mission_id)}
                      >
                        Attach
                      </Btn>
                    </div>
                  </div>
                ))}
                <p className="text-xs text-muted-foreground">
                  The server answers 404 when a transition is illegal for the
                  mission’s current status (missions.py refuses outside its
                  documented state machine) — nothing is applied client-side.
                </p>
              </div>
            </StateBoundary>
          </Block>
        </>
      )}
    </div>
  );
}

/* ══ Panel 3: Checkpoints & Jobs ════════════════════════════════════ */

function OpsPanel(props: {
  refreshKey: number;
  onNotice: (m: string) => void;
}) {
  const [checkpoints, setCheckpoints] = useState<Checkpoint[]>([]);
  const [cpLoading, setCpLoading] = useState(true);
  const [cpError, setCpError] = useState<string | null>(null);
  const [diffs, setDiffs] = useState<Record<string, CheckpointDiff>>({});
  const [cpDraft, setCpDraft] = useState({ label: "", rootPath: "." });
  const [jobs, setJobs] = useState<JobRecord[]>([]);
  const [jobsLoading, setJobsLoading] = useState(true);
  const [jobsError, setJobsError] = useState<string | null>(null);
  const [jobStatus, setJobStatus] = useState("");
  const [logs, setLogs] = useState<Record<string, JobLogs>>({});
  const [jobDraft, setJobDraft] = useState({
    command: "",
    title: "",
    priority: "normal",
    timeout: 300,
  });
  const [actionError, setActionError] = useState<string | null>(null);
  // The action that produced `actionError`, so "Try again" re-runs it rather
  // than merely dismissing the message.
  const [actionRetry, setActionRetry] = useState<(() => void) | null>(null);
  /** The checkpoint staged for rollback; the ConfirmDialog owns the decision. */
  const [rollbackTarget, setRollbackTarget] = useState<string | null>(null);

  const loadCheckpoints = useCallback(async () => {
    setCpLoading(true);
    setCpError(null);
    try {
      setCheckpoints(await listCheckpoints());
    } catch (e) {
      setCpError(errMsg(e));
    } finally {
      setCpLoading(false);
    }
  }, []);

  // The mount-time read must not re-run on every filter change; the read still
  // needs the live filter, so it reads this ref.
  const jobStatusRef = useRef(jobStatus);
  useEffect(() => {
    jobStatusRef.current = jobStatus;
  }, [jobStatus]);

  const loadJobs = useCallback(async () => {
    setJobsLoading(true);
    setJobsError(null);
    try {
      const status = jobStatusRef.current;
      setJobs(await listJobs(status ? { status } : {}));
    } catch (e) {
      setJobsError(errMsg(e));
    } finally {
      setJobsLoading(false);
    }
  }, []);

  useEffect(() => {
    // External reads: the loaders update state only after the API answers.
    // `props.refreshKey` is the header Refresh nonce; reading it here keeps
    // the dependency honest (each click re-reads).
    void props.refreshKey;
    void (async () => {
      await Promise.all([loadCheckpoints(), loadJobs()]);
    })();
  }, [loadJobs, loadCheckpoints, props.refreshKey]);

  const act = async (fn: () => Promise<void>) => {
    setActionError(null);
    setActionRetry(null);
    try {
      await fn();
    } catch (e) {
      setActionError(errMsg(e));
      setActionRetry(() => () => void act(fn));
    }
  };

  const checkpointRoot = (checkpointId: string) =>
    checkpoints.find((checkpoint) => checkpoint.checkpoint_id === checkpointId)
      ?.root_path || ".";

  const onCreateCheckpoint = () =>
    act(async () => {
      if (!cpDraft.label.trim())
        throw new Error("Give the checkpoint a label.");
      const created = await createCheckpoint(
        cpDraft.label.trim(),
        cpDraft.rootPath.trim() || ".",
      );
      props.onNotice(
        `Checkpoint ${created.checkpoint_id} created — ${created.files_count} file(s).`,
      );
      setCpDraft({ label: "", rootPath: cpDraft.rootPath });
      await loadCheckpoints();
    });

  const onDiff = (checkpointId: string) =>
    act(async () => {
      const diff = await getCheckpointDiff(
        checkpointId,
        checkpointRoot(checkpointId),
      );
      setDiffs((prev) => ({ ...prev, [checkpointId]: diff }));
    });

  const onRollback = (checkpointId: string) =>
    act(async () => {
      const result = await rollbackCheckpoint(
        checkpointId,
        checkpointRoot(checkpointId),
      );
      props.onNotice(
        `Rolled back to ${result.checkpoint_id} — ${result.restored_files_count} file(s) restored.`,
      );
      await loadCheckpoints();
    });

  const onSubmitJob = () =>
    act(async () => {
      if (!jobDraft.command.trim())
        throw new Error("Enter the command to run.");
      const result = await submitJob({
        command: jobDraft.command.trim(),
        ...(jobDraft.title.trim() ? { title: jobDraft.title.trim() } : {}),
        priority: jobDraft.priority,
        timeout_seconds: Number(jobDraft.timeout) || 300,
      });
      props.onNotice(
        `Job ${result.job_id} queued as "${result.title}" (${result.priority}).`,
      );
      await loadJobs();
    });

  const onLogs = (jobId: string) =>
    act(async () => {
      const jobLogs = await getJobLogs(jobId);
      setLogs((prev) => ({ ...prev, [jobId]: jobLogs }));
    });

  const onCancelJob = (jobId: string) =>
    act(async () => {
      const result = await cancelJob(jobId);
      props.onNotice(`Job ${result.job_id} → ${result.status}.`);
      await loadJobs();
    });

  return (
    <div className="space-y-4">
      {actionError && (
        <ErrorBox message={actionError} onRetry={actionRetry ?? undefined} />
      )}

      {/* Checkpoints — /checkpoints */}
      <Block title="Checkpoints (git-shadow snapshots)">
        <div className="flex gap-2 items-end flex-wrap">
          <div className="flex-1 min-w-44">
            <Field label="Label">
              <input
                value={cpDraft.label}
                onChange={(e) =>
                  setCpDraft({ ...cpDraft, label: e.target.value })
                }
                placeholder="Before billing refactor"
                className={inputCls}
              />
            </Field>
          </div>
          <div className="min-w-32">
            <Field label="Root path" hint="Server-side working directory.">
              <input
                value={cpDraft.rootPath}
                onChange={(e) =>
                  setCpDraft({ ...cpDraft, rootPath: e.target.value })
                }
                className={`${inputCls} font-mono`}
              />
            </Field>
          </div>
          <Btn onClick={() => void onCreateCheckpoint()}>
            <Plus className="size-3.5" /> Create checkpoint
          </Btn>
        </div>
        <StateBoundary
          loading={cpLoading}
          error={cpError}
          empty={checkpoints.length === 0}
          onRetry={() => void loadCheckpoints()}
          skeleton={<SkeletonList rows={2} />}
          emptyState={
            <EmptyState
              title="No checkpoints yet"
              hint="A checkpoint snapshots workspace files so you can diff or roll back in one click. Checkpoints live in this backend process only — they are not persisted across restarts."
            />
          }
        >
          <div className="space-y-2">
            {checkpoints.map((c) => {
              const diff = diffs[c.checkpoint_id];
              return (
                <div
                  key={c.checkpoint_id}
                  className="rounded-lg border border-border/50 p-3 space-y-1.5"
                >
                  <div className="flex items-center gap-2 flex-wrap">
                    <p className="text-xs font-semibold flex-1 min-w-40">
                      {c.label}
                    </p>
                    <Badge tone="gray">{c.files_count} file(s)</Badge>
                    <Badge
                      tone={
                        c.test_passed === true
                          ? "green"
                          : c.test_passed === false
                            ? "red"
                            : "gray"
                      }
                    >
                      {c.test_passed === true
                        ? "tests passed"
                        : c.test_passed === false
                          ? `tests failed (${c.failure_count})`
                          : "tests not run"}
                    </Badge>
                  </div>
                  <p className="text-xs font-mono text-muted-foreground break-all">
                    {c.checkpoint_id} · {fmtEpoch(c.created_at)}
                    {c.git_ref ? ` · ${c.git_ref}` : " · no git ref"}
                  </p>
                  <div className="flex gap-2 flex-wrap">
                    <Btn variant="ghost" onClick={() => void onDiff(c.checkpoint_id)}>
                      <GitCompare className="size-3.5" /> Diff
                    </Btn>
                    <Btn
                      variant="danger"
                      onClick={() => setRollbackTarget(c.checkpoint_id)}
                      title="Overwrites current files covered by this checkpoint"
                    >
                      <RotateCcw className="size-3.5" /> Roll back
                    </Btn>
                  </div>
                  {diff && (
                    <div className="space-y-1">
                      <p className="text-xs font-semibold">
                        {diff.diff_count} file(s) differ from current workspace
                      </p>
                      {Object.entries(diff.diffs).map(([file, diff]) => (
                        <details
                          key={file}
                          className="rounded border border-border/40 p-1.5"
                        >
                          <summary className="text-xs font-mono cursor-pointer">
                            {file}
                          </summary>
                          <pre className="text-xs font-mono text-muted-foreground whitespace-pre-wrap break-all max-h-64 overflow-y-auto">
                            {diff}
                          </pre>
                        </details>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </StateBoundary>
      </Block>

      {/* Jobs — /jobs */}
      <Block title="Background jobs">
        <SettingsRow
          label="Status filter"
          description="Narrow the queue to one job status."
        >
          <div className="flex items-center gap-2 flex-wrap">
            <select
              value={jobStatus}
              onChange={(e) => {
                setJobStatus(e.target.value);
              }}
              className={`${inputCls} w-auto py-1`}
              title="Filter by status"
            >
              <option value="">all statuses</option>
              {[
                "queued",
                "running",
                "completed",
                "failed",
                "timed_out",
                "cancelled",
              ].map((s) => (
                <option key={s} value={s}>
                  {s}
                </option>
              ))}
            </select>
            <Btn variant="ghost" onClick={() => void loadJobs()}>
              <RefreshCw className="size-3.5" /> Reload
            </Btn>
          </div>
        </SettingsRow>
        <p className="text-xs text-muted-foreground">
          Submitting a host job requires an authenticated operator session — the
          server enforces this (jobs.py) and the API answers 403 otherwise.
        </p>
        <div className="grid grid-cols-1 sm:grid-cols-4 gap-3">
          <div className="sm:col-span-2">
            <Field
              label="Command"
              hint="Shell string or command to run on the host."
            >
              <input
                value={jobDraft.command}
                onChange={(e) =>
                  setJobDraft({ ...jobDraft, command: e.target.value })
                }
                placeholder="node --version"
                className={`${inputCls} font-mono`}
              />
            </Field>
          </div>
          <Field label="Title">
            <input
              value={jobDraft.title}
              onChange={(e) =>
                setJobDraft({ ...jobDraft, title: e.target.value })
              }
              placeholder="Check node version"
              className={inputCls}
            />
          </Field>
          <Field label="Priority">
            <select
              value={jobDraft.priority}
              onChange={(e) =>
                setJobDraft({ ...jobDraft, priority: e.target.value })
              }
              className={inputCls}
            >
              {["critical", "high", "normal", "low"].map((p) => (
                <option key={p} value={p}>
                  {p}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <Btn onClick={() => void onSubmitJob()}>
          <Plus className="size-3.5" /> Submit job
        </Btn>

        <StateBoundary
          loading={jobsLoading}
          error={jobsError}
          empty={jobs.length === 0}
          onRetry={() => void loadJobs()}
          skeleton={<SkeletonList rows={2} />}
          emptyState={
            <EmptyState
              title={
                jobStatus
                  ? `No jobs with status "${jobStatus}"`
                  : "No background jobs"
              }
              hint={
                jobStatus
                  ? "Clear the filter to see everything in the queue."
                  : "Jobs submitted through the API show up here with live status, logs and cancellation."
              }
            />
          }
        >
          <div className="space-y-2">
            {jobs.map((j) => {
              const log = logs[j.job_id];
              return (
                <div
                  key={j.job_id}
                  className="rounded-lg border border-border/50 p-3 space-y-1.5"
                >
                  <div className="flex items-center gap-2 flex-wrap">
                    <p className="text-xs font-semibold flex-1 min-w-40">
                      {j.title ?? j.job_id}
                    </p>
                    <Badge tone={statusTone(j.status)}>{j.status}</Badge>
                    {j.exit_code !== null && (
                      <Badge tone={j.exit_code === 0 ? "green" : "red"}>
                        exit {j.exit_code}
                      </Badge>
                    )}
                    {j.execution_seconds !== null && (
                      <Badge tone="gray">
                        {j.execution_seconds.toFixed(1)}s
                      </Badge>
                    )}
                  </div>
                  <p className="text-xs font-mono text-muted-foreground break-all">
                    {j.job_id} · started {fmtEpoch(j.started_at)} · finished{" "}
                    {fmtEpoch(j.completed_at)}
                  </p>
                  {j.error && (
                    <p className="text-xs text-destructive break-all">
                      {j.error}
                    </p>
                  )}
                  <div className="flex gap-2 flex-wrap">
                    <Btn variant="ghost" onClick={() => void onLogs(j.job_id)}>
                      <ScrollText className="size-3.5" /> Logs
                    </Btn>
                    {(j.status === "queued" || j.status === "running") && (
                      <Btn
                        variant="danger"
                        onClick={() => void onCancelJob(j.job_id)}
                      >
                        Cancel job
                      </Btn>
                    )}
                  </div>
                  {log && (
                    <div className="rounded border border-border/40 bg-muted/20 p-2 space-y-1">
                      <p className="text-xs font-semibold">
                        logs · {log.status}
                        {log.exit_code !== null
                          ? ` · exit ${log.exit_code}`
                          : ""}
                      </p>
                      <pre className="text-xs font-mono whitespace-pre-wrap break-all max-h-52 overflow-y-auto">
                        {log.stdout || "(no stdout)"}
                      </pre>
                      {log.stderr && (
                        <pre className="text-xs font-mono text-destructive whitespace-pre-wrap break-all max-h-32 overflow-y-auto">
                          {log.stderr}
                        </pre>
                      )}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </StateBoundary>
      </Block>

      <ConfirmDialog
        open={rollbackTarget !== null}
        onCancel={() => setRollbackTarget(null)}
        onConfirm={async () => {
          const target = rollbackTarget;
          if (!target) return;
          await onRollback(target);
          setRollbackTarget(null);
        }}
        title={
          rollbackTarget
            ? `Roll the workspace back to ${rollbackTarget}?`
            : "Roll back this checkpoint?"
        }
        description="Current files covered by that checkpoint will be overwritten."
        confirmLabel="Roll back"
        destructive
      />
    </div>
  );
}
