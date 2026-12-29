import assert from "node:assert/strict";

const forbiddenSuppressions = [
  /@ts-ignore/,
  /@ts-expect-error/,
  /\bas\s+any\b/,
  /\bas\s+unknown\s+as\b/,
  /eslint-disable/,
];

/** Assert that each named source file keeps compiler and linter diagnostics visible. */
export function assertNoTypeOrLintSuppressions(files, read) {
  for (const name of files) {
    const source = read(name);
    for (const pattern of forbiddenSuppressions) {
      assert.doesNotMatch(source, pattern, `${name} must not suppress diagnostics (${pattern})`);
    }
  }
}
