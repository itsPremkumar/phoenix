import assert from "node:assert/strict";
import test from "node:test";
import { createOversizedErrorResponse } from "../support/http-answer-harness.mjs";
import { moduleUrl } from "../support/test-modules.mjs";

const { createWorkspaceApi } = await import(moduleUrl("workspace-api"));

test("workspace API cancels oversized error responses at the shared byte cap", async () => {
  const oversized = createOversizedErrorResponse(502);
  const client = createWorkspaceApi({
    fetchImpl: async () => oversized.response,
  });

  await assert.rejects(client.listCompanies(), /Workspace request failed \(HTTP 502\)/);
  assert.equal(
    oversized.wasCancelled(),
    true,
    "the unread error stream is cancelled at the shared cap",
  );
});

test("workspace API preserves a short structured server error", async () => {
  const client = createWorkspaceApi({
    fetchImpl: async () => Response.json({ error: "company is already archived" }, { status: 409 }),
  });

  await assert.rejects(client.listCompanies(), /company is already archived/);
});
