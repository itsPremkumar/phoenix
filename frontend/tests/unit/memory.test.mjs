// memory.test.mjs — the frontend memory clients against the Phoenix runtime.
//
// The runtime is the source of truth. These tests pin the routes, verbs,
// request payloads and the exact envelope mapping (`{data: [...]}` for tier
// lists, `{hits, tiers, count}` for recall). A failed read rejects; it never
// becomes an empty list that would look like a real empty store.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { requireStub } from "../support/transitive-import-stubs.mjs";

const source = readFileSync(new URL("../../src/lib/memory.ts", import.meta.url), "utf8");
const compiled = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;

function loadMemory(getImpl, sendImpl) {
  const calls = [];
  const sends = [];
  const exports = {};
  // W2 also wires `./sse-channel` into the real memory client; the shared
  // helper supplies it (real source), so only `./http` is recorded here.
  new Function("exports", "require", compiled)(
    exports,
    requireStub({
      "./http": {
        async get(path, timeoutMs) {
          calls.push({ path, method: "GET", timeoutMs });
          if (!getImpl) throw new Error("unexpected read");
          return getImpl(path, timeoutMs);
        },
        async send(path, method, payload, timeoutMs) {
          sends.push({ path, method, payload, timeoutMs });
          if (!sendImpl) throw new Error("unexpected write");
          return sendImpl(path, method, payload, timeoutMs);
        },
        asList(body, keys) {
          if (Array.isArray(body)) return body;
          for (const key of keys) if (Array.isArray(body?.[key])) return body[key];
          return [];
        },
        pick(body, keys, fallback) {
          for (const key of keys)
            if (body?.[key] !== undefined && body?.[key] !== null) return body[key];
          return fallback;
        },
      },
    }),
  );
  return { memory: exports, calls, sends };
}

test("fetchMemory reads GET /memory/facts and maps the runtime data envelope", async () => {
  const { memory, calls } = loadMemory(() => ({
    data: [{ id: "msem_1", content: "User prefers TypeScript", state: "asserted" }],
  }));

  assert.deepEqual(await memory.fetchMemory(), {
    facts: [{ id: "msem_1", content: "User prefers TypeScript", state: "asserted" }],
  });
  assert.deepEqual(calls, [{ path: "/memory/facts", method: "GET", timeoutMs: undefined }]);
});

test("fetchMemory rejects instead of rendering an unreadable store as empty", async () => {
  const { memory } = loadMemory(() => {
    throw new Error("memory store unreadable");
  });

  await assert.rejects(memory.fetchMemory(), /memory store unreadable/);
});

test("reloadMemory posts to /memory/reload and re-reads facts", async () => {
  const { memory, calls, sends } = loadMemory(
    () => ({ data: [{ id: "msem_1", content: "x" }] }),
    () => ({ reloaded: true, pruned: 0 }),
  );

  assert.deepEqual(await memory.reloadMemory(), {
    facts: [{ id: "msem_1", content: "x" }],
  });
  assert.deepEqual(sends, [
    { path: "/memory/reload", method: "POST", payload: {}, timeoutMs: undefined },
  ]);
  assert.deepEqual(calls, [{ path: "/memory/facts", method: "GET", timeoutMs: undefined }]);
});

test("addFact creates a semantic fact; deleteFact encodes the id", async () => {
  const { memory, sends } = loadMemory(undefined, () => ({}));

  await memory.addFact("Always run tests");
  await memory.deleteFact("a/b");

  assert.deepEqual(sends[0], {
    path: "/memory/cognitive/semantic",
    method: "POST",
    payload: { content: "Always run tests" },
    timeoutMs: undefined,
  });
  assert.equal(sends[1].path, "/memory/facts/a%2Fb");
  assert.equal(sends[1].method, "DELETE");
});

