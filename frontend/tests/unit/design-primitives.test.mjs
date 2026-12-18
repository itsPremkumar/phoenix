// Source-contract tests for the shared design primitives.
//
// This batch is additive and rendered by no page yet, so there is no surface to
// drive with a DOM test. What can be pinned now is the contract that makes the
// primitives safe to adopt later: they exist and are exported, they speak only
// the agent semantic-token vocabulary, they never suppress the type checker or
// the linter, and the accessibility affordances the brief requires are present
// in the source. Behaviour tests arrive with the first page that renders them.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const DIR = new URL("../../src/components/primitives/", import.meta.url);

const COMPONENTS = [
  "Button.tsx",
  "Badge.tsx",
  "StatusDot.tsx",
  "StatusBadge.tsx",
  "Tabs.tsx",
  "Toolbar.tsx",
  "SearchField.tsx",
];

const FILES = [...COMPONENTS, "index.ts"];

function read(name) {
  return readFileSync(fileURLToPath(new URL(name, DIR)), "utf8");
}

/**
 * Blank out comments before class-name scanning.
 *
 * A comment explaining a rule legitimately names the thing it forbids
 * ("never `text-[10px]`"), and a sweep that read comments would fail on its own
 * documentation. Line numbering is not needed here, so the replacement is
 * simply empty.
 */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

test("every primitive file exists and is exported from the barrel", () => {
  for (const name of FILES) {
    assert.ok(read(name).trim().length > 0, `${name} must exist and not be empty`);
  }
  const index = read("index.ts");
  for (const component of ["Button", "Badge", "StatusDot", "StatusBadge", "Tabs", "Toolbar", "SearchField"]) {
    assert.match(index, new RegExp(`\\b${component}\\b`), `index.ts must export ${component}`);
  }
  for (const type of [
    "ButtonProps",
    "BadgeProps",
    "StatusDotProps",
    "StatusBadgeProps",
    "TabsProps",
    "ToolbarProps",
    "SearchFieldProps",
  ]) {
    assert.match(index, new RegExp(`\\b${type}\\b`), `index.ts must export ${type}`);
  }
});

