// workflows.test.mjs — honesty pins for the Dynamic Workflow Engine client:
// server values pass through untouched (false stays false, null stays null,
// 0 stays 0), failures reject instead of returning fabricated data, and every
// path/method matches workflows.py.
// Pure Node test (node --test src/lib/workflows.test.mjs): the shared loader
// transpiles workflows.ts and rewrites its ./http import to the shared
// controllable http stub.
import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();

const wf = await import(moduleUrl("workflows", { stubs: { "./http": stubUrl } }));
const { setHttpHandler } = await import(stubUrl);

test("listWorkflows maps the {workflows,count} envelope verbatim", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows");
    assert.equal(method, "GET");
    return {
      workflows: [{ id: "wf-1", name: "Demo", version: "1.0.0", description: "d", node_count: 3 }],
      count: 1,
    };
  });
  const list = await wf.listWorkflows();
  assert.deepEqual(list, [
    { id: "wf-1", name: "Demo", version: "1.0.0", description: "d", node_count: 3 },
  ]);
});

test("a non-array workflows payload maps to an empty list — no fabricated rows", async () => {
  setHttpHandler(() => ({ workflows: "not-an-array" }));
  assert.deepEqual(await wf.listWorkflows(), []);
});

test("a Rust workflow row reports no version and counts its graph nodes", async () => {
  // workflow_json sends id/name/description/graph/executor/state/owner_id/
  // timestamps - no version, no node_count. The old defaults printed a bare
  // "v" badge and "0 node(s)" for a workflow whose graph has nodes.
  setHttpHandler((path) => {
    assert.equal(path, "/workflows");
    return {
      data: [
        {
          id: "wfl_1",
          name: "Ship it",
          description: "d",
          graph: { version: 1, nodes: { n1: { id: "n1" }, n2: { id: "n2" } }, edges: [] },
          executor: "default",
          state: "draft",
          owner_id: null,
          created_at: "t",
          updated_at: null,
        },
        { id: "wfl_2", name: "No graph" },
      ],
    };
  });
  const list = await wf.listWorkflows();
  assert.equal(list[0].version, null, "no version was sent, so none may be shown");
  assert.equal(list[0].node_count, 2, "the graph's own nodes are counted, not a fabricated 0");
  assert.equal(list[1].node_count, null, "an absent graph and counter is null, not 0");
  assert.equal(list[1].version, null);
});

test("getWorkflowRun preserves an honest waiting_approval state", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run_abc");
    assert.equal(method, "GET");
    return {
      run_id: "run_abc",
      workflow_id: "wf-1",
      graph_version: 2,
      status: "waiting_approval",
      state: { score: 1 },
      node_states: { n1: "succeeded", n2: "waiting" },
      completed_nodes: ["n1"],
      failed_nodes: [],
      waiting_nodes: ["n2"],
      waiting_reason: "Node 'n2' requires human approval before execution.",
      approval_request_id: "appr_1",
      created_at: "2026-09-24T00:00:00+00:00",
      updated_at: "2026-09-24T00:01:00+00:00",
    };
  });
  const run = await wf.getWorkflowRun("run_abc");
  assert.equal(run.status, "waiting_approval");
  assert.deepEqual(run.waiting_nodes, ["n2"]);
  assert.deepEqual(run.approval_revisions, {});
  assert.deepEqual(run.failed_nodes, []);
  assert.equal(run.node_states.n2, "waiting");
  assert.match(run.waiting_reason ?? "", /requires human approval/);
  assert.equal(run.graph_version, 2);
});

test("the Rust run row exposes its current approval node", async () => {
  setHttpHandler(() => ({
    id: "run_abc",
    workflow_id: "wf-1",
    state: "awaiting_approval",
    current_node: "gate",
  }));
  const run = await wf.getWorkflowRun("run_abc");
  assert.equal(run.status, "waiting_approval");
  assert.deepEqual(run.waiting_nodes, ["gate"]);
});

test("absent waiting fields stay null — never invented strings", async () => {
  setHttpHandler(() => ({ run_id: "r", workflow_id: "w", status: "running" }));
  const run = await wf.getWorkflowRun("r");
  assert.equal(run.waiting_reason, null);
  assert.equal(run.approval_request_id, null);
  assert.deepEqual(run.waiting_nodes, []);
});

