import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

function read(path) {
  return readFileSync(new URL(path, import.meta.url), "utf8");
}

test("batch item reads preserve the bounded server result preview and cap failure text", () => {
  const client = read("../../src/lib/batches.ts");
  assert.ok(client.includes('pick(it, ["result_preview"], "")'));
  assert.ok(client.includes('pick(it, ["error"], "")).slice(0, 500)'));
});

test("Team Ops renders delegated result text and failure detail with normal text nodes", () => {
  const panel = read("../../src/components/sections/SubagentsSection.tsx");
  assert.ok(panel.includes("{it.resultPreview}"));
  assert.ok(panel.includes("{it.error}"));
  assert.ok(panel.includes("whitespace-pre-wrap break-words"));
  assert.ok(!panel.includes("dangerouslySetInnerHTML"));
});