test("fetchCognitiveOverview maps the runtime's tier array, not a nested metrics object", async () => {
  const { memory, calls } = loadMemory(() => ({
    scope: "workspace",
    tiers: [
      { tier: "episodic", count: 3 },
      { tier: "semantic", count: 2 },
      { tier: "custom", count: null },
    ],
  }));

  assert.deepEqual(await memory.fetchCognitiveOverview(), {
    scope: "workspace",
    tiers: [
      { tier: "episodic", count: 3 },
      { tier: "semantic", count: 2 },
      { tier: "custom", count: null },
    ],
  });
  assert.deepEqual(calls, [
    { path: "/memory/cognitive/overview", method: "GET", timeoutMs: undefined },
  ]);
});

test("recallCognitiveMemory sends the query and maps the hits envelope", async () => {
  const { memory, sends } = loadMemory(undefined, () => ({
    hits: [
      {
        id: "msem_1",
        tier: "semantic",
        content: "TypeScript is preferred",
        confidence: 0.8,
        state: "supported",
      },
      {
        id: "mepi_1",
        tier: "episodic",
        content: "Ran the build",
        strength: 0.6,
        trace: { tool: "build" },
      },
    ],
    tiers: ["semantic", "episodic"],
    count: 2,
  }));

  const result = await memory.recallCognitiveMemory({ query: "typescript", limit: 6 });

  assert.deepEqual(sends, [
    {
      path: "/memory/cognitive/recall",
      method: "POST",
      payload: { query: "typescript", limit: 6 },
      timeoutMs: undefined,
    },
  ]);
  assert.equal(result.count, 2);
  assert.deepEqual(result.tiers, ["semantic", "episodic"]);
  assert.deepEqual(result.hits[0], {
    id: "msem_1",
    tier: "semantic",
    content: "TypeScript is preferred",
    title: null,
    state: "supported",
    confidence: 0.8,
    strength: null,
  });
  assert.equal(result.hits[1].strength, 0.6);
});

test("working memory reads the data envelope and writes task_id/key/value", async () => {
  const { memory, calls, sends } = loadMemory(
    () => ({
      data: [
        {
          id: "mwrk_1",
          scope: "workspace",
          task_id: "task-1",
          key: "goal",
          value: "ship the fix",
          created_at: "2026-10-23T10:00:00Z",
          expires_at: null,
        },
      ],
    }),
    () => ({
      id: "mwrk_2",
      scope: "workspace",
      task_id: "task-1",
      key: "focus",
      value: "tests",
      created_at: "2026-10-23T10:00:00Z",
      expires_at: null,
    }),
  );

  const items = await memory.fetchWorkingMemory();
  assert.equal(items[0].task_id, "task-1");
  assert.equal(items[0].key, "goal");
  assert.equal(items[0].value, "ship the fix");

  const added = await memory.addWorkingMemory("task-1", "focus", "tests");
  assert.equal(added.value, "tests");
  assert.deepEqual(sends[0], {
    path: "/memory/cognitive/working",
    method: "POST",
    payload: { task_id: "task-1", key: "focus", value: "tests" },
    timeoutMs: undefined,
  });

  await memory.clearWorkingMemory();
  assert.equal(sends[1].path, "/memory/cognitive/working");
  assert.equal(sends[1].method, "DELETE");
  assert.deepEqual(calls, [
    { path: "/memory/cognitive/working", method: "GET", timeoutMs: undefined },
  ]);
});

test("episodic memory reads the data envelope and posts content/outcome", async () => {
  const row = {
    id: "mepi_1",
    scope: "workspace",
    content: "Ran the tests",
    outcome: "success",
    strength: 0.7,
    trace: { command: "cargo test" },
    sources: [],
    created_at: "2026-10-23T10:00:00Z",
    expires_at: null,
  };
  const { memory, calls, sends } = loadMemory(
    () => ({ data: [row] }),
    () => row,
  );

  assert.equal((await memory.fetchEpisodicMemory())[0].content, "Ran the tests");
  await memory.recordEpisodicTrace("Ran the tests", "success");

  assert.deepEqual(calls, [
    { path: "/memory/cognitive/episodic", method: "GET", timeoutMs: undefined },
  ]);
  assert.deepEqual(sends, [
    {
      path: "/memory/cognitive/episodic",
      method: "POST",
      payload: { content: "Ran the tests", outcome: "success" },
      timeoutMs: undefined,
    },
  ]);
});