test("replay report maps the Rust route envelope {id, replayable, events, history}", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run_abc/replay");
    assert.equal(method, "POST");
    return {
      id: "run_abc",
      replayable: true,
      events: 2,
      history: [
        {
          id: "wre_1",
          seq: 1,
          kind: "run.started",
          node: null,
          message: null,
          payload: {},
          created_at: "t1",
        },
        {
          id: "wre_2",
          seq: 2,
          kind: "node.completed",
          node: "n1",
          message: "done",
          payload: {},
          created_at: "t2",
        },
      ],
    };
  });
  const report = await wf.replayWorkflowRun("run_abc");
  assert.equal(report.run_id, "run_abc");
  assert.equal(report.replayable, true);
  assert.equal(report.events, 2);
  assert.deepEqual(report.history[0], {
    seq: 1,
    event_id: "wre_1",
    event_type: "run.started",
    node_id: null,
    message: null,
    created_at: "t1",
  });
  assert.equal(report.history[1].node_id, "n1");
  // The route returns no folded-vs-live comparison; the client must not invent one.
  assert.equal("matches_live" in report, false);
  assert.equal("mismatches" in report, false);
});

test("getRunEvents unwraps the {data} envelope and maps event_json", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run_abc/events");
    assert.equal(method, "GET");
    return {
      data: [
        {
          id: "wre_1",
          seq: 1,
          kind: "node.completed",
          node: "n1",
          message: null,
          payload: { ok: true },
          created_at: "t1",
        },
      ],
    };
  });
  const events = await wf.getRunEvents("run_abc");
  assert.equal(events.run_id, "run_abc");
  assert.equal(events.count, 1);
  assert.deepEqual(events.events[0], {
    event_id: "wre_1",
    workflow_run_id: "run_abc",
    event_type: "node.completed",
    timestamp: "t1",
    seq: 1,
    node: "n1",
    payload: { ok: true },
  });
});

test("patchWorkflowRun posts the results map and maps {id, results}", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/runs/run_abc/patch");
    assert.equal(method, "POST");
    assert.deepEqual(payload, { n1: { ok: true } });
    return { id: "run_abc", results: { n1: { ok: true }, old: 1 } };
  });
  const result = await wf.patchWorkflowRun("run_abc", { n1: { ok: true } });
  assert.equal(result.run_id, "run_abc");
  assert.deepEqual(result.results, { n1: { ok: true }, old: 1 });
});

test("durability status: writable:false and write_failures pass through honestly", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/workflows/system/durability");
    return {
      dispatcher: { attached: false, write_failures: 2, last_error: "OSError: disk full" },
      store: {
        store_dir: "C:/ws/workflow_store",
        writable: false,
        writable_detail: "read-only volume",
        persisted_runs: ["run_1"],
        persisted_run_count: 1,
      },
    };
  });
  const d = await wf.getDurabilityStatus();
  assert.equal(d.store.writable, false);
  assert.match(d.store.writable_detail ?? "", /read-only/);
  assert.equal(d.dispatcher.attached, false);
  assert.equal(d.dispatcher.write_failures, 2);
  assert.equal(d.dispatcher.last_error, "OSError: disk full");
  assert.deepEqual(d.store.persisted_runs, ["run_1"]);
});

test("hydrate requires a workflow_id body and maps {id, plans, runs, hydrated}", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/hydrate");
    assert.equal(method, "POST");
    // The Rust route extracts Json(body) and reads workflow_id; posting no body is a 400.
    assert.deepEqual(payload, { workflow_id: "wf-1" });
    return { id: "wf-1", plans: 2, runs: 5, hydrated: true };
  });
  const report = await wf.hydrateWorkflowEngine("wf-1");
  assert.equal(report.workflow_id, "wf-1");
  assert.equal(report.plans, 2);
  assert.equal(report.runs, 5);
  assert.equal(report.hydrated, true);
});

