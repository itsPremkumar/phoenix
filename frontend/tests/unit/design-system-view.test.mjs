// design-system-view.test.mjs - Phase 6A: the in-app design system catalog.
//
// The catalog at /design-system renders every primitive, page pattern and
// shared agent primitive plus the token palette, so future work can see the
// design system instead of guessing. It is a demo route: it must read nothing
// from the backend, and its demos must speak the same semantic vocabulary as
// the product they document.
//
// This is a source-contract test, not a DOM test: the view is a composition of
// components that already have their own behaviour suites, and what is new here
// is the route, the completeness of the catalog, the state behind each overlay
// trigger, and the absence of forbidden constructs. No renderer is needed for
// any of those claims.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const APP = read("../../src/App.tsx");
const VIEW = read("../../src/components/design-system/DesignSystemView.tsx");

/**
 * Blank out comments before class-name and construct scanning.
 *
 * A comment explaining a rule legitimately names the thing it forbids ("never
 * `text-[10px]`"), and a sweep that read comments would fail on its own
 * documentation.
 */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

/**
 * The named bindings a module imports from one specifier.
 *
 * Returns the joined binding list so `StatusDot as AgentStatusDot` still counts
 * as importing `StatusDot`, and a type-only `import type { ... }` is read too:
 * the types are part of the same barrel contract. The binding list cannot
 * contain `}`, so a match can never span from an earlier import statement into
 * the one being asserted.
 */
function importsFrom(source, specifier) {
  const escaped = specifier.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(
    `import\\s+(?:type\\s+)?\\{([^}]*)\\}\\s*from\\s*"${escaped}"`,
    "g",
  );
  return [...source.matchAll(pattern)].map((match) => match[1]).join(",");
}

// ---------------------------------------------------------------------------
// 1. The route
// ---------------------------------------------------------------------------

test("App.tsx declares the /design-system route", () => {
  assert.match(APP, /path="\/design-system"/, "the route path must be declared");
  assert.match(APP, /<DesignSystemView\s*\/>/, "the route must render the catalog");
  assert.match(
    APP,
    /design-system\/DesignSystemView/,
    "the catalog must come from its own module (lazily, so it stays out of the shell chunk)",
  );
});

// ---------------------------------------------------------------------------
// 2. Completeness: every export named by the brief is imported from its barrel
// ---------------------------------------------------------------------------

const PRIMITIVES = [
  "Button",
  "Badge",
  "StatusDot",
  "StatusBadge",
  "Tabs",
  "Toolbar",
  "SearchField",
];

const PATTERNS = [
  "PageHeader",
  "PageTabs",
  "MasterDetail",
  "SettingsCard",
  "SettingsRow",
  "AttentionList",
  "DataTablePage",
  "StateBoundary",
];

const AGENT_PRIMITIVES = [
  "AgentAvatar",
  "StatusDot",
  "AttentionBadge",
  "AgentCard",
  "MachineGroup",
];

test("the view imports every primitive from the primitives barrel", () => {
  const imported = importsFrom(VIEW, "@/components/primitives");
  for (const name of PRIMITIVES) {
    assert.match(imported, new RegExp(`\\b${name}\\b`), `missing primitive ${name}`);
  }
});

test("the view imports every page pattern from the patterns barrel", () => {
  const imported = importsFrom(VIEW, "@/components/patterns");
  for (const name of PATTERNS) {
    assert.match(imported, new RegExp(`\\b${name}\\b`), `missing pattern ${name}`);
  }
});

test("the view imports every shared agent primitive from the agent barrel", () => {
  const imported = importsFrom(VIEW, "@/components/agents/shared");
  for (const name of AGENT_PRIMITIVES) {
    assert.match(imported, new RegExp(`\\b${name}\\b`), `missing agent primitive ${name}`);
  }
});

test("the overlay primitives are imported from their own modules", () => {
  // There is no overlays barrel; the sections import each overlay by path, and
  // the catalog follows the same convention rather than inventing a new one.
  for (const name of ["Dialog", "ConfirmDialog", "Sheet"]) {
    assert.match(
      VIEW,
      new RegExp(
        `import\\s*\\{[^}]*\\b${name}\\b[^}]*\\}\\s*from\\s*"@/components/primitives/overlays/${name}"`,
      ),
      `missing overlay ${name}`,
    );
  }
});

// ---------------------------------------------------------------------------
// 3. One h1, one heading per group
// ---------------------------------------------------------------------------