test("every component marks its root element with data-slot", () => {
  for (const name of COMPONENTS) {
    assert.match(read(name), /data-slot=/, `${name} must render data-slot on its root`);
  }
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

test("primitives use agent semantic tokens, never a raw palette value", () => {
  const offenders = [];
  for (const name of FILES) {
    const source = stripComments(read(name));
    for (const match of source.matchAll(RAW_PALETTE)) offenders.push(`${name}: ${match[0]}`);
    for (const match of source.matchAll(HEX_COLOUR)) offenders.push(`${name}: ${match[0]}`);
  }
  assert.deepEqual(offenders, [], `raw palette values must not appear: ${offenders.join(", ")}`);
});

test("primitives never use the 10px type size", () => {
  for (const name of FILES) {
    assert.doesNotMatch(stripComments(read(name)), /text-\[10px\]/, `${name} must not use text-[10px]`);
  }
});

test("primitives never suppress the type checker or the linter", () => {
  const banned = [/@ts-ignore/, /@ts-expect-error/, /\bas\s+any\b/, /\bas\s+unknown\s+as\b/, /eslint-disable/];
  for (const name of FILES) {
    const source = read(name);
    for (const pattern of banned) {
      assert.doesNotMatch(source, pattern, `${name} must not suppress diagnostics (${pattern})`);
    }
  }
});

test("primitives never block on window.confirm", () => {
  for (const name of FILES) {
    assert.doesNotMatch(read(name), /window\.confirm/, `${name} must not use window.confirm`);
  }
});

test("Button carries the variant and size contracts and a safe default type", () => {
  const source = read("Button.tsx");
  assert.match(source, /forwardRef/, "Button must forward its ref");
  assert.match(source, /aria-busy=/, "loading must announce aria-busy");
  for (const variant of ["primary", "secondary", "ghost", "danger", "link"]) {
    assert.match(source, new RegExp(`"${variant}"`), `Button must support the ${variant} variant`);
  }
  for (const size of ["sm", "md", "icon"]) {
    assert.match(source, new RegExp(`"${size}"`), `Button must support the ${size} size`);
  }
  assert.match(source, /type = "button"/, "Button must default to type=button");
});

test("Badge names every tone and renders a span", () => {
  const source = read("Badge.tsx");
  for (const tone of ["neutral", "info", "success", "warn", "danger", "attention"]) {
    assert.match(source, new RegExp(`"${tone}"`), `Badge must support the ${tone} tone`);
  }
  assert.match(source, /<span/, "Badge must render a span");
});

test("StatusDot is an image with a human-readable name", () => {
  const source = read("StatusDot.tsx");
  assert.match(source, /role="img"/);
  assert.match(source, /aria-label=/);
  for (const status of ["online", "busy", "attention", "error", "offline", "paused"]) {
    assert.match(source, new RegExp(`\\b${status}\\b`), `StatusDot must support ${status}`);
  }
});

test("StatusBadge never guesses an unknown status", () => {
  const source = read("StatusBadge.tsx");
  assert.match(source, /readAgentStatus/, "the shared vocabulary decides what a status means");
  assert.doesNotMatch(source, /STATUS_META\[status\]/, "an arbitrary string never indexes the known map");
  const vocabulary = readFileSync(
    fileURLToPath(new URL("../../src/lib/status-vocabulary.ts", import.meta.url)),
    "utf8",
  );
  assert.match(vocabulary, /label: "not reported"/, "an absent status says so");
  assert.match(vocabulary, /label: text/, "an unrecognised status renders verbatim");
});

test("Tabs is a roving-focus tablist with Home and End", () => {
  const source = read("Tabs.tsx");
  assert.match(source, /role="tablist"/);
  assert.match(source, /role="tab"/);
  assert.match(source, /tabIndex=/, "Tabs must rove its tab stop");
  for (const key of ["ArrowLeft", "ArrowRight", "Home", "End"]) {
    assert.match(source, new RegExp(`"${key}"`), `Tabs must handle ${key}`);
  }
});

test("Toolbar exposes start and end slots and wraps", () => {
  const source = read("Toolbar.tsx");
  assert.match(source, /start\?:/);
  assert.match(source, /end\?:/);
  assert.match(source, /flex-wrap/);
});

test("SearchField has a named clear control and Escape clears", () => {
  const source = read("SearchField.tsx");
  assert.match(source, /"Escape"/);
  assert.match(source, /aria-label=\{clearLabel\}/);
  assert.match(source, /onChange\(""\)/);
});

// Review finding 1: at 12px/500 the badge label is normal text, and the
// paused/attention tones measure 4.11:1 on the light raised surface. The tone
// may colour the border, never the words.
test("Badge keeps the tone off the label so its text clears AA", () => {
  const source = read("Badge.tsx");
  assert.match(source, /text-agent-ink-primary/, "the label must use a text contrast token");
  assert.doesNotMatch(source, /text-agent-status-/, "a status tone as text fails AA in light mode");
});

// Review finding 2: a consumer id must be the id the visible label points at.
test("SearchField wires a consumer-supplied id into its label", () => {
  const source = read("SearchField.tsx");
  assert.match(source, /idProp \?\?/, "the caller's id must win over the generated one");
  assert.match(source, /htmlFor=\{inputId\}/);
  assert.match(source, /id=\{inputId\}/);
});

// Review finding 3: tabs need ids so a consumer can complete the APG
// tab<->panel relationship from outside the component.
test("Tabs gives every tab an id and can complete the panel relationship", () => {
  const source = read("Tabs.tsx");
  assert.match(source, /useId/, "tab ids must be generated from a stable base");
  assert.match(source, /id=\{/, "every tab must carry an id");
  assert.match(source, /aria-controls=/, "tabs must be able to reference their panel");
  assert.match(source, /getPanelId/, "the panel id must be supplied by the consumer");
  assert.match(source, /aria-labelledby/, "the tablist must accept a labelledby name");
});
