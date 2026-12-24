import test from "node:test";
import assert from "node:assert/strict";
import { validateTag } from "./verify-release-tag.mjs";

test("rejects tag that does not match config version", () => {
  const result = validateTag({ tag: "v0.2.0", version: "0.1.0" });
  assert.equal(result.ok, false);
});

test("accepts matching tag", () => {
  const result = validateTag({ tag: "v0.1.0", version: "0.1.0" });
  assert.equal(result.ok, true);
});
