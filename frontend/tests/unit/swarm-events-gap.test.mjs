// swarm-events-gap.test.mjs - labelled holes and failures in the swarm stream.
//
// Two claims are pinned here:
// 1. The server's `gap` frame is a labelled hole, not an anonymous event: the
//    caller receives the server's skipped count (and the handle keeps it),
//    while the frame still counts as a change notification. A gap never moves
//    the resume cursor.
// 2. The server's `error` frame is a failure, not a refresh: it reaches
//    `onError` with the server's message and stops the stream.

import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const apiClientStub = `
export async function apiFetch(url, init) {
  globalThis.__swarmApiCalls.push({ url, init });
  return globalThis.__swarmNextResponse();
}`;

const httpStub = `
export function errMsg(err) { return err instanceof Error ? err.message : String(err); }`;

const { subscribeSwarmEvents } = await import(
  moduleUrl("swarm-events", { stubs: { "./api-client": apiClientStub, "./http": httpStub } })
);

function streamResponse(frames) {
  const encoder = new TextEncoder();
  const body = new ReadableStream({
    start(controller) {
      for (const frame of frames) controller.enqueue(encoder.encode(frame));
      controller.close();
    },
  });
  return new Response(body, { status: 200 });
}

/** Subscribe once, feeding one batch of frames, and settle when it stops. */
async function consume(swarmId, frames) {
  const calls = [];
  const seen = [];
  let gap = null;
  let error = null;
  let settle;
  const stopped = new Promise((resolve) => {
    settle = resolve;
  });
  globalThis.__swarmApiCalls = calls;
  globalThis.__swarmNextResponse = () => streamResponse(frames);
  const handle = subscribeSwarmEvents(swarmId, {
    onEvent: () => seen.push("event"),
    onGap: (notice) => {
      gap = notice;
      seen.push("gap");
    },
    onEnd: () => {
      seen.push("end");
      settle();
    },
    onError: (reason) => {
      error = reason;
      seen.push("error");
      settle();
    },
  });
  await stopped;
  return { calls, seen, gap, error, handle };
}

test("a gap frame surfaces the server's skipped count and does not move the cursor", async () => {
  const swarmId = "swm_gap";
  const first = await consume(swarmId, [
    `id: ${swarmId}:4\nevent: swarm.started\ndata: {}\n\n`,
    'event: gap\ndata: {"resumed_after":4,"oldest_replayed":12,"skipped":7}\n\n',
  ]);
  // The hole is a notice AND a change, never a silent refresh.
  assert.deepEqual(first.seen, ["event", "gap", "event", "end"]);
  assert.deepEqual(first.gap, {
    skipped: 7,
    resumedAfter: 4,
    oldestReplayed: 12,
  });
  // The returned state carries the same notice.
  assert.deepEqual(first.handle.lastGap(), first.gap);

  // A gap frame has no id: a reconnect still resumes from the last real event.
  const second = await consume(swarmId, ["event: end\ndata: {}\n\n"]);
  assert.equal(second.calls[0].init?.headers?.["Last-Event-ID"], `${swarmId}:4`);
});

test("an unreadable gap payload is reported as unknown, never as zero skipped", async () => {
  const { gap, seen } = await consume("swm_gap_bad", ["event: gap\ndata: not-json\n\n"]);
  assert.deepEqual(seen, ["gap", "event", "end"]);
  assert.deepEqual(gap, {
    skipped: null,
    resumedAfter: null,
    oldestReplayed: null,
  });
});

test("an error frame is surfaced through onError and never folded into a refresh", async () => {
  const { seen, error, gap, handle } = await consume("swm_error", [
    "id: swm_error:8\nevent: task.failed\ndata: {}\n\n",
    'event: error\ndata: {"message":"the swarm journal is unreadable"}\n\n',
  ]);
  assert.deepEqual(seen, ["event", "error"]);
  assert.equal(error, "the swarm journal is unreadable");
  assert.equal(gap, null);
  assert.equal(handle.lastGap(), null);
});
