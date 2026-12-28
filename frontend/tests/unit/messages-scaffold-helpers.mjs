import assert from "node:assert/strict";
import test from "node:test";
import { forbiddenFindings } from "./messages-test-helpers.mjs";

export function assertNoForbiddenConstructs(modules, label) {
  test(label, () => {
    for (const [name, source] of modules) {
      assert.deepEqual(forbiddenFindings(source), [], name);
    }
  });
}

export function assertForbiddenScanDetectsProbes() {
  test("the forbidden-construct scan detects each construct it forbids", () => {
    const probes = {
      "raw palette class": '<div className="bg-rose-500" />',
      "10px type": '<span className="text-[10px]" />',
      "window.confirm": 'window.confirm("go?")',
      "suppressed check": "// @ts-ignore\nconst value = 1;",
      "any cast": "const value = payload as any;",
      "non-null assertion": "const name = bot!.name; const run = value!();",
    };
    for (const [label, probe] of Object.entries(probes)) {
      assert.ok(
        forbiddenFindings(probe).includes(label),
        `the scan must detect ${label}`,
      );
    }
    assert.deepEqual(forbiddenFindings("const value = 1;"), []);
  });
}