test("semantic beliefs read object/state and post the full belief payload", async () => {
  const row = {
    id: "msem_1",
    scope: "workspace",
    subject: "User",
    predicate: "prefers",
    object: "TypeScript",
    content: "User prefers TypeScript",
    state: "asserted",
    confidence: 0.5,
    sources: [],
    created_at: "2026-10-23T10:00:00Z",
    updated_at: null,
  };
  const { memory, calls, sends } = loadMemory(
    () => ({
      data: [row],
      edges: [
        {
          id: "msem_1",
          from_id: "User",
          to_id: "TypeScript",
          relation: "prefers",
          weight: 0.5,
          metadata: { scope: "workspace", state: "asserted" },
          valid_from: null,
          valid_to: null,
          created_at: "2026-10-23T10:00:00Z",
        },
      ],
    }),
    () => row,
  );

  const graph = await memory.fetchSemanticGraph();
  assert.equal(graph.nodes[0].object, "TypeScript");
  assert.equal(graph.nodes[0].state, "asserted");
  assert.deepEqual(graph.edges[0], {
    id: "msem_1",
    from_id: "User",
    to_id: "TypeScript",
    relation: "prefers",
    weight: 0.5,
    metadata: { scope: "workspace", state: "asserted" },
    valid_from: null,
    valid_to: null,
    created_at: "2026-10-23T10:00:00Z",
  });

  await memory.addSemanticBelief("User", "prefers", "TypeScript");
  assert.deepEqual(sends[0], {
    path: "/memory/cognitive/semantic",
    method: "POST",
    payload: {
      content: "User prefers TypeScript",
      subject: "User",
      predicate: "prefers",
      object: "TypeScript",
      confidence: 0.5,
    },
    timeoutMs: undefined,
  });

  await memory.deleteSemanticBelief("a/b");
  assert.equal(sends[1].path, "/memory/cognitive/semantic/a%2Fb");
  assert.equal(sends[1].method, "DELETE");
  assert.deepEqual(calls, [
    { path: "/memory/cognitive/semantic", method: "GET", timeoutMs: undefined },
  ]);
});

test("semantic graph accepts older runtime envelopes without an edges field", async () => {
  const { memory } = loadMemory(() => ({ data: [] }));

  assert.deepEqual(await memory.fetchSemanticGraph(), { nodes: [], edges: [] });
});

test("procedural skills use skill_id/title/steps and preserve outcome counts", async () => {
  const row = {
    id: "mpro_1",
    scope: "workspace",
    skill_id: "run-tests",
    title: "Run tests",
    steps: ["cargo test"],
    success_count: 2,
    failure_count: 1,
    created_at: "2026-10-23T10:00:00Z",
    updated_at: null,
  };
  const { memory, calls, sends } = loadMemory(
    () => ({ data: [row] }),
    () => row,
  );

  const skills = await memory.fetchProceduralSkills();
  assert.equal(skills[0].title, "Run tests");
  assert.deepEqual(skills[0].steps, ["cargo test"]);
  assert.equal(skills[0].success_count, 2);

  await memory.registerProceduralSkill("run-tests", "Run tests", ["cargo test"]);
  assert.deepEqual(sends[0], {
    path: "/memory/cognitive/procedural",
    method: "POST",
    payload: { skill_id: "run-tests", title: "Run tests", steps: ["cargo test"] },
    timeoutMs: undefined,
  });

  await memory.deleteProceduralSkill("run/tests");
  assert.equal(sends[1].path, "/memory/cognitive/procedural/run%2Ftests");
  assert.deepEqual(calls, [
    { path: "/memory/cognitive/procedural", method: "GET", timeoutMs: undefined },
  ]);
});

