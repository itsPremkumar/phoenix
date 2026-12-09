// Source-contract tests for the shared page patterns (design system, phase 2A).
//
// This batch is additive and rendered by no page yet, so - like the primitive
// and overlay tests - there is no surface to drive with a DOM test. What can be
// pinned now is the contract that makes the patterns safe to adopt later: they
// exist and are exported, they speak only the semantic token vocabulary, they
// never suppress the type checker or the linter, and the accessibility and
// state-honesty behaviour the brief requires is wired in the source rather than
// merely promised in a comment.
//
// The one behavioural contract worth pinning without a DOM is ordering:
// AttentionList's priority queue and StateBoundary's error-before-empty check
// are both read from the source in the order they must be evaluated.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const DIR = new URL("../../src/components/patterns/", import.meta.url);

const COMPONENTS = [
  "PageHeader.tsx",
  "PageTabs.tsx",
  "MasterDetail.tsx",
  "SettingsCard.tsx",
  "AttentionList.tsx",
  "DataTablePage.tsx",
  "StateBoundary.tsx",
];

const FILES = [...COMPONENTS, "index.ts"];

const REQUIRED_EXPORTS = [
  "PageHeader",
  "PageTabs",
  "PageTabItem",
  "MasterDetail",
  "SettingsCard",
  "SettingsRow",
  "AttentionList",
  "AttentionItem",
  "DataTablePage",
  "DataColumn",
  "StateBoundary",
];

const SLOTS = {
  "PageHeader.tsx": ["page-header"],
  "PageTabs.tsx": ["page-tabs"],
  "MasterDetail.tsx": ["master-detail"],
  "SettingsCard.tsx": ["settings-card", "settings-row"],
  "AttentionList.tsx": ["attention-list"],
  "DataTablePage.tsx": ["data-table-page"],
  "StateBoundary.tsx": ["state-boundary"],
};

function read(name) {
  return readFileSync(fileURLToPath(new URL(name, DIR)), "utf8");
}

/**
 * Blank out comments before class-name and banned-construct scanning.
 *
 * A comment explaining a rule legitimately names the thing it forbids
 * ("never `text-[10px]`"), and a sweep that read comments would fail on its own
 * documentation. Line numbering is not needed here, so the replacement is
 * simply empty.
 */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

test("every pattern file exists and every pattern export is in the barrel", () => {
  for (const name of FILES) {
    assert.ok(read(name).trim().length > 0, `${name} must exist and not be empty`);
  }
  const index = read("index.ts");
  for (const name of REQUIRED_EXPORTS) {
    assert.match(index, new RegExp(`\\b${name}\\b`), `index.ts must export ${name}`);
  }
});

test("every pattern marks its root with data-slot", () => {
  for (const [name, slots] of Object.entries(SLOTS)) {
    const source = read(name);
    for (const slot of slots) {
      assert.match(source, new RegExp(`data-slot="${slot}"`), `${name} must render data-slot="${slot}"`);
    }
  }
});

test("PageHeader renders exactly one h1 and every title-block slot", () => {
  const source = read("PageHeader.tsx");
  assert.equal(
    [...source.matchAll(/<h1\b/g)].length,
    1,
    "PageHeader must render exactly one h1",
  );
  for (const slot of ["eyebrow", "badge", "actions", "tabs", "description"]) {
    assert.match(source, new RegExp(`\\{${slot}\\b`), `PageHeader must render the ${slot} slot`);
  }
  assert.match(source, /leading/, "PageHeader must accept a leading slot");
  assert.doesNotMatch(source, /role="banner"/, "PageHeader must not be a banner landmark");
});

test("PageTabs is a roving WAI-ARIA tablist that never invents a zero count", () => {
  const source = read("PageTabs.tsx");
  assert.match(source, /role="tablist"/);
  assert.match(source, /role="tab"/);
  assert.match(source, /tabIndex=/, "PageTabs must rove its tab stop");
  assert.match(source, /rovingIndex/, "PageTabs must derive the roving tab stop");
  for (const key of ["ArrowLeft", "ArrowRight", "Home", "End"]) {
    assert.match(source, new RegExp(`"${key}"`), `PageTabs must handle ${key}`);
  }
  assert.match(
    source,
    /typeof item\.count === "number"/,
    "a null count must render nothing: only numbers render",
  );
  assert.doesNotMatch(source, /count\s*\?\?\s*0/, "a null count must never collapse to 0");
  assert.match(source, /"aria-label": ariaLabel/, "PageTabs must take its accessible name");
});

