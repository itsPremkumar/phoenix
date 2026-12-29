import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { parseJsonInput } = await import(moduleUrl("json-input"));

test("JSON input parser preserves valid values and names invalid fields", () => {
  assert.deepEqual(parseJsonInput('{"enabled":true}', "Payload"), { enabled: true });
  assert.equal(parseJsonInput("17", "Payload"), 17);
  assert.throws(() => parseJsonInput("{", "Benchmark"), /^Error: Benchmark must be valid JSON/);
});
