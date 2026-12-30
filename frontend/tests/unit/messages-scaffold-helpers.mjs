import test from "node:test";
import {
  assertNoForbiddenConstructs as assertCleanSources,
  assertForbiddenScanDetectsAll,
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
