import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

/**
 * `DELETE /api/goals/{goal_id}/tasks/{task_id}` deletes one task row:
 * children are detached, the goal is untouched. The client pins the exact
 * goal-scoped path and refuses to read a refusal as a success:
 *
 *  - both ids are encoded into the path;
 *  - a 204 / empty body is success (the route's normal answer);
 *  - an echoing envelope is tolerated only when it agrees, and
 *  - `deleted: false`, a mismatched id, or an unreadable body is an error.
 */

const stubUrl = controllableHttpStubUrl();
const proactive = await import(moduleUrl("proactive", { stubs: { "./http": stubUrl } }));
const { setHttpHandler } = await import(stubUrl);

function respond(answer) {
  const calls = [];
  setHttpHandler((path, method, payload) => {
    calls.push({ path, method, payload });
    return typeof answer === "function" ? answer(path, method) : answer;
  });
  return calls;
}

test("deleteGoalTask calls the goal-scoped task path with DELETE", async () => {
  const calls = respond(null);
  await proactive.deleteGoalTask("goal 1", "task/2");
  assert.deepEqual(calls, [
    { path: "/goals/goal%201/tasks/task%2F2", method: "DELETE", payload: undefined },
  ]);
});

test("an echoing envelope that agrees is accepted", async () => {
  respond({ deleted: true, goal_id: "g-1", task_id: "t-1" });
  await proactive.deleteGoalTask("g-1", "t-1");
  respond({ data: { deleted: true } });
  await proactive.deleteGoalTask("g-1", "t-1");
});

test("deleted:false is a refusal, not a quiet success", async () => {
  respond({ deleted: false });
  await assert.rejects(proactive.deleteGoalTask("g-1", "t-1"), /not delete/i);
});

test("an echo for a different task or goal is refused", async () => {
  respond({ deleted: true, goal_id: "other-goal", task_id: "t-1" });
  await assert.rejects(proactive.deleteGoalTask("g-1", "t-1"), /different/i);
  respond({ deleted: true, goal_id: "g-1", task_id: "other-task" });
  await assert.rejects(proactive.deleteGoalTask("g-1", "t-1"), /different/i);
});

test("the Board/task view deletes with a confirm and re-reads the plan", () => {
  const view = readFileSync(
    new URL("../../src/components/sections/ProactiveSection.tsx", import.meta.url),
    "utf8",
  );
  assert.match(view, /deleteGoalTask/);
  assert.match(view, /confirmingTask/);
  assert.match(view, /await deleteGoalTask\(goalId, task\.id\)/);
  assert.match(view, /fetchGoalTasks\(goalId\)/);
  // The confirm gate is real UI state, not only a button title.
  assert.match(view, /confirmingTask === task\.id/);
  assert.match(view, /setConfirmingTask\(task\.id\)/);
});