test("turn posts the required run_id and maps {id, turns}", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/turns");
    assert.equal(method, "POST");
    // /workflows/turns reads run_id from the body and 404s without it.
    assert.deepEqual(payload, { run_id: "run_x" });
    return { id: "run_x", turns: 4 };
  });
  const outcome = await wf.runWorkflowTurn({ run_id: "run_x" });
  assert.equal(outcome.run_id, "run_x");
  assert.equal(outcome.turns, 4);
});

test("a failed step rejects instead of returning a fake run", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run_abc/step");
    assert.equal(method, "POST");
    throw new Error("HTTP 500 from gateway");
  });
  await assert.rejects(() => wf.stepWorkflowRun("run_abc"), /HTTP 500 from gateway/);
});

test("resolveRunApproval posts the displayed waiting revision to the exact approvals path", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/runs/run_abc/approvals/n2");
    assert.equal(method, "POST");
    assert.deepEqual(payload, {
      decision: "rejected",
      expected_revision: 7,
      approved: false,
      feedback: "too risky",
    });
    return { run_id: "run_abc", status: "failed", waiting_nodes: [] };
  });
  const run = await wf.resolveRunApproval("run_abc", "n2", false, 7, "too risky");
  assert.equal(run.status, "failed");
});

test("the Rust approval envelope is not mistaken for a run", async () => {
  // workflows.rs:approve_node answers {id, node, decision, approved,
  // awaiting_seq} - a decision record, not a run_json. Only the run id is a
  // run field; nothing else may be invented from it.
  setHttpHandler(() => ({
    id: "run_abc",
    node: "n2",
    decision: "approved",
    approved: true,
    awaiting_seq: 7,
  }));
  const run = await wf.resolveRunApproval("run_abc", "n2", true, 7);
  assert.equal(run.run_id, "run_abc");
  assert.equal(run.status, "unknown", "the route reports a decision, not a run state");
  assert.deepEqual(run.waiting_nodes, []);
  assert.equal(run.waiting_reason, null);
  assert.equal(run.approval_request_id, null);
});

test("getRunEvents retains the durable event sequence and node", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run_abc/events");
    assert.equal(method, "GET");
    return {
      data: [
        {
          id: "wre_waiting",
          seq: 7,
          kind: "run.awaiting_approval",
          node: "gate",
          created_at: "2026-12-22T00:00:00Z",
          payload: {},
        },
      ],
    };
  });
  const result = await wf.getRunEvents("run_abc");
  assert.equal(result.events[0].seq, 7);
  assert.equal(result.events[0].node, "gate");
});

test("startWorkflowRun posts the fields the ext start route reads", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/wf-1/runs");
    assert.equal(method, "POST");
    // phoenix-api-parity-ext's start_run reads plan_version/project_id/run_id;
    // initial_state and mode belong to the execution host's other route.
    assert.deepEqual(payload, { plan_version: 2, project_id: "proj-1", run_id: "wrun_x" });
    return {
      run_id: "wrun_x",
      workflow_id: "wf-1",
      plan_version: 2,
      state: "created",
      detail: "the run exists in the runtime's own run table; the runtime advances it",
    };
  });
  const run = await wf.startWorkflowRun("wf-1", {
    plan_version: 2,
    project_id: "proj-1",
    run_id: "wrun_x",
  });
  assert.equal(run.run_id, "wrun_x");
  assert.equal(run.workflow_id, "wf-1");
  assert.equal(run.status, "created");
  assert.equal(run.graph_version, 2);
});

test("startWorkflowRun sends an empty JSON body when it asks for nothing", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/wf-1/runs");
    assert.equal(method, "POST");
    // The route extracts Json(body): a JSON body is required even when empty.
    assert.deepEqual(payload, {});
    return { run_id: "wrun_y", workflow_id: "wf-1", plan_version: 1, state: "created" };
  });
  const run = await wf.startWorkflowRun("wf-1");
  assert.equal(run.run_id, "wrun_y");
});