test("prospective memory reads the data envelope and transitions by id", async () => {
  const row = {
    id: "mpros_1",
    scope: "workspace",
    intent: "remind me to run the tests",
    state: "pending",
    trigger: { kind: "time" },
    due_at: "2026-10-24T10:00:00Z",
    created_at: "2026-10-23T10:00:00Z",
    completed_at: null,
  };
  const { memory, calls, sends } = loadMemory(
    () => ({ data: [row] }),
    () => ({}),
  );

  const items = await memory.fetchProspectiveMemory();
  assert.equal(items[0].intent, "remind me to run the tests");
  assert.equal(items[0].state, "pending");
  assert.equal(items[0].due_at, "2026-10-24T10:00:00Z");

  await memory.transitionProspectiveMemory("a/b", "complete");
  await memory.transitionProspectiveMemory("plain", "cancel");

  assert.deepEqual(sends, [
    {
      path: "/memory/prospective/a%2Fb/complete",
      method: "POST",
      payload: {},
      timeoutMs: undefined,
    },
    { path: "/memory/prospective/plain/cancel", method: "POST", payload: {}, timeoutMs: undefined },
  ]);
  assert.deepEqual(calls, [{ path: "/memory/prospective", method: "GET", timeoutMs: undefined }]);
});

test("consolidation and reconciliation map the runtime's measured counters", async () => {
  const { memory, sends } = loadMemory(undefined, (path) => {
    if (path === "/memory/cognitive/consolidate") {
      return { scope: "workspace", moved: 2, facts: ["msem_1", "msem_2"] };
    }
    return {
      scope: "workspace",
      expired_working: 1,
      cleared_working: 3,
      cancelled_intentions: 2,
    };
  });

  assert.deepEqual(await memory.triggerConsolidation(), {
    scope: "workspace",
    moved: 2,
    facts: ["msem_1", "msem_2"],
  });
  assert.deepEqual(await memory.triggerBeliefReconciliation(), {
    scope: "workspace",
    reconciled_count: null,
    conflicts_detected_count: null,
    conflicts_truncated: null,
    details: [],
    expired_working: 1,
    cleared_working: 3,
    cancelled_intentions: 2,
  });
  assert.deepEqual(
    sends.map((send) => [send.path, send.method, send.payload]),
    [
      ["/memory/cognitive/consolidate", "POST", {}],
      ["/memory/cognitive/reconcile", "POST", {}],
    ],
  );
});

test("a failed write rejects with the runtime's reason", async () => {
  const { memory } = loadMemory(undefined, () => {
    throw new Error("working memory store unavailable");
  });

  await assert.rejects(
    memory.addWorkingMemory("task", "goal", "value"),
    /working memory store unavailable/,
  );
});

test("substrate record lists and details share one record projection", async () => {
  const row = {
    content: "Remember this",
    pillar: "semantic",
    category: "fact",
    state: "active",
    confidence: 0.8,
    trust: 0.7,
    salience: 0.6,
    about: "project phoenix",
    source_kind: "operator",
    source_ref: "note-1",
    asserted_at: "2026-12-20T12:00:00Z",
    valid_from: "2026-12-20T12:00:00Z",
    valid_until: null,
    supersedes: null,
    created_at: "2026-12-20T12:00:00Z",
  };
  const { memory } = loadMemory((path) => {
    if (path === "/memory/substrate") return { records: [{ ...row, id: "rec_list" }] };
    if (path === "/memory/substrate/rec_detail") return { record: row };
    throw new Error(`unexpected read ${path}`);
  });

  const [listed] = await memory.fetchSubstrateRecords();
  const detail = await memory.fetchSubstrateDetail("rec_detail");
  const expected = {
    content: "Remember this",
    pillar: "semantic",
    category: "fact",
    state: "active",
    confidence: 0.8,
    trust: 0.7,
    salience: 0.6,
    about: "project phoenix",
    source_kind: "operator",
    source_ref: "note-1",
    asserted_at: "2026-12-20T12:00:00Z",
    valid_from: "2026-12-20T12:00:00Z",
    valid_until: null,
    supersedes: null,
    created_at: "2026-12-20T12:00:00Z",
  };
  assert.deepEqual(listed, { ...expected, id: "rec_list" });
  assert.deepEqual(detail.record, { ...expected, id: "rec_detail" });
});

