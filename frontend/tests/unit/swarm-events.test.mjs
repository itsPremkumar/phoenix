// swarm-events.test.mjs — the swarm SSE client's failure and resume behavior.
//
// Two claims are pinned here:
// 1. The server's `error` frame is a failure, not a change notification: it
//    must reach `onError` with the server's message instead of being folded
//    into another refresh.
// 2. A resubscription resumes from the last event id (`Last-Event-ID`), and a
//    terminal `end` frame clears it so a finished swarm starts fresh.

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
  let error = null;
  let settle;
  const stopped = new Promise((resolve) => {
    settle = resolve;
  });
  globalThis.__swarmApiCalls = calls;
  globalThis.__swarmNextResponse = () => streamResponse(frames);
  subscribeSwarmEvents(swarmId, {
    onEvent: () => seen.push("event"),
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
  return { calls, seen, error };
}

test("the server error frame is surfaced through onError, not folded into a refresh", async () => {
  const { seen, error } = await consume("swm_error", [
    "id: swm_error:1\nevent: swarm.started\ndata: {}\n\n",
    'event: error\ndata: {"message":"the swarm journal is unreadable"}\n\n',
  ]);
  assert.deepEqual(seen, ["event", "error"]);
  assert.equal(error, "the swarm journal is unreadable");
});

test("CRLF frames split across network chunks still notify and end", async () => {
  const result = await consume("swm_crlf", [
    "id: swm_crlf:1\r",
    "\nevent: swarm.started\r\n",
    "data: {}\r\r",
    "\nevent: end\r\ndata: {}\r\n\r\n",
  ]);
  assert.deepEqual(result.seen, ["event", "end"]);
  assert.equal(result.calls[0].init?.headers?.["Last-Event-ID"], undefined);
});

test("an oversized unterminated event fails instead of growing the stream buffer", async () => {
  const { seen, error } = await consume("swm_oversized", [`data: ${"x".repeat(1_100_000)}`]);
  assert.deepEqual(seen, ["error"]);
  assert.match(error, /swarm event frame exceeds the 1 MiB limit/);
});

test("a reconnect sends Last-Event-ID and a terminal end clears it", async () => {
  const swarmId = "swm_resume";
  const first = await consume(swarmId, [
    `id: ${swarmId}:4\nevent: swarm.state_changed\ndata: {}\n\n`,
  ]);
  // Clean EOF (window closed) still ends the observation; the cursor remains.
  assert.deepEqual(first.seen, ["event", "end"]);
  assert.equal(first.calls[0].init?.headers?.["Last-Event-ID"], undefined);

  const second = await consume(swarmId, [
    `id: ${swarmId}:5\nevent: swarm.settled\ndata: {}\n\n`,
    `event: end\ndata: {"status":"completed"}\n\n`,
  ]);
  assert.equal(second.calls[0].init?.headers?.["Last-Event-ID"], `${swarmId}:4`);
  assert.deepEqual(second.seen, ["event", "end"]);

  // The terminal frame cleared the cursor: a new subscription starts fresh.
  const third = await consume(swarmId, ["event: end\ndata: {}\n\n"]);
  assert.equal(third.calls[0].init?.headers?.["Last-Event-ID"], undefined);
});

test("an error frame keeps the cursor for the next attempt", async () => {
  const swarmId = "swm_error_resume";
  await consume(swarmId, [
    `id: ${swarmId}:9\nevent: task.failed\ndata: {}\n\n`,
    'event: error\ndata: {"message":"transient read failure"}\n\n',
  ]);
  const resumed = await consume(swarmId, ["event: end\ndata: {}\n\n"]);
  assert.equal(resumed.calls[0].init?.headers?.["Last-Event-ID"], `${swarmId}:9`);
});
