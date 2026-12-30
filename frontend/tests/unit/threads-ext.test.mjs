import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const threads = await import(moduleUrl("threads-ext", { stubs: { "./http": httpUrl } }));
const { setHttpHandler } = await import(httpUrl);

test("fetchGoal preserves the server's evaluation and continuation measurements", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/threads/thread-1/goal");
    assert.equal(method, "GET");
    return {
      goal: {
        objective: "Ship the feature",
        status: "active",
        updated_at: "2026-10-15T10:00:00Z",
        continuation_count: 2,
        max_continuations: 8,
        no_progress_count: 1,
        max_no_progress_continuations: 2,
        last_evaluation: {
          satisfied: false,
          blocker: "goal_not_met_yet",
          reason: "The integration test is still failing.",
          evidence_summary: "pytest exited 1",
          run_id: "run-1",
          evaluated_at: "2026-10-15T10:00:00Z",
          stand_down_reason: "max_continuations_reached",
        },
      },
    };
  });

  assert.deepEqual(await threads.fetchGoal("thread-1"), {
    goal: "Ship the feature",
    status: "active",
    created_at: null,
    updated_at: "2026-10-15T10:00:00Z",
    continuation_count: 2,
    max_continuations: 8,
    no_progress_count: 1,
    max_no_progress_continuations: 2,
    last_evaluation: {
      satisfied: false,
      blocker: "goal_not_met_yet",
      reason: "The integration test is still failing.",
      evidence_summary: "pytest exited 1",
      run_id: "run-1",
      evaluated_at: "2026-10-15T10:00:00Z",
      stand_down_reason: "max_continuations_reached",
    },
  });
});

test("fetchGoal preserves a terminal completion receipt for the UI", async () => {
  setHttpHandler(() => ({
    goal: {
      objective: "Ship the feature",
      status: "completed",
      continuation_count: 3,
      max_continuations: 8,
      last_evaluation: {
        satisfied: true,
        blocker: "none",
        reason: "Acceptance evidence is present.",
        evidence_summary: "The final verification passed.",
        run_id: "run-final",
        evaluated_at: "2026-10-15T12:30:00Z",
      },
    },
  }));

  assert.deepEqual(await threads.fetchGoal("thread-complete"), {
    goal: "Ship the feature",
    status: "completed",
    created_at: null,
    updated_at: null,
    continuation_count: 3,
    max_continuations: 8,
    no_progress_count: null,
    max_no_progress_continuations: null,
    last_evaluation: {
      satisfied: true,
      blocker: "none",
      reason: "Acceptance evidence is present.",
      evidence_summary: "The final verification passed.",
      run_id: "run-final",
      evaluated_at: "2026-10-15T12:30:00Z",
      stand_down_reason: null,
    },
  });
});

test("fetchGoal keeps an explicit server-side absence distinct from a read failure", async () => {
  setHttpHandler(() => ({ goal: null }));
  assert.deepEqual(await threads.fetchGoal("thread-2"), {
    goal: null,
    status: null,
    created_at: null,
    updated_at: null,
    continuation_count: null,
    max_continuations: null,
    no_progress_count: null,
    max_no_progress_continuations: null,
    last_evaluation: null,
  });
});

test("fetchGoal propagates Gateway failures instead of returning no goal", async () => {
  setHttpHandler(() => {
    throw new Error("Gateway unavailable");
  });
  await assert.rejects(() => threads.fetchGoal("thread-3"), /Gateway unavailable/);
});

test("fetchGoal rejects malformed success envelopes", async () => {
  setHttpHandler(() => ({}));
  await assert.rejects(() => threads.fetchGoal("thread-4"), /malformed goal response/);
});

test("setGoal uses the exact Gateway request and returns the accepted state", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/threads/thread-5/goal");
    assert.equal(method, "PUT");
    assert.deepEqual(payload, { objective: "Verify the task" });
    return {
      goal: {
        objective: "Verify the task",
        status: "active",
        continuation_count: 0,
        max_continuations: 8,
      },
    };
  });
  const result = await threads.setGoal("thread-5", "Verify the task");
  assert.equal(result.goal, "Verify the task");
  assert.equal(result.status, "active");
  assert.equal(result.continuation_count, 0);
  assert.equal(result.max_continuations, 8);
});

