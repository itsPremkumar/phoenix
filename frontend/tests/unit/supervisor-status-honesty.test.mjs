// supervisor-status-honesty.test.mjs — an absent supervisor block is "not
// reported", never "disabled".
//
// `GET /api/autonomy/status` in this runtime answers with the Sentinel counts
// only (`sentinel`, `last_run`, `signals_total`, `escalations_total`,
// `escalations_open`). The autonomy loop supervisor and its request-time
// config block belong to a different runtime and are simply not in the
// response. `getSupervisorStatus` used to read the absent objects as
// `supervisor.enabled === true` → false and `config.available === true` →
// false, so the panel said "supervisor disabled" and "config unavailable" as
// if both had been measured. Absence must stay distinguishable from a real
// disabled/unavailable answer.
import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const supervisor = await import(moduleUrl("supervisor", { stubs: { "./http": httpUrl } }));
const { setHttpHandler } = await import(httpUrl);

/** The payload the Rust handler really serves today. */
const rustStatus = {
  sentinel: "idle",
  last_run: null,
  signals_total: 0,
  escalations_total: 0,
  escalations_open: 0,
};

test("a response without supervisor/config is 'not reported', never 'disabled'", async () => {
  setHttpHandler(() => rustStatus);
  const status = await supervisor.getSupervisorStatus();
  assert.equal(status.supervisor_enabled, null, "an absent supervisor block is not a disabled supervisor");
  assert.equal(status.config.reported, false, "an absent config block is not a failed config read");
  assert.equal(status.config.available, false);
  assert.equal(status.config.autonomy_enabled, null);
  assert.equal(status.config.bus_enabled, null);
  assert.deepEqual(status.loops, [], "no loops were reported, so none are invented");
});

test("a reported supervisor and config are read verbatim", async () => {
  setHttpHandler(() => ({
    ...rustStatus,
    supervisor: {
      enabled: true,
      started_at: 1700000000,
      loops: {
        sentinel: {
          description: "the sentinel pass",
          enabled: true,
          runs: 4,
          failures: 1,
          running: false,
          last_run_at: 1700000100,
          last_duration_seconds: 1.5,
          last_summary: "3 signals",
          task_alive: true,
        },
      },
    },
    config: {
      available: true,
      autonomy_enabled: true,
      bus_enabled: false,
      loops: { sentinel: { enabled: true, interval_seconds: 60, jitter_seconds: 5 } },
    },
    notes: ["one note"],
  }));
  const status = await supervisor.getSupervisorStatus();
  assert.equal(status.supervisor_enabled, true);
  assert.equal(status.started_at, 1700000000);
  assert.equal(status.loops.length, 1);
  assert.equal(status.loops[0].loop_id, "sentinel");
  assert.equal(status.loops[0].runs, 4);
  assert.equal(status.loops[0].failures, 1);
  assert.equal(status.loops[0].config_enabled, true);
  assert.equal(status.loops[0].interval_seconds, 60);
  assert.equal(status.config.reported, true);
  assert.equal(status.config.available, true);
  assert.equal(status.config.autonomy_enabled, true);
  assert.equal(status.config.bus_enabled, false);
  assert.deepEqual(status.notes, ["one note"]);
});

test("an unavailable config keeps the server's real error", async () => {
  setHttpHandler(() => ({
    ...rustStatus,
    config: { available: false, error: "OSError: autonomy.toml is corrupt at line 4" },
  }));
  const status = await supervisor.getSupervisorStatus();
  assert.equal(status.config.reported, true);
  assert.equal(status.config.available, false);
  assert.match(status.config.error, /autonomy\.toml is corrupt/);
  assert.equal(status.config.autonomy_enabled, null, "an unavailable config never becomes 'off'");
});

test("a loop that has never run keeps its counters null, not epoch zero", async () => {
  setHttpHandler(() => ({
    ...rustStatus,
    supervisor: {
      enabled: true,
      loops: { sentinel: { enabled: true, runs: 0, failures: 0, last_run_at: 0, last_duration_seconds: 0 } },
    },
  }));
  const [loop] = (await supervisor.getSupervisorStatus()).loops;
  assert.equal(loop.last_run_at, null);
  assert.equal(loop.last_duration_seconds, null);
});
