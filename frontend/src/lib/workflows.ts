// lib/workflows.ts — real-API client for the workflow routes served by
// phoenix-api-execution (crates/hosts/phoenix-api-execution/src/execution/
// workflows.rs) plus the checkpoints and jobs routes that share the Workflows
// section's execution surface. Every mapping mirrors the JSON the Rust
// handlers actually emit (run_json, workflow_json, event_json, …).
// Nothing is synthesized when the server omits a value: absent booleans stay
// false, absent lists stay empty, and a capability the route does not provide
// is never rendered as a result.

import { text } from "./api-envelope";
import { asList, get, pick, send } from "./http";

/* ── Workflow definitions ────────────────────────────────────────────── */

export interface WorkflowListItem {
  id: string;
  name: string;
  /** The server's version, or null when this Gateway sends none. */
  version: string | null;
  description: string;
  /**
   * The server's node count, else the graph's own node count, else null.
   * The Rust list rows carry no `node_count` field but do carry the graph;
   * defaulting to 0 printed "0 node(s)" for a workflow that has nodes.
   */
  node_count: number | null;
}

/** Count the nodes of a graph object, or null when the graph has no readable nodes. */
function graphNodeCount(graph: unknown): number | null {
  if (!graph || typeof graph !== "object" || Array.isArray(graph)) return null;
  const nodes = (graph as Record<string, unknown>)["nodes"];
  if (Array.isArray(nodes)) return nodes.length;
  if (nodes && typeof nodes === "object") {
    return Object.keys(nodes as Record<string, unknown>).length;
  }
  return null;
}

function toWorkflowListItem(w: Record<string, unknown>): WorkflowListItem {
  const reportedCount = w["node_count"];
  const nodeCount =
    typeof reportedCount === "number" && Number.isFinite(reportedCount)
      ? reportedCount
      : graphNodeCount(w["graph"]);
  const version = w["version"];
  return {
    id: String(pick(w, ["id"], "")),
    name: String(pick(w, ["name"], "")),
    version: typeof version === "string" && version.length > 0 ? version : null,
    description: String(pick(w, ["description"], "")),
    node_count: nodeCount,
  };
}

/** GET /workflows → { workflows: [{id,name,version,description,node_count}], count } (workflows.py:119) */
export async function listWorkflows(): Promise<WorkflowListItem[]> {
  const d = await get<unknown>("/workflows");
  return asList(d, ["workflows", "data"]).map(toWorkflowListItem);
}

interface WorkflowGraphNode {
  id: string;
  type: string;
  executor?: string | undefined;
  requires_approval?: boolean | undefined;
  status?: string | undefined;
  prompt?: string | null;
}

export interface WorkflowDefinition {
  id: string;
  name: string;
  version: string;
  description: string;
  graph: {
    version: number;
    nodes: Record<string, WorkflowGraphNode>;
    edges: unknown[];
    metadata: Record<string, unknown>;
  };
  variables: Record<string, unknown>;
  policies: Record<string, unknown>;
}

function toDefinition(d: Record<string, unknown>): WorkflowDefinition {
  const graph = (d["graph"] && typeof d["graph"] === "object" ? d["graph"] : {}) as Record<
    string,
    unknown
  >;
  const rawNodes =
    graph["nodes"] && typeof graph["nodes"] === "object"
      ? (graph["nodes"] as Record<string, unknown>)
      : {};
  const nodes: Record<string, WorkflowGraphNode> = {};
  for (const [key, value] of Object.entries(rawNodes)) {
    const n = (value && typeof value === "object" ? value : {}) as Record<string, unknown>;
    nodes[key] = {
      id: String(pick(n, ["id"], key)),
      type: String(pick(n, ["type"], "unknown")),
      executor: typeof n["executor"] === "string" ? n["executor"] : undefined,
      requires_approval:
        typeof n["requires_approval"] === "boolean" ? n["requires_approval"] : undefined,
      status: typeof n["status"] === "string" ? n["status"] : undefined,
      prompt: typeof n["prompt"] === "string" ? n["prompt"] : null,
    };
  }
  const graphVersion = Number(pick(graph, ["version"], 1));
  return {
    id: String(pick(d, ["id"], "")),
    name: String(pick(d, ["name"], "")),
    version: String(pick(d, ["version"], "")),
    description: String(pick(d, ["description"], "")),
    graph: {
      version: Number.isFinite(graphVersion) ? graphVersion : 1,
      nodes,
      edges: Array.isArray(graph["edges"]) ? graph["edges"] : [],
      metadata:
        graph["metadata"] && typeof graph["metadata"] === "object"
          ? (graph["metadata"] as Record<string, unknown>)
          : {},
    },
    variables:
      d["variables"] && typeof d["variables"] === "object"
        ? (d["variables"] as Record<string, unknown>)
        : {},
    policies:
      d["policies"] && typeof d["policies"] === "object"
        ? (d["policies"] as Record<string, unknown>)
        : {},
  };
}

/** GET /workflows/{workflow_id} → WorkflowDefinition.model_dump() (workflows.py:138) */
export async function getWorkflow(workflowId: string): Promise<WorkflowDefinition> {
  const d = await get<Record<string, unknown>>(`/workflows/${encodeURIComponent(workflowId)}`);
  return toDefinition(d);
}

export interface WorkflowDraft {
  id: string;
  name: string;
  description?: string;
  graph?: Record<string, unknown>;
  variables?: Record<string, unknown>;
  policies?: Record<string, unknown>;
}

/** POST /workflows → { id, name, version } (workflows.py:102) */
export async function createWorkflow(
  draft: WorkflowDraft,
): Promise<{ id: string; name: string; version: string }> {
  const body: Record<string, unknown> = { id: draft.id, name: draft.name };
  if (draft.description !== undefined) body["description"] = draft.description;
  if (draft.graph !== undefined) body["graph"] = draft.graph;
  if (draft.variables !== undefined) body["variables"] = draft.variables;
  if (draft.policies !== undefined) body["policies"] = draft.policies;
  const d = await send<Record<string, unknown>>("/workflows", "POST", body);
  return {
    id: String(pick(d, ["id"], draft.id)),
    name: String(pick(d, ["name"], draft.name)),
    version: String(pick(d, ["version"], "")),
  };
}

/* ── Runs ────────────────────────────────────────────────────────────── */

export interface WorkflowRun {
  run_id: string;
  workflow_id: string;
  graph_version: number;
  status: string;
  state: Record<string, unknown>;
  node_states: Record<string, string>;
  active_nodes: string[];
  completed_nodes: string[];
  failed_nodes: string[];
  waiting_nodes: string[];
  /** Latest approval event sequence for each node, hydrated from the durable event log. */
  approval_revisions: Record<string, number>;
  iteration_counts: Record<string, number>;
  metrics: Record<string, unknown>;
  history: Array<Record<string, unknown>>;
  waiting_reason: string | null;
  approval_request_id: string | null;
  created_at: string;
  updated_at: string;
}

