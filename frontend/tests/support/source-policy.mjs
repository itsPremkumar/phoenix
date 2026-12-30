import assert from "node:assert/strict";
import { findRawTailwindColors } from "./semantic-color-guard.mjs";
import { findHexColorLiterals } from "./semantic-color-guard.mjs";
import { blankSourceComments } from "./source-comments.mjs";

const forbiddenSuppressions = [
  /@ts-ignore/,
  /@ts-expect-error/,
  /\bas\s+any\b/,
  /\bas\s+unknown\s+as\b/,
  /eslint-disable/,
];
const shellSourcePatterns = [
  { pattern: /text-\[10px\]/, description: "no 10px type" },
  { pattern: /window\.confirm/, description: "no window.confirm" },
  {
    pattern: /@ts-ignore|@ts-expect-error|eslint-disable/,
    description: "no suppressed check",
  },
  { pattern: /\bas\s+any\b|\bas\s+unknown\s+as\b/, description: "no any cast" },
  {
    pattern: /[A-Za-z0-9_)\]]!(?!=)/,
    description: "no non-null assertion",
  },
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

/** Assert shared shell source rules against named, already-read source files. */
export function assertShellSourcePolicy(fileSources) {
  for (const [name, source] of fileSources) {
    const body = blankSourceComments(source);
    assert.deepEqual(findRawTailwindColors(body), [], `${name}: no raw palette class`);
    for (const { pattern, description } of shellSourcePatterns) {
      assert.doesNotMatch(body, pattern, `${name}: ${description}`);
    }
  }
}

/** Assert shell rules and forbid literal colors in shared design primitives. */
export function assertDesignSourcePolicy(fileSources) {
  assertShellSourcePolicy(fileSources);
  const literals = fileSources.flatMap(([name, source]) =>
    findHexColorLiterals(blankSourceComments(source)).map((color) => `${name}: ${color}`),
  );
  assert.deepEqual(
    literals,
    [],
    `hex color literals bypass semantic tokens: ${literals.join(", ")}`,
  );
}
