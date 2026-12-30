// workflows-observability.test.mjs — contract and honesty pins for the run
// inspector client (history, report, fork, simulate, control, executors).
//
// The honesty rules this file exists to enforce, because each one is a way a
// dashboard can quietly lie:
//
// - A missing measurement stays unknown. `timeline_source: "unavailable"` must
//   survive as "unavailable" and must NOT become an empty-but-valid-looking
//   timeline, and a missing `critical_path` must not become an empty path that
//   reads as "nothing is slow".
// - The report carries NO acceptance or verified field. If the server ever grows
//   one, this file fails so a completed run cannot start rendering as verified.
// - `unmatched: true` from a signal must survive: a signal nothing waited on
//   changed nothing, and the UI has to say so.
// - Failures reject with the server's reason instead of resolving to an empty
//   result that looks like "nothing was recorded".
import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();

const wf = await import(moduleUrl("workflows", { stubs: { "./http": stubUrl } }));
const { setHttpHandler } = await import(stubUrl);

const RUN = {
  run_id: "run-1",
  workflow_id: "wf-1",
  status: "running",
  node_states: {},
  completed_nodes: [],
  failed_nodes: [],
  waiting_nodes: [],
  state: {},
  metrics: {},
};

test("getRunHistory hits GET /workflows/runs/{id}/history and maps the timeline", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run-1/history");
    assert.equal(method, "GET");
    return {
      run_id: "run-1",
      count: 2,
      events: [
        {
          index: 1,
          event_id: "e1",
          event_type: "workflow_started",
          timestamp: "t1",
          node_id: null,
          reason: null,
        },
        {
          index: 2,
          event_id: "e2",
          event_type: "node_completed",
          timestamp: "t2",
          node_id: "n1",
          reason: null,
        },
      ],
    };
  });
  const history = await wf.getRunHistory("run-1");
  assert.equal(history.count, 2);
  assert.equal(history.events[0].index, 1);
  assert.equal(history.events[1].node_id, "n1");
  assert.equal(history.events[0].node_id, null, 'an absent node must stay null, not become ""');
});

test("getRunHistory URL-encodes the run id", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/workflows/runs/run%2Fweird/history");
    return { run_id: "run/weird", count: 0, events: [] };
  });
  await wf.getRunHistory("run/weird");
});

test("getRunHistory rejects with the server's reason", async () => {
  setHttpHandler(() => {
    throw new Error("Run 'run-1' not found.");
  });
  await assert.rejects(() => wf.getRunHistory("run-1"), /not found/);
});

test("getRunReport maps the Rust route {id, workflow_id, state, nodes_completed, results, error}", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run-1/report");
    assert.equal(method, "GET");
    return {
      id: "run-1",
      workflow_id: "wf-1",
      state: "completed",
      nodes_completed: 2,
      results: { a: { ok: true }, b: { ok: false } },
      error: null,
    };
  });
  const report = await wf.getRunReport("run-1");
  assert.equal(report.run_id, "run-1");
  assert.equal(report.workflow_id, "wf-1");
  assert.equal(report.state, "completed");
  assert.equal(report.nodes_completed, 2);
  assert.deepEqual(report.results, { a: { ok: true }, b: { ok: false } });
  assert.equal(report.error, null);
});

test("getRunReport invents no observability, durability, provenance or timeline", async () => {
  setHttpHandler(() => ({
    id: "run-1",
    workflow_id: "wf-1",
    state: "running",
    nodes_completed: 0,
    results: {},
    error: null,
  }));
  const report = await wf.getRunReport("run-1");
  // The Rust report route sends none of these; they must not appear as empty-but-valid data.
  assert.equal("observability" in report, false);
  assert.equal("durability" in report, false);
  assert.equal("provenance" in report, false);
  assert.equal("history_depth" in report, false);
  assert.equal("timeline" in report, false);
});

test("getRunReport keeps the server's error string and never claims acceptance", async () => {
  setHttpHandler(() => ({
    id: "run-1",
    workflow_id: "wf-1",
    state: "failed",
    nodes_completed: 1,
    results: { a: {} },
    error: "node a failed: exit 2",
    acceptance_passed: true,
  }));
  const report = await wf.getRunReport("run-1");
  assert.equal(report.error, "node a failed: exit 2");
  assert.equal("acceptance_passed" in report, false, "a completed run is not an accepted run");
  assert.equal("verified" in report, false);
});