function toStringArray(v: unknown): string[] {
  return Array.isArray(v) ? v.map((x) => String(x)) : [];
}

function toStringRecord(v: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (v && typeof v === "object") {
    for (const [k, val] of Object.entries(v as Record<string, unknown>)) out[k] = String(val);
  }
  return out;
}

function toNumberRecord(v: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (v && typeof v === "object") {
    for (const [k, val] of Object.entries(v as Record<string, unknown>)) {
      const n = Number(val);
      if (Number.isFinite(n)) out[k] = n;
    }
  }
  return out;
}

function toRun(r: Record<string, unknown>): WorkflowRun {
  // The Rust run_json uses `id` (not run_id), a string `state` (not status),
  // and `plan_version` (not graph_version). Normalize those aliases here so
  // every consumer sees one shape; previously run_id was always "" which
  // collapsed every listed run into a single map entry in the UI.
  const runId = String(pick(r, ["run_id", "id"], ""));
  const rawState = r["state"];
  const rawStatus = String(
    pick(r, ["status"], typeof rawState === "string" ? rawState : undefined) ?? "unknown",
  );
  const status = rawStatus === "awaiting_approval" ? "waiting_approval" : rawStatus;
  const graphVersion = Number(pick(r, ["graph_version", "plan_version"], 1));
  const currentNode = typeof r["current_node"] === "string" ? r["current_node"] : null;
  const reportedWaitingNodes = toStringArray(r["waiting_nodes"]);
  // Map backend's per-node result map into the node_states view when present.
  const nodeStates =
    r["node_states"] && typeof r["node_states"] === "object"
      ? r["node_states"]
      : r["results"] && typeof r["results"] === "object"
        ? r["results"]
        : undefined;
  return {
    run_id: runId,
    workflow_id: String(pick(r, ["workflow_id"], "")),
    graph_version: Number.isFinite(graphVersion) ? graphVersion : 1,
    status,
    state: rawState && typeof rawState === "object" ? (rawState as Record<string, unknown>) : {},
    node_states: toStringRecord(nodeStates),
    active_nodes: toStringArray(
      pick(r, ["active_nodes"], r["current_node"] ? [r["current_node"]] : undefined),
    ),
    completed_nodes: toStringArray(r["completed_nodes"]),
    failed_nodes: toStringArray(r["failed_nodes"]),
    waiting_nodes:
      reportedWaitingNodes.length > 0
        ? reportedWaitingNodes
        : status === "waiting_approval" && currentNode
          ? [currentNode]
          : [],
    approval_revisions: toNumberRecord(r["approval_revisions"]),
    iteration_counts: toNumberRecord(r["iteration_counts"]),
    metrics:
      r["metrics"] && typeof r["metrics"] === "object"
        ? (r["metrics"] as Record<string, unknown>)
        : {},
    history: Array.isArray(r["history"]) ? (r["history"] as Array<Record<string, unknown>>) : [],
    waiting_reason: typeof r["waiting_reason"] === "string" ? r["waiting_reason"] : null,
    approval_request_id:
      typeof r["approval_request_id"] === "string" ? r["approval_request_id"] : null,
    created_at: String(pick(r, ["created_at"], "")),
    updated_at: String(pick(r, ["updated_at"], "")),
  };
}

export interface StartWorkflowRunOptions {
  /** Plan version to execute; the route resolves the latest approved plan when omitted. */
  plan_version?: number;
  /** Project the run is recorded under. */
  project_id?: string;
  /** Caller-chosen run id; the route mints one when omitted. */
  run_id?: string;
}

/**
 * POST /workflows/{workflow_id}/runs → {run_id, workflow_id, plan_version,
 * state, detail} (phoenix-api-parity-ext workflows_ext.rs:start_run).
 *
 * That route reads `plan_version`, `project_id` and `run_id` from the body and
 * ignores anything else (`initial_state`/`mode` belong to the execution host's
 * separate `/workflows/runs` route). It creates the durable run, dispatches it,
 * and answers with the created envelope rather than a full run_json, so only
 * the fields `toRun` knows are populated.
 */
export async function startWorkflowRun(
  workflowId: string,
  opts: StartWorkflowRunOptions = {},
): Promise<WorkflowRun> {
  const body: Record<string, unknown> = {};
  if (opts.plan_version !== undefined) body["plan_version"] = opts.plan_version;
  if (opts.project_id !== undefined) body["project_id"] = opts.project_id;
  if (opts.run_id !== undefined) body["run_id"] = opts.run_id;
  const d = await send<Record<string, unknown>>(
    `/workflows/${encodeURIComponent(workflowId)}/runs`,
    "POST",
    body,
  );
  return toRun(d);
}

/** GET /workflows/runs → { runs: WorkflowRunListItem[], count, total } */
export interface WorkflowRunListItem {
  run_id: string;
  workflow_id: string;
  status: string;
  graph_version: number;
  active_nodes: string[];
  completed_nodes: string[];
  failed_nodes: string[];
  waiting_nodes: string[];
  waiting_reason: string | null;
  created_at: string;
  updated_at: string;
}

export async function listWorkflowRuns(
  opts: { status?: string; workflow_id?: string; limit?: number } = {},
): Promise<WorkflowRunListItem[]> {
  const params: string[] = [];
  if (opts.status) params.push(`status=${encodeURIComponent(opts.status)}`);
  if (opts.workflow_id) params.push(`workflow_id=${encodeURIComponent(opts.workflow_id)}`);
  if (opts.limit !== undefined) params.push(`limit=${opts.limit}`);
  const query = params.length > 0 ? `?${params.join("&")}` : "";
  const d = await get<unknown>(`/workflows/runs${query}`);
  return asList(d, ["runs", "data"]).map((r) => {
    // Rust run_json emits id/state/plan_version, not run_id/status/graph_version.
    const rawStatus = String(pick(r, ["status", "state"], "unknown"));
    const status = rawStatus === "awaiting_approval" ? "waiting_approval" : rawStatus;
    const currentNode = typeof r["current_node"] === "string" ? r["current_node"] : null;
    const reportedWaitingNodes = toStringArray(r["waiting_nodes"]);
    return {
      run_id: String(pick(r, ["run_id", "id"], "")),
      workflow_id: String(pick(r, ["workflow_id"], "")),
      status,
      graph_version: Number(pick(r, ["graph_version", "plan_version"], 1)),
      active_nodes: toStringArray(r["active_nodes"]),
      completed_nodes: toStringArray(r["completed_nodes"]),
      failed_nodes: toStringArray(r["failed_nodes"]),
      waiting_nodes:
        reportedWaitingNodes.length > 0
          ? reportedWaitingNodes
          : status === "waiting_approval" && currentNode
            ? [currentNode]
            : [],
      waiting_reason: typeof r["waiting_reason"] === "string" ? r["waiting_reason"] : null,
      created_at: String(pick(r, ["created_at"], "")),
      updated_at: String(pick(r, ["updated_at"], "")),
    };
  });
}

