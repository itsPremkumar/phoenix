// skills-proposal-review.test.mjs - the proposal review writes (TRU4-3).
//
// POST /api/skills/proposals/{id}/approve|reject extract `Json<Value>`, so the
// request must carry a JSON body: an absent body is refused before the handler
// runs. `{}` is a body - the handler's fields (`reviewed_by`, `note`) are
// optional and defaulted - and this pins that the client keeps sending one.
import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();
const { setHttpHandler } = await import(stubUrl);
const skills = await import(moduleUrl("skills", { stubs: { "./http": stubUrl } }));

test("approve and reject POST a JSON object body to the proposal routes", async () => {
  const calls = [];
  setHttpHandler((path, method, payload) => {
    calls.push({ path, method, payload });
    return { id: "p1", state: "approved" };
  });
  await skills.approveProposal("p/1");
  await skills.rejectProposal("p 2");
  assert.deepEqual(calls, [
    { path: "/skills/proposals/p%2F1/approve", method: "POST", payload: {} },
    { path: "/skills/proposals/p%202/reject", method: "POST", payload: {} },
  ]);
  for (const call of calls) {
    assert.equal(typeof call.payload, "object", "Json<Value> refuses an absent body; {} is a body");
  }
});
