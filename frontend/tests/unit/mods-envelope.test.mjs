// mods-envelope.test.mjs — the mods reads must unwrap the `data` envelope the
// router actually sends.
//
// `GET /api/mods` answers `{data: {chain, holds, audit}}`, and
// `GET /api/mods/audit` / `GET /api/mods/holds` answer `{data: [...]}`
// (phoenix-api-execution/src/execution/mods.rs). The mappers only read the
// unwrapped keys, so a readable empty chain rendered as "the read returned no
// chain" and the audit/holds panels as "not reported" — an absent verdict
// where the server had in fact answered. The mappers must accept both the
// enveloped and the flat shape.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const mods = await import(
  moduleUrl("mods", {
    stubs: {
      "./api-envelope": moduleUrl("api-envelope"),
      "./time": moduleUrl("time"),
    },
  })
);

test("mapFleet unwraps the router's data envelope", () => {
  assert.deepEqual(mods.mapFleet({ data: { chain: [], holds: [], audit: [] } }), {
    total: null,
    chain: [],
    mods: null,
  });
});

test("mapFleet still reads a flat envelope", () => {
  assert.deepEqual(mods.mapFleet({ chain: [], mods: [], total: 0 }), {
    total: 0,
    chain: [],
    mods: [],
  });
});

test("mapFleet keeps an absent chain as null, not []", () => {
  assert.deepEqual(mods.mapFleet({}), { total: null, chain: null, mods: null });
});

test("mapHoldList unwraps data rows", () => {
  const hold = {
    hold_id: "h1",
    idempotency_key: "k1",
    tool_name: "fs_write",
    risk_level: "high",
    reason: "write",
    run_id: "r1",
    tool_call_id: "t1",
    created_at: 1,
    decision: "held",
  };
  const mapped = mods.mapHoldList({ data: [hold] });
  assert.equal(mapped.holds?.length, 1);
  assert.equal(mapped.holds?.[0].hold_id, "h1");
});

test("mapAuditPage unwraps data rows", () => {
  const page = mods.mapAuditPage({
    data: [{ event_id: "e1", event: "tool.call", decision: "allow", created_at: 1 }],
  });
  assert.equal(page.entries?.length, 1);
  assert.equal(page.entries?.[0].event_id, "e1");
});

test("mapAuditPage keeps an empty data array as an empty list, not absent", () => {
  assert.deepEqual(mods.mapAuditPage({ data: [] }).entries, []);
});
