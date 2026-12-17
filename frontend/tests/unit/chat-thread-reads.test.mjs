// chat-thread-reads.test.mjs - the shared per-thread read coordinator.
//
// THE DEFECT reproduced here at the logic level: opening a deep link to a
// thread the server no longer has fanned out one request per consumer and per
// effect instance. React StrictMode mounts each effect twice in development,
// so one stale id produced seven gateway 404s (history 2x, goal 2x, runs 2x,
// batches 1x) and two "Failed to fetch thread history" console errors before
// the first 404 handler could clear the selection.
//
// The coordinator is the fix: concurrent readers of the same (operation,
// thread) share one request, and a thread the server confirmed missing is
// remembered so later consumers do not ask again.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { createThreadReads, ThreadGoneError, httpStatusOf, isUnusableThreadStatus } =
  await import(moduleUrl("thread-reads"));

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

test("two effect instances share one history read instead of fanning out twice", async () => {
  const reads = createThreadReads();
  const request = deferred();
  let calls = 0;
  const task = () => {
    calls += 1;
    return request.promise;
  };

  const first = reads.read("history", "thr_dead", task);
  const second = reads.read("history", "thr_dead", task);

  assert.equal(
    calls,
    1,
    "the second consumer must join the first request, not issue another",
  );
  assert.equal(first, second, "both consumers await the same promise");

  request.resolve({ ok: false, status: 404 });
  assert.deepEqual(await first, { ok: false, status: 404 });
  assert.deepEqual(await second, { ok: false, status: 404 });
});

test("a reload with a newer generation supersedes an in-flight read", async () => {
  const reads = createThreadReads();
  const older = deferred();
  const reloaded = deferred();
  let calls = 0;
  const olderTask = () => {
    calls += 1;
    return older.promise;
  };
  const reloadTask = () => {
    calls += 1;
    return reloaded.promise;
  };

  const first = reads.read("history", "thr_1", olderTask);
  const duplicate = reads.read("history", "thr_1", olderTask);
  assert.equal(calls, 1, "same-generation callers still share one request");
  assert.equal(duplicate, first);

  const reload = reads.read("history", "thr_1", reloadTask, 1);
  assert.equal(calls, 2, "the reload must not join the older read");
  assert.notEqual(reload, first, "the reload gets its own answer");

  older.resolve("stale history");
  assert.equal(await first, "stale history", "the old caller still settles");
  const marker = Symbol("pending");
  assert.equal(
    await Promise.race([reload, Promise.resolve(marker)]),
    marker,
    "the reload must not settle with the older response",
  );
  reloaded.resolve("fresh history");
  assert.equal(await reload, "fresh history");
});

test("an older generation joins the newer in-flight read", async () => {
  const reads = createThreadReads();
  const request = deferred();
  let calls = 0;
  const task = () => {
    calls += 1;
    return request.promise;
  };

  const newer = reads.read("history", "thr_1", task, 2);
  const older = reads.read("history", "thr_1", task, 1);
  assert.equal(calls, 1, "the newer read already satisfies the older one");
  assert.equal(older, newer, "no second request for an older generation");

  request.resolve("ok");
  assert.equal(await newer, "ok");
});

test("a confirmed-missing thread is not read again by any consumer", async () => {
  const reads = createThreadReads();
  reads.markGone("thr_dead");
  assert.equal(reads.isGone("thr_dead"), true);

  let calls = 0;
  const task = async () => {
    calls += 1;
    return "should not run";
  };

  await assert.rejects(reads.read("history", "thr_dead", task), ThreadGoneError);
  await assert.rejects(reads.read("goal", "thr_dead", task), ThreadGoneError);
  await assert.rejects(reads.read("runs", "thr_dead", task), ThreadGoneError);
  assert.equal(
    calls,
    0,
    "no consumer may touch the network for a thread the server said is gone",
  );
});

