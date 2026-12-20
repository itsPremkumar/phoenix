// subagents-liveness-mapper.test.mjs - freshness fields on managed-subagent rows.
//
// `subagent_json` (company_workforce.rs) publishes `liveness`
// ("live" | "stale" | "unknown" | "settled") and `heartbeat_age_seconds` beside
// `last_heartbeat_at`, and answers `status: "stalled"` for an active row whose
// heartbeat is missing or older than the liveness window. Both frontend
// mappers must carry those fields instead of dropping them, and a row that
// sent none must stay unknown - never `live`.
import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const subagents = await import(moduleUrl("subagents", { stubs: { "./http": httpUrl } }));
const { setHttpHandler } = await import(httpUrl);

/** One exact `subagent_json` managed row; a test overrides only its field. */
const managedRow = (over = {}) => ({
  id: "msub_alpha",
  subagent_id: "msub_alpha",
  name: "worker-a",
  role: "researcher",
  objective: "Map the pricing pages",
  status: "running",
  parent_agent_id: "run-9",
  contract: {
    objective: "Map the pricing pages",
    role: "researcher",
    instructions: null,
    timeout_seconds: 120,
  },
  bot_name: "scout",
  parent_run_id: "run-9",
  state: "active",
  checkpoint: {},
  result: {},
  last_heartbeat_at: "2026-12-18T00:00:00Z",
  created_at: "2026-12-17T00:00:00Z",
  ...over,
});

test("the catalog row carries the server's liveness, heartbeat age and stalled status", async () => {
  setHttpHandler(() => ({
    data: [
      managedRow({
        status: "stalled",
        liveness: "stale",
        heartbeat_age_seconds: 900,
      }),
    ],
  }));
  const [d] = await subagents.listSubagentCatalog();

  assert.equal(d.liveness, "stale");
  assert.equal(d.heartbeat_age_seconds, 900);
  assert.equal(d.status, "stalled");
  // Carrying the new fields must not drop the ones already mapped.
  assert.equal(d.id, "msub_alpha");
  assert.equal(d.state, "active");
  assert.equal(d.lastHeartbeatAt, "2026-12-18T00:00:00Z");
  assert.equal(d.contract?.timeoutSeconds, 120);
});

test("a catalog row without liveness stays unknown, never live", async () => {
  setHttpHandler(() => ({ data: [managedRow()] }));
  const [d] = await subagents.listSubagentCatalog();

  assert.equal(d.liveness, null, "an absent verdict is not a verdict");
  assert.equal(d.heartbeat_age_seconds, null);
  assert.notEqual(d.liveness, "live", "an unmeasured row must never count as running");
});

test("an unreadable liveness word or age is not coerced into a measurement", async () => {
  setHttpHandler(() => ({
    data: [
      managedRow({
        liveness: "running", // a word this build does not classify
        heartbeat_age_seconds: -5, // a future heartbeat is not an age
      }),
    ],
  }));
  const [d] = await subagents.listSubagentCatalog();

  assert.equal(d.liveness, null);
  assert.equal(d.heartbeat_age_seconds, null);
});

test("the live row carries liveness and heartbeat age beside its existing fields", () => {
  const [row] = subagents.parseLiveSubagents([
    {
      subagent_id: "msub_live",
      name: "worker-a",
      status: "stalled",
      liveness: "stale",
      heartbeat_age_seconds: 900,
      parent_agent_id: "run-9",
      contract: { role: "researcher", objective: "dig" },
    },
  ]);

  assert.equal(row.liveness, "stale");
  assert.equal(row.heartbeat_age_seconds, 900);
  assert.equal(row.status, "stalled");
  // The fields the mapper already owned are still there.
  assert.equal(row.id, "msub_live");
  assert.equal(row.name, "worker-a");
  assert.equal(row.role, "researcher");
  assert.equal(row.objective, "dig");
  assert.equal(row.parent, "run-9");
});

test("a live row without liveness keeps its old shape and stays unknown", () => {
  const [row] = subagents.parseLiveSubagents([{ subagent_id: "sub-1", status: "running" }]);

  // Absent, not a fabricated null or a guessed "live": the section renders
  // this as unknown with its own reason.
  assert.equal("liveness" in row, false);
  assert.equal("heartbeat_age_seconds" in row, false);
  assert.notEqual(row.liveness, "live");
});

test("a zero heartbeat age is a real measurement and is kept", () => {
  const [row] = subagents.parseLiveSubagents([
    { subagent_id: "sub-1", liveness: "live", heartbeat_age_seconds: 0 },
  ]);
  assert.equal(row.heartbeat_age_seconds, 0, "0 seconds old is not 'not reported'");
});
