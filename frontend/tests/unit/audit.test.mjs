import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

/**
 * Regression coverage for the audit-trail client.
 *
 * The trail is append-only and already populated, so the risk is not writes:
 * it is a UI that quietly misreports what the server stored. These tests pin
 * the honesty contract used by the AuditLogPanel:
 *
 *   - optional wire fields stay `null` (never `""`), so an absent run id is
 *     not rendered as an empty value that looks measured;
 *   - a response without `data` is an error, not an empty trail;
 *   - unknown outcomes fall back to a neutral tone, while known failures are
 *     red/amber rather than gray;
 *   - the cursor query is spelled exactly as the server parses it
 *     (`after`, `limit`, `kind`, `recent`).
 */

const compiled = ts.transpileModule(readFileSync(new URL("../../src/lib/audit.ts", import.meta.url), "utf8"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;

function load(dependencies = {}) {
  const exports = {};
  new Function("exports", "require", "module", compiled)(
    exports,
    (dependency) => {
      assert.ok(Object.hasOwn(dependencies, dependency), `Unexpected dependency: ${dependency}`);
      return dependencies[dependency];
    },
    { exports },
  );
  return exports;
}

const calls = [];
const audit = load({
  "./http": {
    get: async (path) => {
      calls.push(path);
      return { data: [], cursor: 0, latest: 0, schema_version: 1 };
    },
  },
});

const ROW = {
  seq: 42,
  id: "aud_1",
  at: "2026-12-06T01:02:03Z",
  kind: "tool_action",
  outcome: "failed",
  action: "tool.action.finished",
  actor: "agent",
  actor_id: "coder",
  agent_id: "coder",
  session_id: "sess-1",
  run_id: null,
  tool_name: "shell",
  tool_call_id: "call-1",
  summary: "shell exited 1",
  source_id: "tool_ledger",
  source_sequence: 7,
  detail: '{"api_key":"[REDACTED]"}',
};

test("normalizeAuditEvent maps the wire shape and keeps absent optionals null", () => {
  const event = audit.normalizeAuditEvent(ROW);
  assert.equal(event.seq, 42);
  assert.equal(event.actorId, "coder");
  assert.equal(event.toolName, "shell");
  assert.equal(event.runId, null);
  assert.equal(event.detail, '{"api_key":"[REDACTED]"}');
});

test("normalizeAuditEvent never invents values for a sparse row", () => {
  const event = audit.normalizeAuditEvent({ id: "aud_2" });
  assert.equal(event.kind, "unknown");
  assert.equal(event.outcome, "unknown");
  assert.equal(event.agentId, null);
  assert.equal(event.summary, "");
  assert.equal(event.seq, 0);
});

test("normalizeAuditPage rejects a payload with no data list", () => {
  assert.throws(() => audit.normalizeAuditPage({ cursor: 1 }), /missing its data list/);
});

test("normalizeAuditPage keeps the server cursor and latest", () => {
  const page = audit.normalizeAuditPage({ data: [ROW], cursor: 42, latest: 185, schema_version: 1 });
  assert.equal(page.events.length, 1);
  assert.equal(page.events[0].id, "aud_1");
  assert.equal(page.cursor, 42);
  assert.equal(page.latest, 185);
  assert.equal(page.schemaVersion, 1);
});

test("auditOutcomeTone fails closed to gray for unknown outcomes", () => {
  assert.equal(audit.auditOutcomeTone("succeeded"), "green");
  assert.equal(audit.auditOutcomeTone("failed"), "red");
  assert.equal(audit.auditOutcomeTone("timed_out"), "red");
  assert.equal(audit.auditOutcomeTone("cancelled"), "amber");
  assert.equal(audit.auditOutcomeTone("something_new"), "gray");
});

test("auditKindLabel shows unknown kinds verbatim", () => {
  assert.equal(audit.auditKindLabel("tool_action"), "Tool action");
  assert.equal(audit.auditKindLabel("brand_new_kind"), "brand_new_kind");
});

test("fetchAuditEvents spells the cursor query the server parses", async () => {
  calls.length = 0;
  await audit.fetchAuditEvents({ after: 10, limit: 100, kind: "tool_action", recent: true });
  assert.deepEqual(calls, ["/audit?after=10&limit=100&kind=tool_action&recent=true"]);
});

test("fetchAuditEvents omits empty filters", async () => {
  calls.length = 0;
  await audit.fetchAuditEvents({ limit: 25 });
  assert.deepEqual(calls, ["/audit?limit=25"]);
});

test("fetchAuditEvent addresses one event by encoded id", async () => {
  calls.length = 0;
  await audit.fetchAuditEvent("aud/1");
  assert.deepEqual(calls, ["/audit/aud%2F1"]);
});
