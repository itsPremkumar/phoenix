import test from "node:test";
import {
  assertForbiddenScanDetectsAll,
  assertNoForbiddenConstructs as assertCleanSources,
} from "./messages-test-helpers.mjs";

export function assertNoForbiddenConstructs(modules, label) {
  test(label, () => {
    assertCleanSources(modules);
  });
}

export function assertForbiddenScanDetectsProbes() {
  test("the forbidden-construct scan detects each construct it forbids", () => {
    assertForbiddenScanDetectsAll();
  });
}
