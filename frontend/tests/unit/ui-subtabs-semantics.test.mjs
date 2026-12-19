// ui-subtabs-semantics.test.mjs - SubTabs is a tab strip, not a row of buttons.
//
// The shared `SubTabs` primitive rendered plain <button>s: no tablist, no tab
// role, no selected state for assistive tech (the active tab was conveyed by
// background colour alone). The component is transpiled and rendered through
// react-dom/server here, so the assertions read the real emitted markup.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");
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

// ui.tsx imports browser focus/scroll hooks; this test only renders markup, so
// explicit no-op hooks keep the alias resolvable from inside a data: module.
const a11yUrl = dataUrl(
  "export function useFocusTrap() {} export function useScrollLock() {}",
);
// ui.tsx also renders the shared tab pill, so primitives/Tabs is loaded too.
const utilsUrl = dataUrl(
  'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
);
const tabsUrl = dataUrl(
  transpile(read("../../src/components/primitives/Tabs.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);
const uiUrl = dataUrl(
  transpile(read("../../src/components/ui.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/a11y"/, `from "${a11yUrl}"`)
    .replace(/from\s+"\.\/primitives\/Tabs"/, `from "${tabsUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);

const { SubTabs, nextSubTabId, subTabIds } = await import(uiUrl);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

const tabs = [
  { id: "proposals", label: "Proposals" },
  { id: "authoring", label: "Authoring" },
];

const markup = renderToStaticMarkup(
  h(SubTabs, {
    id: "workshop",
    value: "proposals",
    onChange: () => {},
    ariaLabel: "Workshop view",
    tabs,
  }),
);

test("SubTabs is an ARIA tablist with a name", () => {
  assert.match(markup, /role="tablist"/, "the strip declares the tablist role");
  assert.match(markup, /aria-label="Workshop view"/, "the tablist is named");
});

test("every SubTab is a tab and the active one is announced", () => {
  const buttons = [
    ...markup.matchAll(/<button\b[^>]*>[\s\S]*?<\/button>/g),
  ].map((match) => match[0]);
  assert.equal(buttons.length, 2, "both tabs render");
  for (const button of buttons) {
    assert.match(button, /role="tab"/, "each control is a tab");
  }
  assert.match(buttons[0], /aria-selected="true"/, "the active tab is selected");
  assert.match(buttons[1], /aria-selected="false"/, "an inactive tab is not");
  assert.match(buttons[0], /Proposals/);
  assert.match(buttons[1], /Authoring/);
});

test("each tab has an id and controls the panel region", () => {
  const ids = subTabIds("workshop", "proposals");
  assert.deepEqual(ids, { tab: "workshop-tab-proposals", panel: "workshop-panel" });
  assert.match(markup, /id="workshop-tab-proposals"/, "the tab is addressable");
  assert.match(markup, /id="workshop-tab-authoring"/, "every tab has an id");
  assert.equal(
    [...markup.matchAll(/aria-controls="workshop-panel"/g)].length,
    2,
    "every tab points at the panel region it drives",
  );
});

test("the strip has exactly one roving tab stop", () => {
  const stops = [
    ...markup.matchAll(/<button\b[^>]*\btabindex="(-?\d+)"[^>]*>/g),
  ].map((match) => match[1]);
  assert.deepEqual(stops, ["0", "-1"], "only the active tab is in the Tab order");
});

test("arrow keys wrap and Home/End jump within the strip", () => {
  assert.equal(nextSubTabId(tabs, "proposals", "ArrowRight"), "authoring");
  assert.equal(nextSubTabId(tabs, "authoring", "ArrowRight"), "proposals", "ArrowRight wraps");
  assert.equal(nextSubTabId(tabs, "proposals", "ArrowLeft"), "authoring", "ArrowLeft wraps");
  assert.equal(nextSubTabId(tabs, "authoring", "Home"), "proposals");
  assert.equal(nextSubTabId(tabs, "proposals", "End"), "authoring");
  assert.equal(nextSubTabId(tabs, "proposals", "Enter"), null, "other keys are not hijacked");
  assert.equal(nextSubTabId([], "proposals", "ArrowRight"), null, "an empty strip has nowhere to go");
});
