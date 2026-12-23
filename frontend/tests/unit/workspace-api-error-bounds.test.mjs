import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { createWorkspaceApi } = await import(moduleUrl("workspace-api"));

test("workspace API cancels oversized error responses at the shared byte cap", async () => {
  let cancelled = false;
  const body = new ReadableStream({
    pull(controller) {
      controller.enqueue(new Uint8Array(16 * 1024).fill(120));
    },
    cancel() {
      cancelled = true;
    },
  });
  const client = createWorkspaceApi({
    fetchImpl: async () => new Response(body, { status: 502 }),
  });

  await assert.rejects(client.listCompanies(), /Workspace request failed \(HTTP 502\)/);
  assert.equal(cancelled, true, "the unread error stream is cancelled at the shared cap");
});

test("workspace API preserves a short structured server error", async () => {
  const client = createWorkspaceApi({
    fetchImpl: async () => Response.json({ error: "company is already archived" }, { status: 409 }),
  });

  await assert.rejects(client.listCompanies(), /company is already archived/);
});
