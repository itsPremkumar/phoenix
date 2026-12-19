// subagent-cancel-verb.test.mjs - stopping a helper uses the route that
// exists: POST /subagents/control/{id}/cancel, never a DELETE of the row.
//
// DELETE /api/subagents/{name} used to answer as if it removed the subagent
// while only setting state=cancelled, and the row stayed listed everywhere.
// The managed-subagent store has no removal operation, so the route is gone;
// this pins the client to the honest verb so a future client cannot reintroduce
// the lie from the UI side.

import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const calls = [];

const httpStub = `
export async function get(path) {
  globalThis.__subagentCalls.push({ method: "GET", path });
  return {};
}
export async function send(path, method, payload) {
  globalThis.__subagentCalls.push({ method, path, payload });
  return {};
}
export function pick(obj, keys, fallback) {
  if (obj && typeof obj === "object") {
    for (const key of keys) if (obj[key] !== undefined && obj[key] !== null) return obj[key];
  }
  return fallback;
}
export function asList(body, keys) {
  if (Array.isArray(body)) return body;
  for (const key of keys) if (body && typeof body === "object" && Array.isArray(body[key])) return body[key];
  return [];
}
`;

const { cancelSubagent } = await import(
  moduleUrl("subagents", { stubs: { "./http": httpStub } })
);

test("stopping a helper posts to the cancel route and never deletes the row", async () => {
  globalThis.__subagentCalls = calls;
  calls.length = 0;

  await cancelSubagent("msub_1", "operator stopped it");

  assert.equal(calls.length, 1, JSON.stringify(calls));
  assert.equal(calls[0].method, "POST");
  assert.equal(calls[0].path, "/subagents/control/msub_1/cancel");
  assert.equal(calls[0].payload.reason, "operator stopped it");
  // No request in this call is a DELETE of /subagents/{name}.
  assert.ok(
    calls.every((call) => call.method !== "DELETE"),
    "the client must not claim a removal the store cannot perform",
  );
});
