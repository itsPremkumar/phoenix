// tab-strips-convergence.test.mjs - the tab strips share one item contract.
//
// `primitives/Tabs`, `patterns/PageTabs` and `ui`'s `SubTabs` each grew their
// own item props and count pill: Tabs had no disabled tab and no focus ring,
// SubTabs had neither a count nor a disabled state and spelled its accessible
// name `ariaLabel`, and the pill markup was copied three times. This file
// renders the real components through react-dom/server and pins the converged
// contract: one pill, one focus treatment, disabled tabs skipped by the
// keyboard, and `aria-controls` emitted only when the consumer renders a panel.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const SRC = new URL("../../src/", import.meta.url);
const read = (relative) => readFileSync(new URL(relative, SRC), "utf8");
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;
const dataUrl = (code) =>
  `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

const utilsUrl = dataUrl(
  'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
);

const tabsUrl = dataUrl(
  transpile(read("components/primitives/Tabs.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`),
);

const pageTabsUrl = dataUrl(
  transpile(read("components/patterns/PageTabs.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(/from\s+"\.\.\/primitives\/Tabs"/, `from "${tabsUrl}"`)
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`),
);

// ui.tsx imports browser focus/scroll hooks; this test only renders markup, so
// explicit no-op hooks keep the alias resolvable from inside a data: module.
const a11yUrl = dataUrl(
  "export function useFocusTrap() {} export function useScrollLock() {}",
);
const uiUrl = dataUrl(
  transpile(read("components/ui.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/a11y"/, `from "${a11yUrl}"`)
    .replace(/from\s+"\.\/primitives\/Tabs"/, `from "${tabsUrl}"`)
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`),
);

const { Tabs, TabCount } = await import(tabsUrl);
const { PageTabs, pageTabIds } = await import(pageTabsUrl);
const { SubTabs } = await import(uiUrl);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

const render = (element) => renderToStaticMarkup(element);
const buttons = (markup) => [
  ...markup.matchAll(/<button\b[^>]*>[\s\S]*?<\/button>/g),
].map((match) => match[0]);

// ── The shared pill ─────────────────────────────────────────────────────────

test("TabCount is the one count pill, and a zero is a real count", () => {
  const markup = render(h(TabCount, { count: 0 }));
  assert.match(markup, /data-slot="tab-count"/, "the pill is addressable as one shared slot");
  assert.match(markup, />0</, "zero renders: an empty pill would be a different claim");
});

// ── primitives/Tabs ────────────────────────────────────────────────────────

const primTabs = [
  { id: "overview", label: "Overview" },
  { id: "runs", label: "Runs", count: 3 },
  { id: "archived", label: "Archived", disabled: true },
];

test("Tabs renders the shared pill, a focus ring and a disabled tab", () => {
  const markup = render(
    h(Tabs, {
      label: "Sample tabs",
      items: primTabs,
      value: "overview",
      onChange: () => {},
      getPanelId: (id) => `sample-panel-${id}`,
    }),
  );
  const [overview, runs, archived] = buttons(markup);
  assert.match(runs, /data-slot="tab-count"[^>]*>3</, "the count comes from the shared pill");
  assert.match(overview, /focus-visible:ring-agent-line-focus/, "every tab shows a visible focus ring");
  assert.match(archived, /disabled=""/, "a disabled tab is a real disabled control");
  assert.match(archived, /disabled:opacity-50/, "and reads as unavailable");
});

test("Tabs emits aria-controls only when the consumer renders panels", () => {
  const bare = render(
    h(Tabs, { label: "Sample tabs", items: primTabs, value: "overview", onChange: () => {} }),
  );
  assert.doesNotMatch(bare, /aria-controls=/, "no panel rendered means no dangling reference");

  const linked = render(
    h(Tabs, {
      label: "Sample tabs",
      items: primTabs,
      value: "overview",
      onChange: () => {},
      getPanelId: (id) => `sample-panel-${id}`,
    }),
  );
  assert.match(linked, /aria-controls="sample-panel-overview"/);
  assert.match(linked, /aria-controls="sample-panel-runs"/);
});

test("Tabs never parks the roving tab stop on a disabled tab", () => {
  const markup = render(
    h(Tabs, { label: "Sample tabs", items: primTabs, value: "archived", onChange: () => {} }),
  );
  const [overview, , archived] = buttons(markup);
  assert.match(overview, /tabindex="0"/, "the strip keeps one reachable tab stop");
  assert.match(archived, /tabindex="-1"/, "a disabled tab leaves the tab order");
});

// ── patterns/PageTabs ─────────────────────────────────────────────────────

const pageItems = [
  { id: "overview", label: "Overview" },
  { id: "members", label: "Members", count: 0 },
  { id: "archived", label: "Archived", count: null, disabled: true },
];

test("PageTabs keeps its id contract but only links to panels that exist", () => {
  const bare = render(
    h(PageTabs, { items: pageItems, value: "overview", onChange: () => {}, "aria-label": "Domains" }),
  );
  assert.doesNotMatch(bare, /aria-controls=/, "no consumer renders these panels, so none are promised");
  assert.match(bare, /\bid="/, "tabs are still addressable");

  const linked = render(
    h(PageTabs, {
      id: "domains",
      items: pageItems,
      value: "overview",
      onChange: () => {},
      "aria-label": "Domains",
      getPanelId: (id) => pageTabIds("domains", id).panel,
    }),
  );
  const [overview] = buttons(linked);
  assert.match(overview, /id="domains-tab-overview"/);
  assert.match(overview, /aria-controls="domains-panel-overview"/);
});

test("PageTabs renders a zero count and no pill for a null count", () => {
  const markup = render(
    h(PageTabs, { items: pageItems, value: "overview", onChange: () => {}, "aria-label": "Domains" }),
  );
  const [overview, members, archived] = buttons(markup);
  assert.doesNotMatch(overview, /tab-count/, "a tab with no count renders no pill");
  assert.match(members, /data-slot="tab-count"[^>]*>0</, "zero is shown as zero");
  assert.doesNotMatch(archived, /tab-count/, "null is not zero");
});

// ── ui's SubTabs ──────────────────────────────────────────────────────────

const subItems = [
  { id: "one", label: "One", count: 5 },
  { id: "two", label: "Two", disabled: true },
];

test("SubTabs accepts the shared count and disabled contract", () => {
  const markup = render(
    h(SubTabs, {
      id: "strip",
      ariaLabel: "Workshop view",
      value: "one",
      onChange: () => {},
      tabs: subItems,
    }),
  );
  const [one, two] = buttons(markup);
  assert.match(one, /data-slot="tab-count"[^>]*>5</, "SubTabs renders the shared pill");
  assert.match(two, /disabled=""/, "SubTabs honours disabled");
});

test("SubTabs keeps ariaLabel working and accepts the DOM spelling", () => {
  const legacy = render(
    h(SubTabs, { ariaLabel: "Legacy name", value: "one", onChange: () => {}, tabs: subItems }),
  );
  assert.match(legacy, /aria-label="Legacy name"/, "the existing prop keeps working");

  const dom = render(
    h(SubTabs, { "aria-label": "DOM name", value: "one", onChange: () => {}, tabs: subItems }),
  );
  assert.match(dom, /aria-label="DOM name"/, "the converged spelling is accepted too");
});
