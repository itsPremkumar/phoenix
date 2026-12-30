import assert from "node:assert/strict";
import test from "node:test";
import { createOversizedErrorResponse } from "../support/http-answer-harness.mjs";
import { moduleUrl } from "../support/test-modules.mjs";

const { getCapabilities, MultimodalError } = await import(moduleUrl("multimodal"));

test("multimodal cancels oversized error responses at the shared byte cap", async () => {
  const originalFetch = globalThis.fetch;
  const oversized = createOversizedErrorResponse(503, "Unavailable");
  globalThis.fetch = async () => oversized.response;

  try {
    await assert.rejects(getCapabilities(), (error) => {
      assert.ok(error instanceof MultimodalError);
      assert.equal(error.status, 503);
      assert.equal(error.message, "HTTP 503 Unavailable");
      return true;
    });
    assert.equal(
      oversized.wasCancelled(),
      true,
      "the unread error stream is cancelled at the shared cap",
    );
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("multimodal preserves structured provider attempts for short error responses", async () => {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async () =>
    Response.json(
      {
        detail: {
          capability: "tts",
          message: "All speech providers failed",
          error: "provider_failure",
          attempts: [{ tier: "T1", engine: "local", error: "model missing" }],
        },
      },
      { status: 503 },
    );

  try {
    await assert.rejects(getCapabilities(), (error) => {
      assert.ok(error instanceof MultimodalError);
      assert.equal(error.capability, "tts");
      assert.equal(error.detail, "provider_failure");
      assert.deepEqual(error.attempts, [{ tier: "T1", engine: "local", error: "model missing" }]);
      return true;
    });
  } finally {
    globalThis.fetch = originalFetch;
  }
});
