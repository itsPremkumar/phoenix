import test from "node:test";
import assert from "node:assert/strict";
import { evaluateAudit } from "./bun-audit.mjs";

test("fails when audit report contains unallowlisted vulnerability", () => {
  const result = evaluateAudit(
    { advisories: [{ id: "GHSA-1", module_name: "pkg", severity: "high", title: "bad" }] },
    [],
  );
  assert.equal(result.failures.length, 1);
  assert.equal(result.failures[0].package, "pkg");
});

test("passes when vulnerability is allowlisted", () => {
  const result = evaluateAudit(
    { advisories: [{ id: "GHSA-1", module_name: "pkg", severity: "high", title: "bad" }] },
    [{ id: "GHSA-1", package: "pkg", expires: "2099-01-01", reason: "reviewed" }],
  );
  assert.equal(result.failures.length, 0);
});

test("handles empty report", () => {
  const result = evaluateAudit({}, []);
  assert.deepEqual(result.failures, []);
});