/** GET /workflows/runs/{run_id} → WorkflowRun.model_dump() (workflows.py:161) */
export async function getWorkflowRun(runId: string): Promise<WorkflowRun> {
  const d = await get<Record<string, unknown>>(`/workflows/runs/${encodeURIComponent(runId)}`);
  return toRun(d);
}

/** POST /workflows/runs/{run_id}/step → WorkflowRun.model_dump() (workflows.py:171) */
export async function stepWorkflowRun(runId: string): Promise<WorkflowRun> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/step`,
    "POST",
  );
  return toRun(d);
}

/* ── Observability, forking, and run control ────────────────────────────── */

interface RunHistoryEntry {
  index: number;
  event_id: string;
  event_type: string;
  timestamp: string;
  idempotency_key: string | null;
  node_id: string | null;
  reason: string | null;
}

export interface RunHistory {
  run_id: string;
  count: number;
  events: RunHistoryEntry[];
}

/** GET /workflows/runs/{run_id}/history → ordered, replayable timeline. */
export async function getRunHistory(runId: string): Promise<RunHistory> {
  const d = await get<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/history`,
  );
  const events = asList(d, ["events"]);
  return {
    run_id: String(pick(d, ["run_id"], runId)),
    // Rust event_json has no count field; derive it so the inspector shows the timeline.
    count: Number(pick(d, ["count"], events.length)),
    events: events.map((raw) => {
      const e = raw as Record<string, unknown>;
      return {
        index: Number(pick(e, ["index", "seq"], 0)),
        event_id: String(pick(e, ["event_id", "id"], "")),
        event_type: String(pick(e, ["event_type", "kind"], "")),
        timestamp: String(pick(e, ["timestamp", "created_at"], "")),
        idempotency_key: e["idempotency_key"] == null ? null : text(e["idempotency_key"]),
        node_id:
          e["node_id"] == null ? (e["node"] == null ? null : text(e["node"])) : text(e["node_id"]),
        reason:
          e["reason"] == null
            ? e["message"] == null
              ? null
              : text(e["message"])
            : text(e["reason"]),
      };
    }),
  };
}

export interface RunReport {
  run_id: string;
  workflow_id: string;
  state: string;
  nodes_completed: number;
  results: Record<string, unknown>;
  error: string | null;
}

/**
 * GET /workflows/runs/{run_id}/report → {id, workflow_id, state,
 * nodes_completed, results, error} (phoenix-api-execution workflows.rs).
 *
 * The route reports the persisted run only: it sends no timing, wave,
 * durability or provenance envelope, so none is invented here. Whether the
 * run's work was verified is never claimed by this type.
 */
export async function getRunReport(runId: string): Promise<RunReport> {
  const d = await get<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/report`,
  );
  const nodes = Number(pick(d, ["nodes_completed"], 0));
  return {
    run_id: String(pick(d, ["id", "run_id"], runId)),
    workflow_id: String(pick(d, ["workflow_id"], "")),
    state: String(pick(d, ["state", "status"], "")),
    nodes_completed: Number.isFinite(nodes) ? nodes : 0,
    results:
      d["results"] && typeof d["results"] === "object" && !Array.isArray(d["results"])
        ? (d["results"] as Record<string, unknown>)
        : {},
    error: typeof d["error"] === "string" ? d["error"] : null,
  };
}

/**
 * POST /workflows/runs/{run_id}/fork → the newly created run (run_json).
 *
 * The route ignores the request body: it creates a fresh run of the same
 * workflow graph with no inherited results, and fork-point options are not
 * supported. The new run is keyed `id` in the response, not `run_id`.
 */
export async function forkWorkflowRun(runId: string): Promise<WorkflowRun> {
  // The handler extracts Json(body), so an empty JSON object is required.
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/fork`,
    "POST",
    {},
  );
  return toRun(d);
}

export interface SimulationResult {
  workflow_id: string;
  run_id: string;
  status: string;
  waves: number;
  nodes_visited: string[];
  node_outcomes: Record<string, string>;
  state_keys: string[];
  /** Always true: this is a projection, never executed work. */
  simulated: boolean;
  /** Always "dry_run_simulation". */
  execution_label: string;
  notes: string[];
}

/** POST /workflows/simulate → side-effect-free dry run of a registered workflow. */
export async function simulateWorkflow(opts: {
  workflow_id: string;
  initial_state?: Record<string, unknown>;
  max_waves?: number;
}): Promise<SimulationResult> {
  const d = await send<Record<string, unknown>>("/workflows/simulate", "POST", {
    workflow_id: opts.workflow_id,
    initial_state: opts.initial_state ?? {},
    max_waves: opts.max_waves ?? 25,
  });
  return {
    workflow_id: String(pick(d, ["workflow_id"], opts.workflow_id)),
    run_id: String(pick(d, ["run_id"], "")),
    status: String(pick(d, ["status"], "")),
    waves: Number(pick(d, ["waves"], 0)),
    nodes_visited: asList(d, ["nodes_visited"]).map(String),
    node_outcomes: (d["node_outcomes"] ?? {}) as Record<string, string>,
    state_keys: asList(d, ["state_keys"]).map(String),
    simulated: d["simulated"] === true,
    execution_label: String(pick(d, ["execution_label"], "")),
    notes: asList(d, ["notes"]).map(String),
  };
}

/**
 * POST /workflows/runs/{run_id}/suspend → {id, state} (workflows.rs).
 *
 * The Rust route parks the run and answers with the new state only - no
 * run_json - so the returned run carries the id and state it reported and
 * nothing else is claimed. `reason` is still sent on the query string for a
 * Gateway that records it; this route currently reads no query parameters.
 */