test("checkpoints keep test_passed null when tests never ran", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/checkpoints");
    return [
      {
        checkpoint_id: "chk_1",
        label: "L",
        created_at: 1760000000.5,
        files_count: 4,
        test_passed: null,
        failure_count: 0,
        git_ref: null,
      },
      {
        checkpoint_id: "chk_2",
        label: "T",
        created_at: 1760000001,
        files_count: 1,
        test_passed: true,
        failure_count: 0,
        git_ref: "refs/alpha-checkpoints/chk_2",
      },
    ];
  });
  const list = await wf.listCheckpoints();
  assert.equal(list[0].test_passed, null);
  assert.equal(list[1].test_passed, true);
  assert.equal(list[0].created_at, 1760000000.5);
});

test("jobs: null timestamps stay null (never epoch 0) and metadata title is surfaced", async () => {
  setHttpHandler((path) => {
    assert.match(path, /^\/jobs\?/);
    return [
      {
        job_id: "job-1",
        status: "queued",
        exit_code: 0,
        stdout: "",
        stderr: "",
        execution_seconds: 0,
        artifacts: [],
        error: null,
        started_at: null,
        completed_at: null,
        metadata: { title: "Build", priority: "high" },
      },
      {
        job_id: "job-2",
        status: "completed",
        exit_code: 1,
        stdout: "ok\n",
        stderr: "boom",
        execution_seconds: 1.25,
        artifacts: [],
        error: null,
        started_at: 100.5,
        completed_at: 101.75,
        metadata: {},
      },
    ];
  });
  const jobs = await wf.listJobs();
  assert.equal(jobs[0].started_at, null);
  assert.equal(jobs[0].completed_at, null);
  assert.equal(jobs[0].title, "Build");
  assert.equal(jobs[1].title, undefined);
  assert.equal(jobs[1].exit_code, 1);
  assert.equal(jobs[1].started_at, 100.5);
});

test("job logs map stdout/stderr/exit verbatim", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/jobs/job-1/logs");
    return {
      job_id: "job-1",
      status: "failed",
      exit_code: 2,
      stdout: "out",
      stderr: "err",
      execution_seconds: 3.5,
    };
  });
  const logs = await wf.getJobLogs("job-1");
  assert.equal(logs.exit_code, 2);
  assert.equal(logs.stdout, "out");
  assert.equal(logs.stderr, "err");
  assert.equal(logs.execution_seconds, 3.5);
});

test("plan history maps versions and keeps latest_source null when absent", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/workflows/wf-1/plans");
    return { workflow_id: "wf-1", versions: [1, 2], count: 2, latest_source: null };
  });
  const history = await wf.listWorkflowPlans("wf-1");
  assert.deepEqual(history.versions, [1, 2]);
  assert.equal(history.latest_source, null);
});

test("listWorkflowRuns maps runs envelope and preserves statuses honestly", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs?status=running&limit=10");
    assert.equal(method, "GET");
    return {
      runs: [
        {
          run_id: "run_dyn_1",
          workflow_id: "wf_dyn_1",
          status: "running",
          graph_version: 3,
          active_nodes: ["task_02"],
          completed_nodes: ["task_01"],
          failed_nodes: [],
          waiting_nodes: [],
          waiting_reason: null,
          created_at: "2026-09-24T12:00:00Z",
          updated_at: "2026-09-24T12:05:00Z",
        },
      ],
      count: 1,
    };
  });
  const runs = await wf.listWorkflowRuns({ status: "running", limit: 10 });
  assert.equal(runs.length, 1);
  assert.equal(runs[0].run_id, "run_dyn_1");
  assert.equal(runs[0].status, "running");
  assert.equal(runs[0].graph_version, 3);
  assert.deepEqual(runs[0].completed_nodes, ["task_01"]);
});

test("perceiveDynamicWorkflow maps the Rust route's {observed, proposal}", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/dynamic/perceive");
    assert.equal(method, "POST");
    assert.equal(payload.prompt, "boost feature implementation");
    // The Rust route reports how many workflows it observed and echoes a graph
    // proposal; it sends no perception/goal/resources decomposition.
    return { observed: 12, proposal: { nodes: { n1: { id: "n1" } }, edges: [] } };
  });
  const res = await wf.perceiveDynamicWorkflow("boost feature implementation");
  assert.equal(res.observed, 12);
  assert.deepEqual(res.proposal, { nodes: { n1: { id: "n1" } }, edges: [] });
  assert.equal("perception" in res, false);
  assert.equal("goal" in res, false);
  assert.equal("resources" in res, false);
});