test("fetchLifecycleWatermark queries the substrate route and returns the watermark response", async () => {
  const sample = {
    owner: "default",
    workspace: "default",
    watermark: {
      owner: "default",
      workspace: "default",
      last_pass_at: "2026-11-08T09:00:00Z",
      passes_completed: 12,
      last_dispatched_intentions: ["int_1", "int_2"],
      last_report: { due_intentions: 2, watermark_saved: true },
    },
  };
  const { memory, calls } = loadMemory(() => sample);

  const res = await memory.fetchLifecycleWatermark();
  assert.deepEqual(res, sample);
  assert.deepEqual(calls, [
    { path: "/memory/substrate/lifecycle/watermark", method: "GET", timeoutMs: undefined },
  ]);

  // The route scopes by the caller's derived owner and an explicit WORKSPACE;
  // it reads no `owner` query parameter, so a typed owner must be sent as the
  // workspace it is, not labelled onto the default workspace's watermark.
  const resScoped = await memory.fetchLifecycleWatermark("custom_workspace");
  assert.deepEqual(resScoped, sample, "the server's own owner/workspace labels survive verbatim");
  assert.deepEqual(calls[1], {
    path: "/memory/substrate/lifecycle/watermark?workspace=custom_workspace",
    method: "GET",
    timeoutMs: undefined,
  });
  assert.ok(!calls[1].path.includes("owner="), "the server ignores an owner parameter");
});

test("fetchLifecycleWatermark rejects on failure instead of reading as no watermark", async () => {
  const { memory } = loadMemory(() => {
    throw new Error("service unavailable");
  });

  // A 503 is not "no watermark recorded yet": the caller shows the failure.
  await assert.rejects(memory.fetchLifecycleWatermark(), /service unavailable/);
});

test("promoteSensoryFrame posts to the sensory promote route", async () => {
  const { memory, sends } = loadMemory(undefined, () => ({
    record_id: "rec_ep_1",
    frame_id: "frame_99",
    modality: "text",
    category: "episodic",
    source_kind: "sensory",
  }));

  const result = await memory.promoteSensoryFrame({
    frame_id: "frame_99",
    content: "Detected motion near gateway",
    importance: 0.85,
    salience: 0.9,
  });

  assert.equal(result.record_id, "rec_ep_1");
  assert.equal(result.frame_id, "frame_99");
  assert.deepEqual(sends, [
    {
      path: "/memory/substrate/sensory/promote",
      method: "POST",
      payload: {
        frame_id: "frame_99",
        modality: "text",
        summary: "Detected motion near gateway",
        content: "Detected motion near gateway",
        importance: 0.85,
        salience: 0.9,
        about: undefined,
        workspace: undefined,
      },
      timeoutMs: undefined,
    },
  ]);
});

test("streamBlackboardSection follows the stream and cleans up", () => {
  const originalEventSource = globalThis.EventSource;
  const events = [];
  const sources = [];
  let closed = false;

  class MockEventSource {
    constructor(url) {
      this.url = url;
      this.listeners = {};
      sources.push(this);
    }
    addEventListener(name, fn) {
      this.listeners[name] = fn;
    }
    close() {
      closed = true;
    }
  }

  globalThis.EventSource = MockEventSource;
  try {
    const { memory } = loadMemory();
    const cleanup = memory.streamBlackboardSection("alerts", (entry) => {
      events.push(entry);
    });

    assert.equal(typeof cleanup, "function");
    assert.equal(
      sources[0].url,
      "/api/memory/substrate/blackboard/alerts/stream?follow=true",
      "without follow the server answers one snapshot, closes, and the browser reopens forever",
    );
    assert.ok(
      Object.keys(sources[0].listeners).includes("error"),
      "the server's error frame is a frame the client listens for",
    );
    cleanup();
    assert.equal(closed, true);
  } finally {
    globalThis.EventSource = originalEventSource;
  }
});

