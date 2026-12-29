import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { projectConversationPageBoundary } = await import(moduleUrl("project-thread-pagination"));

test("project conversation page boundaries preserve the first and last ids", () => {
  assert.equal(
    projectConversationPageBoundary([{ thread_id: "first" }, { thread_id: "last" }], 2, ""),
    "first:last",
  );
});

test("a repeated full project conversation page stops pagination", () => {
  assert.throws(
    () => projectConversationPageBoundary([{ thread_id: "same" }], 1, "same:same"),
    /pagination did not advance/,
  );
});