async function postWorkflowRunAction(
  runId: string,
  action: "suspend" | "resume",
  reason = "",
): Promise<WorkflowRun> {
  const suffix = reason ? `?reason=${encodeURIComponent(reason)}` : "";
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/${action}${suffix}`,
    "POST",
  );
  return toRun(d);
}

export async function suspendWorkflowRun(runId: string, reason = ""): Promise<WorkflowRun> {
  return postWorkflowRunAction(runId, "suspend", reason);
}

/**
 * POST /workflows/runs/{run_id}/resume → {id, state} (workflows.rs).
 *
 * Same control envelope as suspend: the route reports the new state, not the
 * run. `reason` is not read by the current route.
 */
export async function resumeWorkflowRun(runId: string, reason = ""): Promise<WorkflowRun> {
  return postWorkflowRunAction(runId, "resume", reason);
}

export interface SignalResult {
  run_id: string;
  /** Total signal payloads recorded on the run after this delivery. */
  signals: number;
}

/**
 * POST /workflows/runs/{run_id}/signals → {id, signals} (workflows.rs).
 *
 * The route appends the posted body to the run's signal list and returns the
 * run id and the new total. It returns no run object and no match verdict, so
 * nothing here claims a node was released.
 */
export async function signalWorkflowRun(
  runId: string,
  event: string,
  payload?: unknown,
): Promise<SignalResult> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/signals`,
    "POST",
    {
      event,
      payload: payload ?? null,
    },
  );
  const signals = Number(pick(d, ["signals"], 0));
  return {
    run_id: String(pick(d, ["id", "run_id"], runId)),
    signals: Number.isFinite(signals) ? signals : 0,
  };
}

/** A sweep answer: the run identity plus the counts the route reported. */
export interface SweepResult extends WorkflowRun {
  /** node.waiting events the route counted on the run. */
  waits: number;
  /** The route's sweep total (equal to `waits` today). */
  swept: number;
}

/**
 * POST /workflows/runs/{run_id}/sweep-waits → {id, waits, swept}
 * (workflows.rs:sweep_waits).
 *
 * The Rust route counts the run's node.waiting events; it fails no wait and
 * changes nothing about the run. There is no run_json in the answer, so
 * `status` stays "unknown" - the route never reports one - and the counts are
 * kept instead of being dropped.
 */
export async function sweepWorkflowWaits(runId: string): Promise<SweepResult> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/sweep-waits`,
    "POST",
  );
  const waits = Number(pick(d, ["waits"], 0));
  const swept = Number(pick(d, ["swept"], waits));
  return {
    ...toRun(d),
    waits: Number.isFinite(waits) ? waits : 0,
    swept: Number.isFinite(swept) ? swept : 0,
  };
}

export interface ExecutorListing {
  bound: string[];
  count: number;
  domain_executors: string[];
  /** The real model/tool/subagent executors currently bound (opt-in). */
  domain_bound: string[];
  /** Null means the Gateway predates or omitted this readiness field. */
  domain_bindings_complete: boolean | null;
  public_dynamic_default_executor: string | null;
  domain_binding_policy: {
    mode: string;
    configurable: boolean | null;
    reason: string;
  } | null;
  note: string;
}

export type ExecutorReadiness =
  "unknown" | "legacy" | "unbound" | "projection" | "partially_host_bound" | "all_host_bound";

export function getExecutorReadiness(executors: ExecutorListing | null): ExecutorReadiness {
  if (!executors) return "unknown";
  if (executors.domain_bindings_complete === null) return "legacy";
  if (executors.domain_bound.length > 0) {
    return executors.domain_bindings_complete ? "all_host_bound" : "partially_host_bound";
  }
  if (executors.bound.length === 0) return "unbound";
  if (
    executors.public_dynamic_default_executor &&
    executors.bound.includes(executors.public_dynamic_default_executor)
  ) {
    return "projection";
  }
  return "unbound";
}

/** GET /workflows/system/executors → which node executors are actually bound. */
export async function listWorkflowExecutors(): Promise<ExecutorListing> {
  const d = await get<Record<string, unknown>>("/workflows/system/executors");
  const rawPolicy = d["domain_binding_policy"];
  const policy =
    rawPolicy && typeof rawPolicy === "object" && !Array.isArray(rawPolicy)
      ? (rawPolicy as Record<string, unknown>)
      : null;
  return {
    // Rust system_executors returns {data:[names]}; older builds used `bound`.
    bound: asList(d, ["bound", "data"]).map(String),
    count: Number(pick(d, ["count"], asList(d, ["bound", "data"]).length)),
    domain_executors: asList(d, ["domain_executors"]).map(String),
    domain_bound: asList(d, ["domain_bound"]).map(String),
    domain_bindings_complete:
      typeof d["domain_bindings_complete"] === "boolean" ? d["domain_bindings_complete"] : null,
    public_dynamic_default_executor:
      typeof d["public_dynamic_default_executor"] === "string"
        ? d["public_dynamic_default_executor"]
        : null,
    domain_binding_policy: policy
      ? {
          mode: String(pick(policy, ["mode"], "")),
          configurable: typeof policy["configurable"] === "boolean" ? policy["configurable"] : null,
          reason: String(pick(policy, ["reason"], "")),
        }
      : null,
    note: String(pick(d, ["note"], "")),
  };
}

/**
 * POST /workflows/runs/{run_id}/approvals/{node_id}.
 *
 * The Rust route answers with the decision envelope `{id, node, decision,
 * approved, awaiting_seq}` (workflows.rs:approve_node), not a run_json; the
 * legacy Python route answered WorkflowRun.model_dump() (workflows.py:205).
 * Only fields the response actually carries are mapped: against the Rust route
 * the result has the run id and `status: "unknown"`, never a fabricated state.
 * Callers that need the run afterwards must re-read it.
 */
export async function resolveRunApproval(
  runId: string,
  nodeId: string,
  approved: boolean,
  expectedRevision: number,
  feedback = "",
  approvalRequestId?: string,
): Promise<WorkflowRun> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/approvals/${encodeURIComponent(nodeId)}`,
    "POST",
    // Rust reads `decision` (approved/rejected); the old `approved` field was
    // ignored so rejections were always recorded as approvals.
    {
      decision: approved ? "approved" : "rejected",
      expected_revision: expectedRevision,
      approved,
      feedback,
      ...(approvalRequestId ? { approval_request_id: approvalRequestId } : {}),
    },
  );
  return toRun(d);
}

/**
 * What `POST /workflows/runs/{run_id}/replan` actually answers: a durable
 * request, not a committed replan.
 *
 * The ext route records the request in the capability ledger and returns
 * `{request_id, run_id, state, detail, record}` with 202. It patches no graph
 * and resumes nothing inline - the runtime applies the request to the live run
 * later - so no new graph version, patch operation or run object exists to
 * report.
 */
export interface ReplanResult {
  /** Ledger id of the recorded request. */
  request_id: string;
  run_id: string;
  /** Request state, "requested" today. */
  state: string;
  detail: string;
  /** The ledger record `{id, collection, state, version, body, …}`, when sent. */
  record: Record<string, unknown> | null;
  /**
   * Legacy display fields kept for the Workflows section.
   *
   * `status` mirrors the request state; the rest stay empty because the route
   * sends none of them. `reason` is the reason recorded on the request.
   */
  status: string;
  new_graph_version: number;
  patch_operations: string[];
  run: WorkflowRun | null;
  reason: string | null;
  resume_error: string | null;
}