test("a stale deep link fans out one request per endpoint, then stops on 404", async () => {
  // What two StrictMode instances of each consumer ask for in the same tick:
  // history (loadMessages), goal (loadGoal) and runs (the run watcher). The
  // defect issued each of these twice; the coordinator must issue each once.
  const reads = createThreadReads();
  const server = { history: 0, goal: 0, runs: 0 };
  const dead = async (endpoint) => {
    server[endpoint] += 1;
    if (endpoint === "history") return { ok: false, status: 404 };
    const error = new Error(`HTTP 404 for ${endpoint}`);
    error.status = 404;
    throw error;
  };

  const pending = [
    reads.read("history", "thr_dead", () => dead("history")),
    reads.read("history", "thr_dead", () => dead("history")),
    reads.read("goal", "thr_dead", () => dead("goal")),
    reads.read("goal", "thr_dead", () => dead("goal")),
    reads.read("runs", "thr_dead", () => dead("runs")),
    reads.read("runs", "thr_dead", () => dead("runs")),
  ];
  const results = await Promise.allSettled(pending);
  assert.deepEqual(server, { history: 1, goal: 1, runs: 1 }, "one 404 per endpoint");
  assert.equal(results[0].value.status, 404, "history keeps the 404 verdict for recovery");
  assert.equal(results[1].value.status, 404);

  // The verdict stops every later consumer, including the run watcher's retry.
  reads.markGone("thr_dead");
  await assert.rejects(reads.read("runs", "thr_dead", () => dead("runs")), ThreadGoneError);
  assert.deepEqual(server, { history: 1, goal: 1, runs: 1 }, "no retry loop");
});

test("a 400 on the history read recovers once, not once per effect instance", async () => {
  const reads = createThreadReads();
  let recoveries = 0;
  // The component's recovery path: claim the single recovery before clearing.
  const recover = () => {
    if (reads.claimRecovery("thr_bad")) recoveries += 1;
  };

  const history = await reads.read("history", "thr_bad", async () => ({
    ok: false,
    status: 400,
  }));
  assert.equal(history.ok, false);
  if (isUnusableThreadStatus(history.status)) {
    reads.markGone("thr_bad");
    // Both StrictMode instances observe the same verdict.
    recover();
    recover();
  }

  assert.equal(recoveries, 1, "the UI must clear and flash once");
  assert.equal(reads.isGone("thr_bad"), true);
  await assert.rejects(
    reads.read("goal", "thr_bad", async () => "no"),
    ThreadGoneError,
  );
});

test("a 400 on the runs read stops the poll instead of retrying", async () => {
  // The run watcher's shape: check the verdict, read once, and on a verdict
  // remember it and return WITHOUT scheduling the retry timer.
  const reads = createThreadReads();
  let requests = 0;
  let retries = 0;
  const poll = async () => {
    if (reads.isGone("thr_bad")) return;
    try {
      await reads.read("runs", "thr_bad", async () => {
        requests += 1;
        const error = new Error("invalid thread id");
        error.status = 400;
        throw error;
      });
    } catch (error) {
      if (isUnusableThreadStatus(httpStatusOf(error))) {
        reads.markGone("thr_bad");
        return;
      }
      retries += 1;
    }
  };

  await poll();
  await poll(); // the retry tick that must not issue anything
  assert.equal(requests, 1);
  assert.equal(retries, 0, "a 400 must not enter the retry loop");
  assert.equal(reads.isGone("thr_bad"), true);
});

test("the verdict is scoped to one thread: a live thread still reads", async () => {
  const reads = createThreadReads();
  reads.markGone("thr_dead");
  assert.equal(
    await reads.read("history", "thr_live", async () => "ok"),
    "ok",
  );
});

test("one thread's history and goal reads are not mistaken for the same request", async () => {
  const reads = createThreadReads();
  const history = deferred();
  const goal = deferred();

  const historyRead = reads.read("history", "thr_1", () => history.promise);
  const goalRead = reads.read("goal", "thr_1", () => goal.promise);
  assert.notEqual(historyRead, goalRead, "different endpoints are different reads");

  history.resolve("h");
  goal.resolve("g");
  assert.equal(await historyRead, "h");
  assert.equal(await goalRead, "g");
});

