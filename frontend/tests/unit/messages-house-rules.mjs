/** Shared house-rule scaffolding for Messages unit tests. */
import {
  assertForbiddenScanDetectsAll,
  assertNoForbiddenConstructs,
} from "./forbidden-constructs.mjs";

/**
 * Installs the two standard house-rule tests for a Messages suite: the
 * per-module forbidden-construct sweep and the probe that proves the scan
 * catches every construct it forbids.
 */
export function installMessagesHouseRuleTests(test, { modules, label }) {
  test(label, () => {
    assertNoForbiddenConstructs(modules);
  });

  test("the forbidden-construct scan detects each construct it forbids", () => {
    assertForbiddenScanDetectsAll();
  });
}
