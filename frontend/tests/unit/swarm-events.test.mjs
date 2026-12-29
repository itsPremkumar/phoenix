import assert from "node:assert/strict";
import test from "node:test";
import { consumeSwarmEvents as consume } from "../support/swarm-events-test-harness.mjs";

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
