import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { projectConversationPageBoundary, readProjectConversationPages, PROJECT_THREAD_PAGE_SIZE } =
  await import(moduleUrl("project-thread-pagination"));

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

test("shared pagination advances by page size and deduplicates overlapping thread ids", async () => {
  const firstPage = Array.from({ length: PROJECT_THREAD_PAGE_SIZE }, (_, index) => ({
    thread_id: `thread-${index}`,
    source: "first page",
  }));
  const offsets = [];
  const result = await readProjectConversationPages(
    async (offset, limit) => {
      offsets.push({ offset, limit });
      return offset === 0
        ? firstPage
        : [
            { thread_id: `thread-${PROJECT_THREAD_PAGE_SIZE - 1}`, source: "overlap" },
            { thread_id: `thread-${PROJECT_THREAD_PAGE_SIZE}`, source: "second page" },
          ];
    },
    (row) => row,
  );

  assert.deepEqual(offsets, [
    { offset: 0, limit: PROJECT_THREAD_PAGE_SIZE },
    { offset: PROJECT_THREAD_PAGE_SIZE, limit: PROJECT_THREAD_PAGE_SIZE },
  ]);
  assert.equal(result.length, PROJECT_THREAD_PAGE_SIZE + 1);
  assert.equal(result.at(-2)?.source, "first page");
  assert.equal(result.at(-1)?.thread_id, `thread-${PROJECT_THREAD_PAGE_SIZE}`);
});

test("shared pagination stops when a server repeats a full page", async () => {
  const page = Array.from({ length: PROJECT_THREAD_PAGE_SIZE }, (_, index) => ({
    thread_id: `thread-${index}`,
  }));
  await assert.rejects(
    readProjectConversationPages(
      async () => page,
      (row) => row,
    ),
    /pagination did not advance/,
  );
});
