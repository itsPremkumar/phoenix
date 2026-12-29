import assert from "node:assert/strict";
import test from "node:test";
import { consumeSwarmEvents as consume } from "../support/swarm-events-test-harness.mjs";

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