export interface ReplanOptions {
  /**
   * Why the replan is requested. The ext route requires a non-empty reason;
   * when omitted, one is composed from the fields below.
   */
  reason?: string;
  /** Opaque steps recorded alongside the request. */
  steps?: unknown;
  /**
   * Accepted for existing callers: the ext route records a request and never
   * resumes inline, so this is not sent.
   */
  resume?: boolean;
  /** Folded into the default reason when no explicit reason is given. */
  failed_node_id?: string;
  /** Folded into the default reason when no explicit reason is given. */
  error_message?: string;
}

/**
 * POST /workflows/runs/{run_id}/replan → {request_id, run_id, state, detail,
 * record} with 202 (phoenix-api-parity-ext workflows_ext.rs:replan_run).
 *
 * The route requires a non-empty `reason` in the body and records optional
 * `steps`; it reads no resume/failed_node_id/error_message fields.
 */
export async function replanWorkflowRun(
  runId: string,
  opts: ReplanOptions = {},
): Promise<ReplanResult> {
  const reason =
    opts.reason ??
    [
      "operator requested replan",
      opts.failed_node_id ? ` for failed node ${opts.failed_node_id}` : "",
      opts.error_message ? `: ${opts.error_message}` : "",
    ].join("");
  const body: Record<string, unknown> = { reason };
  if (opts.steps !== undefined) body["steps"] = opts.steps;
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/replan`,
    "POST",
    body,
  );
  const record =
    d["record"] && typeof d["record"] === "object" && !Array.isArray(d["record"])
      ? (d["record"] as Record<string, unknown>)
      : null;
  const recordBody =
    record?.["body"] && typeof record["body"] === "object" && !Array.isArray(record["body"])
      ? (record["body"] as Record<string, unknown>)
      : {};
  const state = String(pick(d, ["state"], ""));
  return {
    request_id: String(pick(d, ["request_id"], "")),
    run_id: String(pick(d, ["run_id"], runId)),
    state,
    detail: String(pick(d, ["detail"], "")),
    record,
    status: state,
    // The ext route patches no graph inline and returns no run object.
    new_graph_version: 0,
    patch_operations: [],
    run: null,
    reason: typeof recordBody["reason"] === "string" ? recordBody["reason"] : null,
    resume_error: null,
  };
}

export interface CompensationResult {
  run_id: string;
  /** How many node results the route recorded as compensated. */
  compensated: number;
  /** The node ids whose results were recorded. */
  nodes: string[];
}

/**
 * POST /workflows/runs/{run_id}/compensate → {id, compensated, nodes}.
 *
 * The route appends a `run.compensated` event naming the run's recorded result
 * nodes. It returns no executed/verified flag, so none is claimed here.
 */
export async function compensateWorkflowRun(runId: string): Promise<CompensationResult> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/compensate`,
    "POST",
  );
  const compensated = Number(pick(d, ["compensated"], 0));
  return {
    run_id: String(pick(d, ["id", "run_id"], runId)),
    compensated: Number.isFinite(compensated) ? compensated : 0,
    nodes: toStringArray(d["nodes"]),
  };
}

export interface DynamicPerceiveResult {
  /** Number of registered workflows the route observed. */
  observed: number;
  /** The `graph` echoed from the request body, or null when none was sent. */
  proposal: unknown;
}

/**
 * POST /workflows/dynamic/perceive → {observed, proposal} (workflows.rs).
 *
 * This route does not classify intent or assemble resources: it counts the
 * registered workflows and echoes back a graph proposal. Consumers must not
 * read perception/goal/resources from it.
 */
export async function perceiveDynamicWorkflow(
  prompt: string,
  context?: Record<string, unknown>,
): Promise<DynamicPerceiveResult> {
  const d = await send<Record<string, unknown>>("/workflows/dynamic/perceive", "POST", {
    prompt,
    context: context ?? {},
  });
  const observed = Number(pick(d, ["observed"], 0));
  return {
    observed: Number.isFinite(observed) ? observed : 0,
    proposal: d["proposal"] ?? null,
  };
}

export interface DynamicExecuteResult {
  workflow_id: string;
  name: string;
  description: string | null;
  graph: unknown;
  executor: string;
  state: string;
  owner_id: string | null;
  created_at: string;
  updated_at: string | null;
}

/**
 * POST /workflows/dynamic/execute → the persisted workflow (workflow_json).
 *
 * Despite the name, this route stores a workflow definition and returns it. It
 * does not start or execute a run, so there is no run id, execution status or
 * acceptance to read from the response.
 */
export async function executeDynamicWorkflow(opts: {
  prompt: string;
  graph?: Record<string, unknown>;
}): Promise<DynamicExecuteResult> {
  const d = await send<Record<string, unknown>>("/workflows/dynamic/execute", "POST", {
    name: opts.prompt,
    ...(opts.graph !== undefined ? { graph: opts.graph } : {}),
  });
  return {
    workflow_id: String(pick(d, ["id", "workflow_id"], "")),
    name: String(pick(d, ["name"], "")),
    description: typeof d["description"] === "string" ? d["description"] : null,
    graph: d["graph"] ?? null,
    executor: String(pick(d, ["executor"], "")),
    state: String(pick(d, ["state", "status"], "")),
    owner_id: typeof d["owner_id"] === "string" ? d["owner_id"] : null,
    created_at: String(pick(d, ["created_at"], "")),
    updated_at: typeof d["updated_at"] === "string" ? d["updated_at"] : null,
  };
}

export interface TurnOutcome {
  run_id: string;
  /** Count of `node.completed` events in the run's event log. */
  turns: number;
}

export interface TurnRequest {
  /** Required by the route; a missing run id is a 404 "run not found". */
  run_id: string;
}

/**
 * POST /workflows/turns → {id, turns} (workflows.rs).
 *
 * The route reads only `run_id` from the body and counts the run's completed
 * node turns. It does not plan or execute a prompt, so no turn metadata is
 * invented here.
 */
export async function runWorkflowTurn(req: TurnRequest): Promise<TurnOutcome> {
  const d = await send<Record<string, unknown>>("/workflows/turns", "POST", {
    run_id: req.run_id,
  });
  const turns = Number(pick(d, ["turns"], 0));
  return {
    run_id: String(pick(d, ["id", "run_id"], req.run_id)),
    turns: Number.isFinite(turns) ? turns : 0,
  };
}

/* ── Events, replay, durability ──────────────────────────────────────── */

interface WorkflowEvent {
  event_id: string;
  workflow_run_id: string;
  event_type: string;
  timestamp: string;
  seq: number | null;
  node: string | null;
  payload: Record<string, unknown>;
}

