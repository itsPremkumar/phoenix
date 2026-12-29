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
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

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

// ---------------------------------------------------------------------------
// Rendered: PageTabs is transpiled and rendered through react-dom/server, so
// the tab id -> aria-controls -> panel id/aria-labelledby chain is asserted on
// the markup assistive technology actually receives, not on a regex alone.

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;

const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;

const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

// A data: module cannot resolve bare or aliased specifiers, so PageTabs'
// imports are rewired: react and the JSX runtime to the real ESM modules, and
// cn to the string join the component actually needs (class merging is not
// what this test is about).
const utilsUrl = dataUrl(
  'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
);
// PageTabs renders the shared tab pill from primitives/Tabs.
const tabsUrl = dataUrl(
  transpile(
    readFileSync(fileURLToPath(new URL("../primitives/Tabs.tsx", DIR)), "utf8"),
    { jsx: ts.JsxEmit.ReactJSX },
  )
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);
const pageTabsUrl = dataUrl(
  transpile(read("PageTabs.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(/from\s+"\.\.\/primitives\/Tabs"/, `from "${tabsUrl}"`)
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`),
);

const { PageTabs, pageTabIds } = await import(pageTabsUrl);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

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
  const primitives = readFileSync(fileURLToPath(new URL("../primitives/Tabs.tsx", DIR)), "utf8");
  assert.match(source, /role="tablist"/);
  assert.match(source, /TabTriggerList/, "the shared tab trigger owns tab markup");
  assert.match(source, /useRovingTabList/, "PageTabs wires the shared roving-tab behavior");
  assert.match(primitives, /role="tab"/);
  assert.match(primitives, /tabIndex=\{index === props\.rovingIndex \? 0 : -1\}/, "the selected tab is the only tab stop");
  assert.match(primitives, /typeof props\.item\.count === "number" \? <TabCount count=\{props\.item\.count\} \/> : null/, "the shared trigger renders a count only when it is measured");
  for (const key of ["ArrowLeft", "ArrowRight", "Home", "End"]) {
    assert.match(primitives, new RegExp(`"${key}"`), `the shared tab behavior must handle ${key}`);
  }
  assert.doesNotMatch(primitives, /count\s*\?\?\s*0/, "a null count must never collapse to 0");
  assert.match(source, /"aria-label": ariaLabel/, "PageTabs must take its accessible name");
  assert.match(source, /useId\(\)/, "the default base id must be render-stable");
  assert.match(primitives, /panelId=\{props\.panelIdFor\?\.\(item\.id\)\}/, "the shared trigger receives the panel it drives");
  assert.match(primitives, /aria-controls=\{props\.panelId\}/, "each tab advertises its panel relationship");
  assert.match(source, /getPanelId/, "the panel relationship is opt-in: no panel, no reference");
  assert.match(source, /pageTabIds/, "the tab/panel ids must derive from the exported helper");
});

test("PageTabs derives tab/panel ids from one exported base", () => {
  assert.deepEqual(pageTabIds("company", "members"), {
    tab: "company-tab-members",
    panel: "company-panel-members",
  });
});

test("PageTabs renders tab id -> aria-controls -> panel id/aria-labelledby", () => {
  const base = "company";
  const items = [
    { id: "overview", label: "Overview" },
    { id: "members", label: "Members", count: 3 },
  ];
  const markup = renderToStaticMarkup(
    h(
      "div",
      null,
      h(PageTabs, {
        id: base,
        items,
        value: "overview",
        onChange: () => {},
        "aria-label": "Company domains",
        getPanelId: (tabId) => pageTabIds(base, tabId).panel,
      }),
      items.map((item) =>
        h(
          "div",
          {
            key: item.id,
            role: "tabpanel",
            id: pageTabIds(base, item.id).panel,
            "aria-labelledby": pageTabIds(base, item.id).tab,
            hidden: item.id !== "overview",
          },
          `${item.label} body`,
        ),
      ),
    ),
  );

  const ids = new Set([...markup.matchAll(/\bid="([^"]+)"/g)].map((match) => match[1]));
  const controls = [...markup.matchAll(/aria-controls="([^"]+)"/g)].map((match) => match[1]);
  assert.deepEqual(
    controls,
    ["company-panel-overview", "company-panel-members"],
    "every tab controls its own panel",
  );
  for (const target of controls) {
    assert.ok(ids.has(target), `aria-controls=${target} must resolve to a rendered id`);
  }
  assert.match(markup, /id="company-tab-overview"[^>]*aria-selected="true"/);
  assert.match(
    markup,
    /role="tabpanel" id="company-panel-overview"[^>]*aria-labelledby="company-tab-overview"/,
    "the panel is named by the tab that controls it",
  );
});

test("PageTabs without a rendered panel emits no aria-controls and keeps an aria-label panel findable", () => {
  const markup = renderToStaticMarkup(
    h(PageTabs, {
      items: [
        { id: "overview", label: "Overview" },
        { id: "members", label: "Members" },
      ],
      value: "members",
      onChange: () => {},
      "aria-label": "Company domains",
    }),
  );
  const tabs = [...markup.matchAll(/<button\b[^>]*>/g)].map((match) => match[0]);
  assert.equal(tabs.length, 2, "both tabs render without a caller-supplied id");
  const ids = tabs.map((tab) => tab.match(/\bid="([^"]+)"/)?.[1]);
  const controls = tabs.map((tab) => tab.match(/\baria-controls="([^"]+)"/)?.[1]);
  for (const id of ids) assert.ok(id, "a generated base id still addresses every tab");
  assert.equal(new Set(ids).size, ids.length, "generated tab ids are unique");
  assert.deepEqual(
    controls,
    [undefined, undefined],
    "no consumer renders these panels, so no tab promises one",
  );

  // Existing consumers render the panel named only by aria-label; that panel
  // must stay findable while the strip keeps its own accessible name.
  const labelledPanel = renderToStaticMarkup(
    h("div", { role: "tabpanel", "aria-label": "Company domains", hidden: false }, "body"),
  );
  assert.match(labelledPanel, /role="tabpanel"/);
  assert.match(labelledPanel, /aria-label="Company domains"/);
  assert.match(markup, /role="tablist"/);
  assert.match(markup, /aria-label="Company domains"/, "the strip keeps its accessible name");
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