test("goal state preserves Gateway-reported creation and update times", async () => {
  setHttpHandler(() => ({
    goal: {
      objective: "Keep working on the durable goal",
      status: "active",
      created_at: "2026-10-14T10:00:00Z",
      updated_at: "2026-10-15T10:00:00Z",
    },
  }));
  const result = await threads.fetchGoal("thread-time");
  assert.equal(result.created_at, "2026-10-14T10:00:00Z");
  assert.equal(result.updated_at, "2026-10-15T10:00:00Z");
});

test("thread token usage preserves measured values and does not fabricate a context percentage", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/threads/thread-usage/token-usage");
    return { total_input_tokens: 20, total_output_tokens: 8, total_tokens: 28 };
  });
  assert.deepEqual(await threads.fetchTokenUsage("thread-usage"), {
    inputTokens: 20,
    outputTokens: 8,
    totalTokens: 28,
    contextPercent: null,
  });
  setHttpHandler(() => ({
    total_input_tokens: 0,
    total_output_tokens: 0,
    context_usage: { percentage: 0 },
  }));
  assert.deepEqual(await threads.fetchTokenUsage("thread-zero"), {
    inputTokens: 0,
    outputTokens: 0,
    totalTokens: 0,
    contextPercent: 0,
  });
});

test("thread token usage maps the Rust API's tokens_in/tokens_out", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/threads/thread-rust/token-usage");
    return {
      thread_id: "thread-rust",
      runs: 2,
      tokens_in: 20,
      tokens_out: 8,
      cost_micros: 4,
      steps: 3,
    };
  });
  assert.deepEqual(await threads.fetchTokenUsage("thread-rust"), {
    inputTokens: 20,
    outputTokens: 8,
    totalTokens: 28,
    contextPercent: null,
  });
});

test("branchThread copies through the fork route, not /branches", async () => {
  const calls = [];
  setHttpHandler((path, method, payload) => {
    calls.push([path, method, payload]);
    return { thread_id: "new-thread", forked_from: "thread-1", name: null };
  });
  assert.deepEqual(await threads.branchThread("thread-1"), { thread_id: "new-thread" });
  assert.deepEqual(calls, [["/threads/thread-1/fork", "POST", {}]]);

  await threads.branchThread("thread-1", { messageId: "m-9", title: "Alt path" });
  assert.deepEqual(calls[1], [
    "/threads/thread-1/fork",
    "POST",
    { name: "Alt path", at_message_id: "m-9" },
  ]);
});

test("renameThread sends the top-level title the PATCH route reads", async () => {
  let seen = null;
  setHttpHandler((path, method, payload) => {
    seen = [path, method, payload];
    return { id: "thread-1", updated: true };
  });
  await threads.renameThread("thread-1", "New name");
  assert.deepEqual(seen, ["/threads/thread-1", "PATCH", { title: "New name" }]);
});

test("compactThread reads the server's compacted count, not a boolean", async () => {
  setHttpHandler(() => ({
    thread_id: "thread-1",
    compacted: 12,
    summary: "compacted 12 message(s) into a 192 byte summary",
  }));
  const message = await threads.compactThread("thread-1");
  assert.match(message, /summarized 12 older messages/);
  assert.doesNotMatch(message, /0 older/);

  setHttpHandler(() => ({
    thread_id: "thread-1",
    compacted: 0,
    summary: "compacted 0 message(s) into a 0 byte summary",
  }));
  assert.match(await threads.compactThread("thread-1"), /Nothing to compact/);
});

test("missing or malformed token measurements remain unknown rather than measured zero", async () => {
  for (const body of [
    {},
    { total_input_tokens: 20 },
    { total_input_tokens: null, total_output_tokens: 8 },
    { total_input_tokens: -1, total_output_tokens: 8 },
    { total_input_tokens: "20", total_output_tokens: 8 },
    { total_input_tokens: 20, total_output_tokens: 8, total_tokens: Infinity },
  ]) {
    setHttpHandler(() => body);
    assert.equal(await threads.fetchTokenUsage("thread-unknown"), null);
  }
  setHttpHandler(() => ({
    total_input_tokens: 20,
    total_output_tokens: 8,
    context_usage: { percentage: null },
  }));
  assert.equal((await threads.fetchTokenUsage("thread-no-context")).contextPercent, null);
});