function toEvent(e: Record<string, unknown>, runId: string): WorkflowEvent {
  // Rust event_json uses id/kind/node/message/created_at; the legacy names are
  // still accepted so an older Gateway response keeps working.
  const sequence = Number(e["seq"]);
  return {
    event_id: String(pick(e, ["event_id", "id"], "")),
    workflow_run_id: String(pick(e, ["workflow_run_id"], runId)),
    event_type: String(pick(e, ["event_type", "kind"], "")),
    timestamp: String(pick(e, ["timestamp", "created_at"], "")),
    seq: Number.isSafeInteger(sequence) && sequence > 0 ? sequence : null,
    node: typeof e["node"] === "string" ? e["node"] : null,
    payload:
      e["payload"] && typeof e["payload"] === "object"
        ? (e["payload"] as Record<string, unknown>)
        : {},
  };
}

export interface RunEvents {
  run_id: string;
  events: WorkflowEvent[];
  count: number;
}

/** GET /workflows/runs/{run_id}/events → {data: [event_json]} (workflows.rs) */
export async function getRunEvents(runId: string): Promise<RunEvents> {
  const d = await get<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/events`,
  );
  const events = asList(d, ["data", "events"]).map((e) => toEvent(e, runId));
  return {
    run_id: String(pick(d, ["run_id"], runId)),
    events,
    count: events.length,
  };
}

export interface DurableRunEvents {
  run_id: string;
  count: number;
  events: Array<Record<string, unknown>>;
  corrupt_tail: Array<Record<string, unknown>>;
}

/** GET /workflows/runs/{run_id}/events/durable → append-only JSONL records + corrupt-tail disclosures (workflows.py:354) */
export async function getDurableRunEvents(runId: string): Promise<DurableRunEvents> {
  const d = await get<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/events/durable`,
  );
  const events = Array.isArray(d["events"]) ? (d["events"] as Array<Record<string, unknown>>) : [];
  const count = Number(pick(d, ["count"], events.length));
  return {
    run_id: String(pick(d, ["run_id"], runId)),
    count: Number.isFinite(count) ? count : events.length,
    events,
    corrupt_tail: Array.isArray(d["corrupt_tail"])
      ? (d["corrupt_tail"] as Array<Record<string, unknown>>)
      : [],
  };
}

interface ReplayEvent {
  seq: number;
  event_id: string;
  event_type: string;
  node_id: string | null;
  message: string | null;
  created_at: string;
}

export interface ReplayReport {
  run_id: string;
  /** Whether the route considers the run's event log replayable. */
  replayable: boolean;
  /** Number of events in the run's log as counted by the route. */
  events: number;
  history: ReplayEvent[];
}

function toReplayEvent(e: Record<string, unknown>): ReplayEvent {
  return {
    seq: Number(pick(e, ["seq"], 0)),
    event_id: String(pick(e, ["event_id", "id"], "")),
    event_type: String(pick(e, ["event_type", "kind"], "")),
    node_id: e["node"] == null ? null : text(e["node"]),
    message: e["message"] == null ? null : text(e["message"]),
    created_at: String(pick(e, ["created_at", "timestamp"], "")),
  };
}

/**
 * POST /workflows/runs/{run_id}/replay → {id, replayable, events, history}
 * (workflows.rs). The route reports replayability and lists the event log; it
 * performs no folded-vs-live comparison, so no match/mismatch verdict exists.
 */
export async function replayWorkflowRun(runId: string): Promise<ReplayReport> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/replay`,
    "POST",
  );
  const events = Number(pick(d, ["events"], 0));
  return {
    run_id: String(pick(d, ["id", "run_id"], runId)),
    replayable: d["replayable"] === true,
    events: Number.isFinite(events) ? events : 0,
    history: asList(d, ["history"]).map(toReplayEvent),
  };
}

export interface DurabilityStatus {
  dispatcher: { attached: boolean; write_failures: number; last_error: string | null };
  store: {
    store_dir: string;
    writable: boolean;
    writable_detail: string | null;
    persisted_runs: string[];
    persisted_run_count: number;
  };
}

/** GET /workflows/system/durability → honest journal status (workflows.py:331) */
export async function getDurabilityStatus(): Promise<DurabilityStatus> {
  const d = await get<Record<string, unknown>>("/workflows/system/durability");
  const dispatcher = (
    d["dispatcher"] && typeof d["dispatcher"] === "object" ? d["dispatcher"] : {}
  ) as Record<string, unknown>;
  const store = (d["store"] && typeof d["store"] === "object" ? d["store"] : {}) as Record<
    string,
    unknown
  >;
  const failures = Number(pick(dispatcher, ["write_failures"], 0));
  const count = Number(pick(store, ["persisted_run_count"], 0));
  return {
    dispatcher: {
      // Booleans are passed through as observed: writable:false stays false.
      attached: dispatcher["attached"] === true,
      write_failures: Number.isFinite(failures) ? failures : 0,
      last_error: typeof dispatcher["last_error"] === "string" ? dispatcher["last_error"] : null,
    },
    store: {
      store_dir: String(pick(store, ["store_dir"], "")),
      writable: store["writable"] === true,
      writable_detail:
        typeof store["writable_detail"] === "string" ? store["writable_detail"] : null,
      persisted_runs: toStringArray(store["persisted_runs"]),
      persisted_run_count: Number.isFinite(count) ? count : 0,
    },
  };
}

export interface HydrationReport {
  workflow_id: string;
  /** Number of the workflow's persisted plans the route found. */
  plans: number;
  /** Number of the workflow's persisted runs the route found. */
  runs: number;
  hydrated: boolean;
}

/**
 * POST /workflows/hydrate → {id, plans, runs, hydrated} (workflows.rs).
 *
 * The route requires a JSON body with `workflow_id`; posting no body is a 400.
 */
export async function hydrateWorkflowEngine(workflowId: string): Promise<HydrationReport> {
  const d = await send<Record<string, unknown>>("/workflows/hydrate", "POST", {
    workflow_id: workflowId,
  });
  const plans = Number(pick(d, ["plans"], 0));
  const runs = Number(pick(d, ["runs"], 0));
  return {
    workflow_id: String(pick(d, ["id", "workflow_id"], workflowId)),
    plans: Number.isFinite(plans) ? plans : 0,
    runs: Number.isFinite(runs) ? runs : 0,
    hydrated: d["hydrated"] === true,
  };
}

export interface ProjectReport {
  run_id: string;
  status: string;
  last_seq: number;
  event_count: number;
  graph_versions: string[];
  definition_recorded: boolean;
}

/** POST /workflows/runs/{run_id}/project → materialize live projection (workflows.py:367) */
export async function projectWorkflowRun(runId: string): Promise<ProjectReport> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/project`,
    "POST",
  );
  const lastSeq = Number(pick(d, ["last_seq"], 0));
  const eventCount = Number(pick(d, ["event_count"], 0));
  return {
    run_id: String(pick(d, ["run_id"], runId)),
    status: String(pick(d, ["status"], "unknown")),
    last_seq: Number.isFinite(lastSeq) ? lastSeq : 0,
    event_count: Number.isFinite(eventCount) ? eventCount : 0,
    graph_versions: toStringArray(d["graph_versions"]),
    definition_recorded: d["definition_recorded"] === true,
  };
}