test("perceiveDynamicWorkflow keeps a null proposal null", async () => {
  setHttpHandler(() => ({ observed: 0, proposal: null }));
  const res = await wf.perceiveDynamicWorkflow("anything");
  assert.equal(res.observed, 0);
  assert.equal(res.proposal, null);
});

test("executeDynamicWorkflow maps the persisted workflow the route returns", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/dynamic/execute");
    assert.equal(method, "POST");
    assert.equal(payload.name, "build system");
    return {
      id: "wfl_exec_1",
      name: "build system-abc123",
      description: "assembled at run time",
      graph: { nodes: {}, edges: [] },
      executor: "dynamic",
      state: "draft",
      owner_id: null,
      created_at: "2026-12-17T00:00:00Z",
      updated_at: null,
    };
  });
  const res = await wf.executeDynamicWorkflow({ prompt: "build system" });
  assert.equal(res.workflow_id, "wfl_exec_1");
  assert.equal(res.name, "build system-abc123");
  assert.equal(res.executor, "dynamic");
  assert.equal(res.state, "draft");
  assert.equal(res.updated_at, null);
  // The route persists a definition; it returns no run or execution telemetry.
  assert.equal("run_id" in res, false);
  assert.equal("metadata" in res, false);
});

test("replanWorkflowRun posts the required reason and maps the ext request envelope", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/runs/r1/replan");
    assert.equal(method, "POST");
    // The ext route (workflows_ext.rs) requires a non-empty reason and records
    // optional steps; it reads no resume/failed_node_id/error_message.
    assert.equal(payload.reason, "node t1 failed");
    assert.deepEqual(payload.steps, [{ op: "retry", node: "t1" }]);
    return {
      request_id: "replan_1",
      run_id: "r1",
      state: "requested",
      detail: "the replan is durable; the runtime applies it to the live run",
      record: {
        id: "replan_1",
        collection: "workflow_replan_request",
        state: "requested",
        version: 0,
        body: {
          run_id: "r1",
          workflow_id: "w1",
          plan_version: 3,
          reason: "node t1 failed",
          steps: null,
          requested_at: "t",
        },
        created_at: "t",
        updated_at: "t",
      },
    };
  });
  const res = await wf.replanWorkflowRun("r1", {
    reason: "node t1 failed",
    steps: [{ op: "retry", node: "t1" }],
  });
  assert.equal(res.request_id, "replan_1");
  assert.equal(res.run_id, "r1");
  assert.equal(res.state, "requested");
  assert.equal(res.status, "requested");
  assert.equal(res.reason, "node t1 failed");
  // The route patches no graph inline: no new version, no operations, no run.
  assert.equal(res.new_graph_version, 0);
  assert.deepEqual(res.patch_operations, []);
  assert.equal(res.run, null);
  assert.equal(res.resume_error, null);
});

test("replanWorkflowRun always sends a non-empty reason", async () => {
  let seen = null;
  setHttpHandler((_path, _method, payload) => {
    seen = payload;
    return { request_id: "replan_2", run_id: "r1", state: "requested" };
  });
  await wf.replanWorkflowRun("r1", { resume: true, failed_node_id: "t9" });
  assert.equal(typeof seen.reason, "string");
  assert.ok(seen.reason.length > 0, "the route 400s on a missing reason");
  assert.match(seen.reason, /t9/, "the failed node names the default reason");
  assert.equal("resume" in seen, false, "the ext route reads no resume flag");
});

test("compensateWorkflowRun maps the route's {id, compensated, nodes}", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/r1/compensate");
    assert.equal(method, "POST");
    // The Rust route records a run.compensated event and returns {id, compensated, nodes}.
    return { id: "r1", compensated: 2, nodes: ["comp_t1", "comp_t2"] };
  });
  const comp = await wf.compensateWorkflowRun("r1");
  assert.equal(comp.run_id, "r1");
  assert.equal(comp.compensated, 2);
  assert.deepEqual(comp.nodes, ["comp_t1", "comp_t2"]);
  // No executed/status field exists on this route's response.
  assert.equal("executed" in comp, false);
});
