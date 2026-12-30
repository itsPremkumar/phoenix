import assert from "node:assert/strict";

/** Return a named probe, failing with the available keys when it is missing. */
export function findProbe(probes, key) {
  const probe = probes.find((item) => item.key === key);
  assert.ok(probe, `expected a "${key}" probe, got ${probes.map((item) => item.key).join(", ")}`);
  return probe;
}