/* ── Plan-graph revisions ────────────────────────────────────────────── */

export interface PlanHistory {
  workflow_id: string;
  versions: number[];
  count: number;
  latest_source: string | null;
}

/** GET /workflows/{workflow_id}/plans → durable graph-revision history (workflows.py:427) */
export async function listWorkflowPlans(workflowId: string): Promise<PlanHistory> {
  const d = await get<Record<string, unknown>>(
    `/workflows/${encodeURIComponent(workflowId)}/plans`,
  );
  const versions = Array.isArray(d["versions"])
    ? (d["versions"] as unknown[]).map((v) => Number(v)).filter((v) => Number.isFinite(v))
    : [];
  const count = Number(pick(d, ["count"], versions.length));
  return {
    workflow_id: String(pick(d, ["workflow_id"], workflowId)),
    versions,
    count: Number.isFinite(count) ? count : versions.length,
    latest_source: typeof d["latest_source"] === "string" ? d["latest_source"] : null,
  };
}

export interface PlanRecord {
  workflow_id: string;
  version: number;
  source: string;
  created_at: string;
}

/** POST /workflows/{workflow_id}/plans → append a revision (workflows.py:448) */
export async function recordWorkflowPlan(
  workflowId: string,
  opts: { source?: string; note?: string } = {},
): Promise<PlanRecord> {
  const d = await send<Record<string, unknown>>(
    `/workflows/${encodeURIComponent(workflowId)}/plans`,
    "POST",
    {
      source: opts.source ?? "manual",
      note: opts.note ?? "",
    },
  );
  const version = Number(pick(d, ["version"], 0));
  return {
    workflow_id: String(pick(d, ["workflow_id"], workflowId)),
    version: Number.isFinite(version) ? version : 0,
    source: String(pick(d, ["source"], "manual")),
    created_at: String(pick(d, ["created_at"], "")),
  };
}

/* ── Run patching ────────────────────────────────────────────────────── */

export interface PatchResult {
  run_id: string;
  /** The run's full results map after the patch was merged. */
  results: Record<string, unknown>;
}

/**
 * POST /workflows/runs/{run_id}/patch → {id, results} (workflows.rs).
 *
 * The route merges the posted JSON object into the run's results map and
 * returns the merged map. There is no graph-version bump or patch status: the
 * graph is not edited by this route.
 */
export async function patchWorkflowRun(
  runId: string,
  resultsPatch: Record<string, unknown>,
): Promise<PatchResult> {
  const d = await send<Record<string, unknown>>(
    `/workflows/runs/${encodeURIComponent(runId)}/patch`,
    "POST",
    resultsPatch,
  );
  return {
    run_id: String(pick(d, ["id", "run_id"], runId)),
    results:
      d["results"] && typeof d["results"] === "object" && !Array.isArray(d["results"])
        ? (d["results"] as Record<string, unknown>)
        : {},
  };
}

/* ── Checkpoints (checkpoints.py) ────────────────────────────────────── */

export interface Checkpoint {
  checkpoint_id: string;
  label: string;
  created_at: number;
  root_path: string;
  files_count: number;
  test_passed: boolean | null;
  failure_count: number;
  git_ref: string | null;
}

function toCheckpoint(c: Record<string, unknown>): Checkpoint {
  const created = Number(pick(c, ["created_at"], 0));
  const filesCount = Number(pick(c, ["files_count"], 0));
  const failures = Number(pick(c, ["failure_count"], 0));
  return {
    checkpoint_id: String(pick(c, ["checkpoint_id"], "")),
    label: String(pick(c, ["label"], "")),
    created_at: Number.isFinite(created) ? created : 0,
    root_path: String(pick(c, ["root_path"], ".")),
    files_count: Number.isFinite(filesCount) ? filesCount : 0,
    // null (tests never ran) survives as null — never coerced to false/true.
    test_passed: typeof c["test_passed"] === "boolean" ? c["test_passed"] : null,
    failure_count: Number.isFinite(failures) ? failures : 0,
    git_ref: typeof c["git_ref"] === "string" ? c["git_ref"] : null,
  };
}

/** GET /checkpoints → [{checkpoint_id,label,created_at,files_count,test_passed,failure_count,git_ref}] (checkpoints.py:42, code_agentic_core.py:375) */
export async function listCheckpoints(): Promise<Checkpoint[]> {
  const d = await get<unknown>("/checkpoints");
  return asList(d, ["checkpoints", "data"]).map(toCheckpoint);
}

export interface CheckpointCreateResult {
  status: string;
  checkpoint_id: string;
  label: string;
  created_at: number;
  files_count: number;
  git_ref: string | null;
}

/** POST /checkpoints → {status:"created", checkpoint_id, label, created_at, files_count, git_ref} (checkpoints.py:48) */
export async function createCheckpoint(
  label: string,
  rootPath = ".",
  targetFiles?: string[],
): Promise<CheckpointCreateResult> {
  const body: Record<string, unknown> = { label, root_path: rootPath };
  if (targetFiles && targetFiles.length > 0) body["target_files"] = targetFiles;
  const d = await send<Record<string, unknown>>("/checkpoints", "POST", body);
  const created = Number(pick(d, ["created_at"], 0));
  const filesCount = Number(pick(d, ["files_count"], 0));
  return {
    status: String(pick(d, ["status"], "unknown")),
    checkpoint_id: String(pick(d, ["checkpoint_id"], "")),
    label: String(pick(d, ["label"], "")),
    created_at: Number.isFinite(created) ? created : 0,
    files_count: Number.isFinite(filesCount) ? filesCount : 0,
    git_ref: typeof d["git_ref"] === "string" ? d["git_ref"] : null,
  };
}

export interface RollbackResult {
  status: string;
  checkpoint_id: string;
  label: string;
  restored_files_count: number;
  restored_files: string[];
  git_ref: string | null;
}

/** POST /checkpoints/{id}/rollback → {status:"rolled_back", restored_files…} (checkpoints.py:70, code_agentic_core.py:391) */
export async function rollbackCheckpoint(
  checkpointId: string,
  rootPath = ".",
): Promise<RollbackResult> {
  const d = await send<Record<string, unknown>>(
    `/checkpoints/${encodeURIComponent(checkpointId)}/rollback?root_path=${encodeURIComponent(rootPath)}`,
    "POST",
  );
  const restored = Number(pick(d, ["restored_files_count"], 0));
  return {
    status: String(pick(d, ["status"], "unknown")),
    checkpoint_id: String(pick(d, ["checkpoint_id"], checkpointId)),
    label: String(pick(d, ["label"], "")),
    restored_files_count: Number.isFinite(restored) ? restored : 0,
    restored_files: toStringArray(d["restored_files"]),
    git_ref: typeof d["git_ref"] === "string" ? d["git_ref"] : null,
  };
}

