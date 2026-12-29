// Shared forbidden-construct scan for section/module contract tests.
// The scan proves a migrated file uses semantic tokens and no suppressed or
// unsafe construct; the probe helper proves the scan itself would fail.
import assert from "node:assert/strict";

/** Blank out comments before class-name and banned-construct scanning. */
export function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
export const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`, `value!()`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
export const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/;

export const FORBIDDEN_CONSTRUCT_PROBES = {
  "raw palette class": '<div className="bg-rose-500" />',
  "10px type": '<span className="text-[10px]" />',
  "window.confirm": 'window.confirm("go?")',
  "suppressed check": "// @ts-ignore\nconst value = 1;",
  "any cast": "const value = payload as any;",
  "non-null assertion": "const name = bot!.name; const run = value!();",
};

/**
 * Every banned construct in `source`, by label.
 *
 * Suppressions only take effect inside comments, so that probe reads the RAW
 * source; the class-name and cast checks read the comment-stripped body
 * because a comment may legitimately name the thing it forbids.
 */
export function forbiddenFindings(source) {
  const body = stripComments(source);
  const findings = [
    ["raw palette class", RAW_PALETTE.test(body)],
    ["10px type", /text-\[10px\]/.test(body)],
    ["window.confirm", /window\.confirm/.test(body)],
    ["suppressed check", /@ts-ignore|@ts-expect-error|eslint-disable/.test(source)],
    ["any cast", /\bas\s+any\b|\bas\s+unknown\s+as\b/.test(body)],
    ["non-null assertion", NON_NULL_ASSERTION.test(body)],
  ];
  return findings.filter(([, hit]) => hit).map(([label]) => label);
}

/** Assert that named source snippets contain none of the shared forbidden constructs. */
export function assertNoForbiddenConstructs(sources, describe = (label) => label) {
  for (const [label, source] of sources) {
    assert.deepEqual(forbiddenFindings(source), [], describe(label));
  }
}

/**
 * Proves the scan bites instead of matching nothing. In particular the
 * suppression probe is a real comment, which is the only place a
 * `@ts-ignore` can work - so this fails if the scan reads stripped source.
 */
export function assertForbiddenScanDetectsAll() {
  for (const [label, probe] of Object.entries(FORBIDDEN_CONSTRUCT_PROBES)) {
    assert.ok(forbiddenFindings(probe).includes(label), `the scan must detect ${label}`);
  }
  assert.deepEqual(forbiddenFindings("const value = 1;"), [], "a clean source has no findings");
}