test("a transport failure is not a liveness verdict: the next read tries again", async () => {
  const reads = createThreadReads();
  let calls = 0;
  await assert.rejects(
    reads.read("history", "thr_1", async () => {
      calls += 1;
      throw new Error("network down");
    }),
  );
  assert.equal(reads.isGone("thr_1"), false);
  assert.equal(
    await reads.read("history", "thr_1", async () => {
      calls += 1;
      return "ok";
    }),
    "ok",
  );
  assert.equal(calls, 2, "a failed read must not be remembered as a verdict");
});

test("a successful read is shared only while in flight, never cached", async () => {
  const reads = createThreadReads();
  let calls = 0;
  const task = async () => {
    calls += 1;
    return calls;
  };
  assert.equal(await reads.read("history", "thr_1", task), 1);
  assert.equal(
    await reads.read("history", "thr_1", task),
    2,
    "a later re-read must see fresh server history",
  );
});

test("forget re-arms a thread after an explicit navigation", async () => {
  const reads = createThreadReads();
  reads.markGone("thr_1");
  assert.equal(reads.claimRecovery("thr_1"), true);
  assert.equal(reads.claimRecovery("thr_1"), false, "recovery is claimed once");
  reads.forget("thr_1");
  assert.equal(reads.isGone("thr_1"), false);
  assert.equal(
    reads.claimRecovery("thr_1"),
    true,
    "an explicit navigation may recover again",
  );
  assert.equal(
    await reads.read("history", "thr_1", async () => "back"),
    "back",
  );
});

test("only a real HTTP status is treated as one", () => {
  assert.equal(httpStatusOf({ status: 404 }), 404);
  assert.equal(httpStatusOf(new Error("boom")), null);
  assert.equal(httpStatusOf(null), null);
  assert.equal(httpStatusOf({ status: "404" }), null);
});

test("only 400 and 404 are verdicts about the id; auth failures and outages stay transient", () => {
  assert.equal(isUnusableThreadStatus(400), true, "a malformed id is not usable");
  assert.equal(isUnusableThreadStatus(404), true, "a missing thread is not usable");
  for (const transient of [401, 403, 408, 429, 500, 502, 503, null, undefined]) {
    assert.equal(
      isUnusableThreadStatus(transient),
      false,
      `${transient} describes the session or the server, not the id, so it must stay retryable`,
    );
  }
});

test("ChatView routes its per-thread reads through the coordinator", () => {
  // The logic tests above can pass while the component never uses the gate, so
  // the wiring itself is pinned: every read that fans out on the open thread
  // must go through `threadReads.read(operation, threadId, ...)`.
  const source = readFileSync(
    new URL("../../src/components/ChatView.tsx", import.meta.url),
    "utf8",
  );
  const helper = readFileSync(
    new URL("../../src/lib/thread-reads.ts", import.meta.url),
    "utf8",
  );
  assert.match(source, /from "@\/lib\/thread-reads"/);
  assert.match(source, /createThreadReads/);
  assert.match(source, /threadReads\.read\(\s*"history"/);
  assert.match(helper, /export function createThreadReads/);
  for (const operation of ["history", "goal", "runs", "usage"]) {
    assert.match(
      source,
      new RegExp(`threadReads\\.read\\(\\s*"${operation}"`),
      `${operation} reads must be single-flight on the open thread`,
    );
  }
  assert.match(
    source,
    /threadReads\.read\(\s*"history",\s*threadId,\s*\(\) => fetchThreadHistoryResult\(threadId\),\s*historyReloadToken,\s*\)/,
    "the history read carries the reload generation so a reload supersedes an older in-flight read",
  );
  // Both verdict sources must accept 400 as well as 404, and the recovery must
  // be claimed once through the coordinator.
  assert.match(
    source,
    /isUnusableThreadStatus\(history\.status\)/,
    "the history verdict must cover 400 and 404",
  );
  assert.match(
    source,
    /isUnusableThreadStatus\(httpStatusOf\(error\)\)/,
    "the run watcher must stop on 400 and 404",
  );
  assert.match(
    source,
    /threadReads\.claimRecovery\(/,
    "the recovery must be claimed once, not per effect instance",
  );
});
