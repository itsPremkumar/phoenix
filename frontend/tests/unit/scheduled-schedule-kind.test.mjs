// scheduled-schedule-kind.test.mjs — the schedule line must describe the
// schedule the Gateway actually stores.
//
// `GET /api/scheduled-tasks` answers each row with `schedule_kind` ("cron" |
// "every" | "once"), `schedule_cron`, `schedule_interval_seconds` and the
// display string `schedule`; it does NOT send `schedule_type` or
// `schedule_spec`. `toTask` only read the latter two, so every task fell
// through `describeSchedule` to the word "manual" — a cron job every morning
// rendered as a manual one. The mapper must read the fields the route sends,
// and keep the old `schedule_type`/`schedule_spec` spellings working for
// callers that still post them.
import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();
const scheduled = await import(moduleUrl("scheduled", { stubs: { "./http": stubUrl } }));
const { setHttpHandler } = await import(stubUrl);

const cronTask = {
  id: "job_cron",
  name: "Nightly audit",
  prompt: "/audit",
  schedule: "0 4 * * 0",
  schedule_kind: "cron",
  schedule_interval_seconds: null,
  schedule_instant: null,
  schedule_cron: "0 4 * * 0",
  next_run_at: "2026-12-07T04:00:00Z",
  last_status: "succeeded",
  state: "active",
};

const intervalTask = {
  id: "job_every",
  name: "Heartbeat",
  prompt: "/heartbeat",
  schedule: "every 90s",
  schedule_kind: "every",
  schedule_interval_seconds: 90,
  schedule_cron: null,
  state: "active",
};

const seededTask = {
  id: "job_seeded",
  name: "Seeded scheduled 1",
  prompt: "Seeded prompt 1",
  schedule: "0 1 * * *",
  schedule_kind: "cron",
  // Legacy rows store the parsed cron object here, not an expression.
  schedule_cron: '{"minutes":[0],"hours":[1]}',
  state: "paused",
};

test("a cron row describes its cron expression, never 'manual'", async () => {
  setHttpHandler(() => ({ tasks: [cronTask], count: 1 }));
  const [task] = await scheduled.listScheduledTasks();
  assert.equal(task.schedule_type, "cron");
  assert.equal(scheduled.describeSchedule(task), "Cron: 0 4 * * 0");
});

test("an interval row describes its interval", async () => {
  setHttpHandler(() => ({ tasks: [intervalTask], count: 1 }));
  const [task] = await scheduled.listScheduledTasks();
  assert.equal(scheduled.describeSchedule(task), "Every 90s");
});

test("a legacy row with an object schedule_cron falls back to the display schedule", async () => {
  setHttpHandler(() => ({ tasks: [seededTask], count: 1 }));
  const [task] = await scheduled.listScheduledTasks();
  assert.equal(scheduled.describeSchedule(task), "Cron: 0 1 * * *");
});

test("an explicit schedule_type/schedule_spec still wins", async () => {
  setHttpHandler(() => ({
    tasks: [
      {
        id: "job_old",
        title: "Old",
        schedule_type: "cron",
        schedule_spec: { cron: "*/5 * * * *" },
      },
    ],
  }));
  const [task] = await scheduled.listScheduledTasks();
  assert.equal(scheduled.describeSchedule(task), "Cron: */5 * * * *");
});