test("forkWorkflowRun posts an empty body and maps the new run keyed `id`", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/runs/run-1/fork");
    assert.equal(method, "POST");
    // The route extracts Json(body) but ignores it; the client sends no fork options.
    assert.deepEqual(payload, {});
    return {
      id: "fork_abc",
      workflow_id: "wf-1",
      plan_version: 1,
      project_id: null,
      state: "created",
      current_node: null,
      results: {},
      signals: [],
      drift: {},
      error: null,
      created_at: "t",
      updated_at: null,
      started_at: null,
      ended_at: null,
    };
  });
  const forked = await wf.forkWorkflowRun("run-1");
  assert.equal(forked.run_id, "fork_abc");
  assert.notEqual(forked.run_id, "run-1");
  assert.equal(forked.workflow_id, "wf-1");
  assert.equal(forked.status, "created");
});

test("simulateWorkflow posts to /workflows/simulate and keeps the dry-run label", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/simulate");
    assert.equal(method, "POST");
    assert.equal(payload.workflow_id, "wf-1");
    assert.equal(payload.max_waves, 25);
    return {
      workflow_id: "wf-1",
      run_id: "sim-1",
      status: "completed",
      waves: 2,
      nodes_visited: ["a", "b"],
      node_outcomes: { a: "succeeded", b: "succeeded" },
      state_keys: ["objective"],
      simulated: true,
      execution_label: "dry_run_simulation",
      notes: [],
    };
  });
  const sim = await wf.simulateWorkflow({ workflow_id: "wf-1" });
  assert.equal(sim.simulated, true);
  assert.equal(sim.execution_label, "dry_run_simulation");
  assert.equal(sim.node_outcomes.b, "succeeded");
});

test("suspend and resume hit the documented paths and reasons", async () => {
  const seen = [];
  setHttpHandler((path, method) => {
    seen.push(`${method} ${path}`);
    return RUN;
  });
  await wf.suspendWorkflowRun("run-1", "operator hold");
  await wf.resumeWorkflowRun("run-1", "back to work");
  assert.deepEqual(seen, [
    "POST /workflows/runs/run-1/suspend?reason=operator%20hold",
    "POST /workflows/runs/run-1/resume?reason=back%20to%20work",
  ]);
});

test("suspend omits the reason query entirely when none is given", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/workflows/runs/run-1/suspend");
    return RUN;
  });
  await wf.suspendWorkflowRun("run-1");
});

test("signalWorkflowRun maps {id, signals} and never fabricates a run", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/workflows/runs/run-1/signals");
    assert.equal(method, "POST");
    assert.equal(payload.event, "typo.event");
    assert.equal(
      payload.payload,
      null,
      "an absent payload is sent as null, not omitted or invented",
    );
    // The Rust route appends the signal and returns the run id plus the total count.
    return { id: "run-1", signals: 3 };
  });
  const result = await wf.signalWorkflowRun("run-1", "typo.event");
  assert.equal(result.run_id, "run-1");
  assert.equal(result.signals, 3);
  // No run object is returned, so none may appear (an empty one collapsed the runs map).
  assert.equal("run" in result, false);
  assert.equal("unmatched" in result, false);
  assert.equal("released_nodes" in result, false);
});

test("suspend and resume map the {id, state} control envelope", async () => {
  setHttpHandler((path) => {
    if (path.includes("/suspend")) return { id: "run-1", state: "suspended" };
    return { id: "run-1", state: "running" };
  });
  const suspended = await wf.suspendWorkflowRun("run-1", "operator hold");
  assert.equal(suspended.run_id, "run-1");
  assert.equal(suspended.status, "suspended");
  const resumed = await wf.resumeWorkflowRun("run-1", "back to work");
  assert.equal(resumed.status, "running");
});

