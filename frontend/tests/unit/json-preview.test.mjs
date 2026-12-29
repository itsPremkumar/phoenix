import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { stringifyPayload } = await import(moduleUrl("json-preview"));

test("payload preview keeps strings and pretty-prints JSON values", () => {
  assert.equal(stringifyPayload("plain"), "plain");
  assert.equal(stringifyPayload({ count: 2 }), '{\n  "count": 2\n}');
});

test("payload preview reports values that cannot be serialized", () => {
  assert.equal(stringifyPayload(undefined), null);
  assert.equal(stringifyPayload(1n), null);
});