export interface CheckpointDiff {
  checkpoint_id: string;
  label: string;
  diff_count: number;
  diffs: Record<string, string>;
}

/** GET /checkpoints/{id}/diff → {checkpoint_id, label, diff_count, diffs} (checkpoints.py:79, code_agentic_core.py:418) */
export async function getCheckpointDiff(
  checkpointId: string,
  rootPath = ".",
): Promise<CheckpointDiff> {
  const d = await get<Record<string, unknown>>(
    `/checkpoints/${encodeURIComponent(checkpointId)}/diff?root_path=${encodeURIComponent(rootPath)}`,
  );
  const diffCount = Number(pick(d, ["diff_count"], 0));
  return {
    checkpoint_id: String(pick(d, ["checkpoint_id"], checkpointId)),
    label: String(pick(d, ["label"], "")),
    diff_count: Number.isFinite(diffCount) ? diffCount : 0,
    diffs:
      d["diffs"] && typeof d["diffs"] === "object" ? (d["diffs"] as Record<string, string>) : {},
  };
}

/* ── Jobs (jobs.py) ──────────────────────────────────────────────────── */

export interface JobRecord {
  job_id: string;
  status: string;
  exit_code: number | null;
  stdout: string;
  stderr: string;
  execution_seconds: number | null;
  artifacts: string[];
  error: string | null;
  started_at: number | null;
  completed_at: number | null;
  metadata: Record<string, unknown>;
  /** From JobResult.metadata.title (queue.py:73) when the server sent one. */
  title?: string | undefined;
}

function toJob(j: Record<string, unknown>): JobRecord {
  const metadata = (
    j["metadata"] && typeof j["metadata"] === "object" ? j["metadata"] : {}
  ) as Record<string, unknown>;
  return {
    job_id: String(pick(j, ["job_id"], "")),
    status: String(pick(j, ["status"], "unknown")),
    // Genuine nulls from JobResult (not-yet-started timestamps, absent exit
    // codes) stay null — Number(null) === 0 must never turn them into epoch 0.
    exit_code: typeof j["exit_code"] === "number" ? j["exit_code"] : null,
    stdout: String(pick(j, ["stdout"], "")),
    stderr: String(pick(j, ["stderr"], "")),
    execution_seconds: typeof j["execution_seconds"] === "number" ? j["execution_seconds"] : null,
    artifacts: toStringArray(j["artifacts"]),
    error: typeof j["error"] === "string" ? j["error"] : null,
    started_at: typeof j["started_at"] === "number" ? j["started_at"] : null,
    completed_at: typeof j["completed_at"] === "number" ? j["completed_at"] : null,
    metadata,
    title: typeof metadata["title"] === "string" ? metadata["title"] : undefined,
  };
}

/** GET /jobs → JobResult[] most-recent-first (jobs.py:85) */
export async function listJobs(
  opts: { status?: string; tag?: string; limit?: number } = {},
): Promise<JobRecord[]> {
  const params: string[] = [];
  if (opts.status) params.push(`status=${encodeURIComponent(opts.status)}`);
  if (opts.tag) params.push(`tag=${encodeURIComponent(opts.tag)}`);
  params.push(`limit=${Math.min(100, Math.max(1, opts.limit ?? 50))}`);
  const d = await get<unknown>(`/jobs?${params.join("&")}`);
  return asList(d, ["jobs", "data"]).map(toJob);
}

/** GET /jobs/{job_id} → JobResult.model_dump() (jobs.py:99) */

export interface JobSubmitRequest {
  command: string;
  title?: string;
  working_dir?: string;
  priority?: string;
  timeout_seconds?: number;
  tags?: string[];
}

export interface JobSubmitResult {
  status: string;
  job_id: string;
  title: string;
  priority: string;
  timeout_seconds: number;
}

/** POST /jobs → {status:"queued", job_id, title, priority, timeout_seconds} (jobs.py:48). Requires an authenticated operator session (jobs.py:52). */
export async function submitJob(req: JobSubmitRequest): Promise<JobSubmitResult> {
  const body: Record<string, unknown> = { command: req.command };
  if (req.title !== undefined) body["title"] = req.title;
  if (req.working_dir !== undefined) body["working_dir"] = req.working_dir;
  if (req.priority !== undefined) body["priority"] = req.priority;
  if (req.timeout_seconds !== undefined) body["timeout_seconds"] = req.timeout_seconds;
  if (req.tags !== undefined) body["tags"] = req.tags;
  const d = await send<Record<string, unknown>>("/jobs", "POST", body);
  const timeout = Number(pick(d, ["timeout_seconds"], 0));
  return {
    status: String(pick(d, ["status"], "unknown")),
    job_id: String(pick(d, ["job_id"], "")),
    title: String(pick(d, ["title"], "")),
    priority: String(pick(d, ["priority"], "")),
    timeout_seconds: Number.isFinite(timeout) ? timeout : 0,
  };
}

export interface JobLogs {
  job_id: string;
  status: string;
  exit_code: number | null;
  stdout: string;
  stderr: string;
  execution_seconds: number | null;
}

/** GET /jobs/{job_id}/logs → {job_id,status,exit_code,stdout,stderr,execution_seconds} (jobs.py:109) */
export async function getJobLogs(jobId: string): Promise<JobLogs> {
  const d = await get<Record<string, unknown>>(`/jobs/${encodeURIComponent(jobId)}/logs`);
  return {
    job_id: String(pick(d, ["job_id"], jobId)),
    status: String(pick(d, ["status"], "unknown")),
    exit_code: typeof d["exit_code"] === "number" ? d["exit_code"] : null,
    stdout: String(pick(d, ["stdout"], "")),
    stderr: String(pick(d, ["stderr"], "")),
    execution_seconds: typeof d["execution_seconds"] === "number" ? d["execution_seconds"] : null,
  };
}

/** POST /jobs/{job_id}/cancel → {status:"cancelled", job_id} (jobs.py:126) */
export async function cancelJob(jobId: string): Promise<{ status: string; job_id: string }> {
  const d = await send<Record<string, unknown>>(
    `/jobs/${encodeURIComponent(jobId)}/cancel`,
    "POST",
  );
  return {
    status: String(pick(d, ["status"], "unknown")),
    job_id: String(pick(d, ["job_id"], jobId)),
  };
}
