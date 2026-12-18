// supervisor-status-honesty.test.mjs — map what the autonomy routes really
// send, and never invent a field they do not.
//
// `GET /api/autonomy/status` answers
// `{sentinel, last_run, signals_total, escalations_total, escalations_open}`.
// It carries no supervisor block, no request-time config and no notes; those
// were read from a different runtime and rendered as "supervisor disabled" /
// "config unavailable" as if either had been measured. The report and signal
// routes answer capability-ledger records whose real fields live under
// `body`; reading the flat wrapper left every count blank and every row empty.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const source = readFileSync(new URL("../../src/lib/supervisor.ts", import.meta.url), "utf8");
const httpUrl = controllableHttpStubUrl();
const supervisor = await import(moduleUrl("supervisor", { stubs: { "./http": httpUrl } }));
const { setHttpHandler } = await import(httpUrl);

/** The payload the Rust handler really serves when nothing has run yet. */
const rustStatus = {
  sentinel: "idle",
  last_run: null,
  signals_total: 0,
  escalations_total: 0,
  escalations_open: 0,
};

test("the status route maps the fields it really sends", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/autonomy/status");
    return {
      sentinel: "idle",
      last_run: { id: "report_1", at: "2026-12-18T01:02:03Z", signals: 3 },
      signals_total: 7,
      escalations_total: 2,
      escalations_open: 1,
    };
  });
  const status = await supervisor.getSupervisorStatus();
  assert.equal(status.sentinel, "idle");
  assert.deepEqual(status.last_run, {
    id: "report_1",
    at: "2026-12-18T01:02:03Z",
    signals: 3,
  });
  assert.equal(status.signals_total, 7);
  assert.equal(status.escalations_total, 2);
  assert.equal(status.escalations_open, 1);
});

test("an absent last_run stays 'no pass recorded', never a zero-signal run", async () => {
  setHttpHandler(() => rustStatus);
  const status = await supervisor.getSupervisorStatus();
  assert.equal(status.last_run, null);
  assert.equal(status.signals_total, 0, "a reported zero is still a measurement");
});

test("absent counters are null, not zero", async () => {
  setHttpHandler(() => ({}));
  const status = await supervisor.getSupervisorStatus();
  assert.equal(status.sentinel, null);
  assert.equal(status.signals_total, null);
  assert.equal(status.escalations_total, null);
  assert.equal(status.escalations_open, null);
});

const reportRecord = {
  id: "report_1",
  collection: "sentinel_report",
  state: "completed",
  version: 1,
  body: {
    signals: 2,
    escalations: 1,
    by_kind: { record_failed: 2 },
    signal_ids: ["signal_1", "signal_2"],
    escalation_ids: ["escalation_1"],
    checked: { scheduled_jobs: true, peer_repository: false },
    finished_at: "2026-12-18T02:00:00Z",
  },
  created_at: "2026-12-18T01:59:00Z",
  updated_at: "2026-12-18T02:00:00Z",
};

test("a report record is read from its body, not its flat wrapper", async () => {
  setHttpHandler(() => ({ reports: [reportRecord], count: 1 }));
  const result = await supervisor.getSentinelReports();
  assert.equal(result.count, 1);
  const [entry] = result.reports;
  assert.equal(entry.id, "report_1");
  assert.equal(entry.state, "completed");
  assert.equal(entry.signals, 2);
  assert.equal(entry.escalations, 1);
  assert.deepEqual(entry.by_kind, { record_failed: 2 });
  assert.deepEqual(entry.signal_ids, ["signal_1", "signal_2"]);
  assert.deepEqual(entry.checked, { scheduled_jobs: true, peer_repository: false });
  assert.equal(entry.finished_at, "2026-12-18T02:00:00Z");
  assert.equal(entry.recorded_at, "2026-12-18T02:00:00Z");
});

test("a signal record is read from its body: kind, severity, subject, detail, report, at", async () => {
  setHttpHandler(() => ({
    signals: [
      {
        id: "signal_1",
        collection: "sentinel_signal",
        state: "open",
        version: 0,
        body: {
          kind: "record_failed",
          severity: "high",
          subject: "harness_run_control/x",
          detail: "state is failed",
          report_id: "report_1",
          at: "2026-12-18T02:00:00Z",
        },
        created_at: "2026-12-18T02:00:00Z",
        updated_at: "2026-12-18T02:00:00Z",
      },
    ],
    count: 1,
  }));
  const result = await supervisor.getSentinelSignals();
  assert.equal(result.count, 1);
  const [signal] = result.signals;
  assert.equal(signal.kind, "record_failed");
  assert.equal(signal.severity, "high");
  assert.equal(signal.subject, "harness_run_control/x");
  assert.equal(signal.detail, "state is failed");
  assert.equal(signal.report_id, "report_1");
  assert.equal(signal.at, "2026-12-18T02:00:00Z");
});

test("the run pass is described as observe-only: the server refuses a repair", () => {
  // POST /sentinel/run refuses auto_heal=true with 422 ("observe-only; no
  // repair, verification or revert"). The client docs must not call it a
  // repair pass.
  assert.doesNotMatch(source, /requested repair pass/);
  assert.match(source, /refuse[sd]?/);
  assert.match(source, /observe-only/);
});

test("a run pass returns the report record it really created", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/autonomy/sentinel/run");
    assert.equal(method, "POST");
    return reportRecord;
  });
  const report = await supervisor.runSentinelPass(false);
  assert.equal(report.id, "report_1");
  assert.equal(report.signals, 2);
  assert.equal(report.escalations, 1);
});