test("triggerSubstrateLifecyclePass posts to lifecycle run route", async () => {
  const { memory, sends } = loadMemory(undefined, () => ({
    owner: "local",
    workspace: "default",
    report: { passes_completed: 1, due_intentions: 2, watermark_saved: true },
  }));

  const result = await memory.triggerSubstrateLifecyclePass("default");
  assert.equal(result.owner, "local");
  assert.equal(result.report.due_intentions, 2);
  assert.deepEqual(sends, [
    {
      path: "/memory/substrate/lifecycle/run",
      method: "POST",
      payload: { workspace: "default" },
      timeoutMs: undefined,
    },
  ]);
});

test("recordSubstrateRecallFeedback posts strategy reward to recall feedback route", async () => {
  const { memory, sends } = loadMemory(undefined, () => ({
    owner: "local",
    arm: { strategy: "adaptive", pulls: 3, reward_sum: 2.5, reward_sq: 2.25 },
  }));

  const result = await memory.recordSubstrateRecallFeedback({
    strategy: "adaptive",
    useful: true,
    hit_count: 5,
  });

  assert.equal(result.arm.strategy, "adaptive");
  assert.equal(result.arm.pulls, 3);
  assert.deepEqual(sends, [
    {
      path: "/memory/substrate/recall/feedback",
      method: "POST",
      payload: { strategy: "adaptive", useful: true, hit_count: 5 },
      timeoutMs: undefined,
    },
  ]);
});

test("exportSubstrateBundle queries export endpoint with optional filters", async () => {
  const { memory, calls } = loadMemory(() => ({
    version: 1,
    owner: "local",
    workspace: "ws_alpha",
    exported_at: "2026-11-08T12:00:00Z",
    records: [{ id: "rec_1", content: "data" }],
    associations: [],
    parametric_registry: [],
    checksum: "sha256:abcd",
  }));

  const bundle = await memory.exportSubstrateBundle({ workspace: "ws_alpha", limit: 50 });
  assert.equal(bundle.version, 1);
  assert.equal(bundle.checksum, "sha256:abcd");
  assert.deepEqual(calls, [
    {
      path: "/memory/substrate/export?workspace=ws_alpha&limit=50",
      method: "GET",
      timeoutMs: undefined,
    },
  ]);
});

test("importSubstrateBundle posts bundle with dry_run flag", async () => {
  const { memory, sends } = loadMemory(undefined, () => ({
    dry_run: true,
    committed: 10,
    superseded: 2,
    uncertain_gated: 1,
    skipped: 0,
    relations_restored: 4,
    parametric_restored: 1,
  }));

  const mockBundle = {
    version: 1,
    owner: "local",
    workspace: "default",
    exported_at: "2026-11-08T12:00:00Z",
    records: [],
    associations: [],
    parametric_registry: [],
    checksum: "sha256:abcd",
  };

  const report = await memory.importSubstrateBundle(mockBundle, true);
  assert.equal(report.dry_run, true);
  assert.equal(report.committed, 10);
  assert.deepEqual(sends, [
    {
      path: "/memory/substrate/import",
      method: "POST",
      payload: { bundle: mockBundle, dry_run: true },
      timeoutMs: undefined,
    },
  ]);
});

test("runSubstrateBenchmark posts benchmark execution request", async () => {
  const { memory, sends } = loadMemory(undefined, () => ({
    strategies_evaluated: 7,
    precision_at_1: 0.85,
    recall_at_k: 0.95,
    latency_p50_ms: 2.1,
    latency_p95_ms: 6.4,
    entries: [
      {
        strategy: "adaptive",
        query: "rust memory safety",
        expected_id: "rec_target",
        retrieved_ids: ["rec_target"],
        hit_at_1: true,
        hit_at_k: true,
        latency_ms: 1.8,
      },
    ],
  }));

  const report = await memory.runSubstrateBenchmark({ workspace: "test_ws", cleanup: true });
  assert.equal(report.strategies_evaluated, 7);
  assert.equal(report.entries[0].hit_at_1, true);
  assert.deepEqual(sends, [
    {
      path: "/memory/substrate/benchmark",
      method: "POST",
      payload: { workspace: "test_ws", cleanup: true },
      timeoutMs: undefined,
    },
  ]);
});
