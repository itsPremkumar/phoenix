import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { sentinelSignalBodyFields } = await import(moduleUrl("sentinel-signal"));

test("sentinel signal details preserve the body fields and absent values", () => {
  assert.deepEqual(
    sentinelSignalBodyFields({
      kind: "policy",
      severity: "warning",
      subject: "run",
      detail: "review",
      report_id: "r1",
      at: "now",
    }),
    {
      kind: "policy",
      severity: "warning",
      subject: "run",
      detail: "review",
      report_id: "r1",
      at: "now",
    },
  );
  assert.deepEqual(sentinelSignalBodyFields({}), {
    kind: null,
    severity: null,
    subject: null,
    detail: null,
    report_id: null,
    at: null,
  });
});