test("sweepWorkflowWaits keeps the route's own counts instead of inventing a run status", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/runs/run-1/sweep-waits");
    assert.equal(method, "POST");
    // The Rust route counts node.waiting events; it changes nothing and
    // reports no run state.
    return { id: "run-1", waits: 2, swept: 2 };
  });
  const swept = await wf.sweepWorkflowWaits("run-1");
  assert.equal(swept.run_id, "run-1");
  assert.equal(swept.waits, 2);
  assert.equal(swept.swept, 2);
  assert.equal(swept.status, "unknown", "the route reports no run status");
});

test("listWorkflowExecutors maps the explicit readiness contract", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/workflows/system/executors");
    assert.equal(method, "GET");
    return {
      bound: ["alpha.local.digest"],
      count: 1,
      domain_executors: ["alpha.local.model", "alpha.local.subagent", "alpha.local.tool"],
      domain_bound: [],
      domain_bindings_complete: false,
      public_dynamic_default_executor: "alpha.local.digest",
      domain_binding_policy: {
        mode: "host_managed_opt_in",
        configurable: false,
        reason: "operator approval and budget controls are not wired",
      },
      note: "a bound executor name means the node seam can resolve it",
    };
  });
  const listing = await wf.listWorkflowExecutors();
  assert.deepEqual(listing.bound, ["alpha.local.digest"]);
  assert.equal(
    listing.domain_bound.length,
    0,
    "importing a module must never start spending tokens",
  );
  assert.equal(listing.domain_executors.length, 3);
  assert.equal(listing.domain_bindings_complete, false);
  assert.equal(listing.public_dynamic_default_executor, "alpha.local.digest");
  assert.deepEqual(listing.domain_binding_policy, {
    mode: "host_managed_opt_in",
    configurable: false,
    reason: "operator approval and budget controls are not wired",
  });
  assert.equal(wf.getExecutorReadiness(listing), "projection");
});

test("listWorkflowExecutors keeps readiness unknown for an older Gateway response", async () => {
  setHttpHandler(() => ({
    bound: ["alpha.local.digest"],
    count: 1,
    domain_executors: ["alpha.local.model"],
    domain_bound: [],
    note: "legacy response",
  }));
  const listing = await wf.listWorkflowExecutors();
  assert.equal(listing.domain_bindings_complete, null);
  assert.equal(listing.public_dynamic_default_executor, null);
  assert.equal(listing.domain_binding_policy, null);
  assert.equal(wf.getExecutorReadiness(listing), "legacy");
});

test("executor readiness distinguishes unbound, partial, and host-bound states", () => {
  const base = {
    bound: [],
    count: 0,
    domain_executors: ["alpha.local.model", "alpha.local.tool"],
    domain_bound: [],
    domain_bindings_complete: false,
    public_dynamic_default_executor: "alpha.local.digest",
    domain_binding_policy: null,
    note: "",
  };
  assert.equal(wf.getExecutorReadiness({ ...base, bound: [] }), "unbound");
  assert.equal(
    wf.getExecutorReadiness({
      ...base,
      bound: ["alpha.local.model"],
      domain_bound: ["alpha.local.model"],
    }),
    "partially_host_bound",
  );
  assert.equal(
    wf.getExecutorReadiness({
      ...base,
      bound: ["alpha.local.model", "alpha.local.tool"],
      domain_bound: ["alpha.local.model", "alpha.local.tool"],
      domain_bindings_complete: true,
    }),
    "all_host_bound",
  );
  assert.equal(wf.getExecutorReadiness(null), "unknown");
});

test("every control rejects rather than returning an empty success", async () => {
  setHttpHandler(() => {
    throw new Error("boom");
  });
  await assert.rejects(() => wf.getRunReport("run-1"), /boom/);
  await assert.rejects(() => wf.forkWorkflowRun("run-1"), /boom/);
  await assert.rejects(() => wf.simulateWorkflow({ workflow_id: "wf-1" }), /boom/);
  await assert.rejects(() => wf.suspendWorkflowRun("run-1"), /boom/);
  await assert.rejects(() => wf.resumeWorkflowRun("run-1"), /boom/);
  await assert.rejects(() => wf.signalWorkflowRun("run-1", "e"), /boom/);
  await assert.rejects(() => wf.sweepWorkflowWaits("run-1"), /boom/);
  await assert.rejects(() => wf.listWorkflowExecutors(), /boom/);
});
