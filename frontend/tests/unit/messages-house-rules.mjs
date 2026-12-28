/**
 * Shared house-rule scaffolding for Messages unit tests.
 *
 * Keeps the forbidden-construct probe list and its assertion in one place so
 * suites pin the same contract without duplicating the probe table.
 */
export const FORBIDDEN_CONSTRUCT_PROBES = {
  "raw palette class": '<div className="bg-rose-500" />',
  "10px type": '<span className="text-[10px]" />',
  "window.confirm": 'window.confirm("go?")',
  "suppressed check": "// @ts-ignore\nconst value = 1;",
  "any cast": "const value = payload as any;",
  "non-null assertion": "const name = bot!.name; const run = value!();",
};

export function assertNoForbiddenConstructs(assert, forbiddenFindings, modules) {
  for (const [label, source] of modules) {
    assert.deepEqual(forbiddenFindings(source), [], label);
  }
}

export function assertForbiddenConstructScanDetects(assert, forbiddenFindings) {
  for (const [label, probe] of Object.entries(FORBIDDEN_CONSTRUCT_PROBES)) {
    assert.ok(
      forbiddenFindings(probe).includes(label),
      `the scan must detect ${label}`,
    );
  }
  assert.deepEqual(forbiddenFindings("const value = 1;"), []);
}

/**
 * Installs the two standard house-rule tests for a Messages suite: the
 * per-module forbidden-construct sweep and the probe that proves the scan
 * catches every construct it forbids.
 */
export function installMessagesHouseRuleTests(test, assert, {
  forbiddenFindings,
  modules,
  label,
}) {
  test(label, () => {
    assertNoForbiddenConstructs(assert, forbiddenFindings, modules);
  });

  test("the forbidden-construct scan detects each construct it forbids", () => {
    assertForbiddenConstructScanDetects(assert, forbiddenFindings);
  });
}