test("the page has exactly one h1 and one heading per group", () => {
  // PageHeader is the pattern that owns a page title and it renders the h1
  // itself, so the catalog uses it as its own header instead of nesting a
  // second h1 in a demo box. Exactly one h1 source is exactly one h1.
  const literalH1 = [...VIEW.matchAll(/<h1\b/g)].length;
  const pageHeaders = [...VIEW.matchAll(/<PageHeader\b/g)].length;
  assert.equal(pageHeaders, 1, "PageHeader must be the page's single h1");
  assert.equal(literalH1, 0, "no literal h1 may be added beside PageHeader's");
  for (const [id, title] of [
    ["tokens", "Tokens"],
    ["primitives", "Primitives"],
    ["patterns", "Patterns"],
    ["agent-primitives", "Agent primitives"],
  ]) {
    assert.match(VIEW, new RegExp(`id="${id}"`), `missing the ${title} section id`);
    assert.match(VIEW, new RegExp(`title="${title}"`), `missing the ${title} section heading`);
  }
});

// ---------------------------------------------------------------------------
// 4. The overlays open from state, not from a static render
// ---------------------------------------------------------------------------

test("each overlay demo is state-driven: a trigger opens it", () => {
  for (const [component, open, setOpen] of [
    ["Dialog", "dialogOpen", "setDialogOpen"],
    ["ConfirmDialog", "confirmOpen", "setConfirmOpen"],
    ["Sheet", "sheetOpen", "setSheetOpen"],
  ]) {
    assert.ok(VIEW.includes(`<${component}`), `${component} must be rendered`);
    assert.ok(
      VIEW.includes(`const [${open}, ${setOpen}] = React.useState(false);`),
      `${component} needs its own open state`,
    );
    assert.ok(VIEW.includes(`open={${open}}`), `${component} must read ${open}`);
    assert.ok(VIEW.includes(`onClick={() => ${setOpen}(true)}`), `${component} needs a trigger`);
    assert.ok(
      VIEW.includes(`onClose={() => ${setOpen}(false)}`) ||
        VIEW.includes(`onCancel={() => ${setOpen}(false)}`),
      `${component} must be closable`,
    );
  }
});

// ---------------------------------------------------------------------------
// 5. The token palette names its variables and labels every swatch
// ---------------------------------------------------------------------------

test("the token section reads CSS variables and labels every swatch", () => {
  assert.match(
    VIEW,
    /getComputedStyle\(document\.documentElement\)/,
    "token values must be read from the CSSOM so the catalog cannot drift from globals.css",
  );
  const tokens = [...VIEW.matchAll(/\{ name: "(--agent-[a-z0-9-]+)"/g)].map((m) => m[1]);
  assert.ok(tokens.length >= 15, `expected the whole agent palette, found ${tokens.length} tokens`);
  for (const family of ["surface", "ink", "line", "status", "accent"]) {
    assert.ok(
      tokens.some((name) => name.startsWith(`--agent-${family}-`)),
      `missing ${family} tokens`,
    );
  }
  assert.match(VIEW, /TOKEN_GROUPS\.map/, "the groups must be rendered from the palette data");
  assert.match(VIEW, /\{token\.name\}/, "a swatch must always show its token name");
  assert.match(VIEW, /\{resolved/, "a swatch must show the value it resolved to");
});

// ---------------------------------------------------------------------------
// 6. Forbidden constructs
// ---------------------------------------------------------------------------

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

test("no forbidden construct appears in the catalog", () => {
  const code = stripComments(VIEW);
  const banned = [
    /@ts-ignore/,
    /@ts-expect-error/,
    /\bas\s+any\b/,
    /\bas\s+unknown\s+as\b/,
    /eslint-disable/,
    /window\.confirm/,
    /text-\[10px\]/,
  ];
  for (const pattern of banned) {
    assert.doesNotMatch(code, pattern, `${pattern} is forbidden`);
  }
  const nonNull = [...code.matchAll(/[\w$)\]]!(?=[.)\];,])/g)].map((m) => m[0]);
  assert.deepEqual(nonNull, [], `non-null assertions are forbidden: ${nonNull.join(", ")}`);
  const palette = [...code.matchAll(RAW_PALETTE)].map((m) => m[0]);
  assert.deepEqual(palette, [], `raw palette classes are forbidden: ${palette.join(", ")}`);
  const hex = [...code.matchAll(/#[0-9a-fA-F]{3,8}\b/g)].map((m) => m[0]);
  assert.deepEqual(hex, [], `literal colours are forbidden: ${hex.join(", ")}`);
});

// ---------------------------------------------------------------------------
// 7. No backend read
// ---------------------------------------------------------------------------

test("the catalog performs no backend read", () => {
  const code = stripComments(VIEW);
  for (const pattern of [
    /\bfetch\(/,
    /\bapiFetch\(/,
    /from\s+"@\/lib\/http"/,
    /from\s+"@\/lib\/api-client"/,
    /from\s+"@\/lib\/phoenix/,
  ]) {
    assert.doesNotMatch(code, pattern, `${pattern} is a backend read`);
  }
});