test("AttentionList declares the priority order approval, input, failure, running, unread", () => {
  const source = stripComments(read("AttentionList.tsx"));
  const match = source.match(/ATTENTION_PRIORITY[^=]*=\s*\[([^\]]*)\]/);
  assert.ok(match, "AttentionList must declare ATTENTION_PRIORITY");
  const order = [...match[1].matchAll(/"([a-z]+)"/g)].map((entry) => entry[1]);
  assert.deepEqual(order, ["approval", "input", "failure", "running", "unread"]);
});

test("DataTablePage is a real table whose error branch wins over the empty branch", () => {
  const source = read("DataTablePage.tsx");
  assert.match(source, /<table\b/);
  assert.match(source, /<caption\b/);
  assert.match(source, /scope="col"/);
  assert.match(source, /<tbody\b/);
  assert.match(source, /Retry/, "the error branch must offer a Retry action");
  assert.match(source, /onRetry/, "Retry must be wired to onRetry");
  assert.match(source, /hasError = error !== null && error !== undefined/, "an empty-string error is still a failure");
  const errorIndex = source.indexOf("{hasError ?");
  const emptyIndex = source.indexOf("rows.length === 0");
  assert.ok(errorIndex !== -1, "DataTablePage must branch on error");
  assert.ok(emptyIndex !== -1, "DataTablePage must branch on an empty result");
  assert.ok(
    errorIndex < emptyIndex,
    "a failed read must never fall through to the empty table",
  );
});

test("StateBoundary checks error, then loading, then empty, then children", () => {
  const source = stripComments(read("StateBoundary.tsx"));
  const errorIndex = source.indexOf("if (error");
  const loadingIndex = source.indexOf("if (loading");
  const emptyIndex = source.indexOf("if (empty");
  assert.ok(errorIndex !== -1, "StateBoundary must branch on error");
  assert.ok(loadingIndex !== -1, "StateBoundary must branch on loading");
  assert.ok(emptyIndex !== -1, "StateBoundary must branch on empty");
  assert.ok(
    errorIndex < loadingIndex && loadingIndex < emptyIndex,
    "a failed read must be shown as an error, never as loading or empty",
  );
});

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
const COLOUR_PREFIXES = [
  "bg", "text", "border", "ring", "ring-offset", "divide", "outline", "fill",
  "stroke", "from", "via", "to", "placeholder", "accent", "caret", "decoration",
  "shadow",
];
const COLOUR_FAMILIES = [
  "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber",
  "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue",
  "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];
const RAW_PALETTE = new RegExp(
  `\\b(?:${COLOUR_PREFIXES.join("|")})-(?:${COLOUR_FAMILIES.join("|")})(?:-\\d{2,3})?\\b|` +
    `\\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\\b`,
  "g",
);
const HEX_COLOUR = /#[0-9a-fA-F]{3,8}\b/g;

test("patterns use agent semantic tokens, never a raw palette value", () => {
  const offenders = [];
  for (const name of FILES) {
    const source = stripComments(read(name));
    for (const match of source.matchAll(RAW_PALETTE)) offenders.push(`${name}: ${match[0]}`);
    for (const match of source.matchAll(HEX_COLOUR)) offenders.push(`${name}: ${match[0]}`);
  }
  assert.deepEqual(offenders, [], `raw palette values must not appear: ${offenders.join(", ")}`);
});

test("patterns never use the 10px type size", () => {
  for (const name of FILES) {
    assert.doesNotMatch(stripComments(read(name)), /text-\[10px\]/, `${name} must not use text-[10px]`);
  }
});

test("patterns never suppress the type checker or the linter", () => {
  const banned = [/@ts-ignore/, /@ts-expect-error/, /\bas\s+any\b/, /\bas\s+unknown\s+as\b/, /eslint-disable/];
  for (const name of FILES) {
    const source = read(name);
    for (const pattern of banned) {
      assert.doesNotMatch(source, pattern, `${name} must not suppress diagnostics (${pattern})`);
    }
  }
});

test("patterns never use a non-null assertion", () => {
  // `x!` is banned; `!x` (negation) and `!==` are not what this looks for.
  for (const name of FILES) {
    assert.doesNotMatch(
      stripComments(read(name)),
      /[\w)\]]!(?!=)/,
      `${name} must narrow instead of asserting non-null`,
    );
  }
});

test("patterns never block on window.confirm", () => {
  for (const name of FILES) {
    assert.doesNotMatch(read(name), /window\.confirm/, `${name} must not use window.confirm`);
  }
});
