// ui-section-heading.test.mjs - one page root, one h1.
//
// `Section` always emitted an h2 while `PageHeader` and the unused `ViewPage`
// emitted an h1, so a page built from `Section` (the dashboard) had no top-level
// heading at all. `Section` now takes an explicit heading level - default 2,
// because a section inside a page is not the page - and the dead `ViewPage`
// shell is gone rather than left as a third, unreachable opinion.
import assert from "node:assert/strict";
import test from "node:test";
import { makeTranspiledModuleHarness, resolvePackageUrl } from "./transpiled-module-harness.mjs";

const SRC = new URL("../../src/", import.meta.url);
const harness = makeTranspiledModuleHarness(SRC, "ui-section-heading");
const { read } = harness;
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;
const reactUrl = resolvePackageUrl("react");
const jsxRuntimeUrl = resolvePackageUrl("react/jsx-runtime");

// ui.tsx imports browser focus/scroll hooks; this test only renders markup, so
// explicit no-op hooks keep the alias resolvable from inside a data: module.
const a11yUrl = dataUrl("export function useFocusTrap() {} export function useScrollLock() {}");
// ui.tsx renders the shared tab pill, so primitives/Tabs is loaded too.
const utilsUrl = dataUrl(
  'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
);
const tabsUrl = harness.emit(
  "tabs",
  harness.compile("components/primitives/Tabs.tsx", {
    jsx: true,
    specifiers: {
      react: reactUrl,
      "@/lib/utils": utilsUrl,
      "react/jsx-runtime": jsxRuntimeUrl,
    },
  }),
);
const uiUrl = harness.emit(
  "ui",
  harness.compile("components/ui.tsx", {
    jsx: true,
    specifiers: {
      react: reactUrl,
      "@/lib/a11y": a11yUrl,
      "./primitives/Tabs": tabsUrl,
      "react/jsx-runtime": jsxRuntimeUrl,
    },
  }),
);

const ui = await harness.loadFile("ui");
const { createElement: h } = await import(reactUrl);
const { renderToStaticMarkup } = await import(resolvePackageUrl("react-dom/server"));

test("Section is an h2 by default: it is a block inside a page, not the page", () => {
  const markup = renderToStaticMarkup(h(ui.Section, { title: "Usage" }, "body"));
  assert.match(markup, /<h2[^>]*>Usage<\/h2>/);
  assert.doesNotMatch(markup, /<h1\b/);
});

test("Section emits the page h1 when it is explicitly the page root", () => {
  const markup = renderToStaticMarkup(h(ui.Section, { title: "Usage", headingLevel: 1 }, "body"));
  assert.match(markup, /<h1[^>]*>Usage<\/h1>/);
  assert.doesNotMatch(markup, /<h2\b/, "one heading per title, not both");
});

test("the dashboard's root Section is the page h1, and only the root", () => {
  // The usage page renders nothing above its Section, so that Section is the
  // page and must opt into the h1. Nested Sections keep the h2 default; the
  // dashboard currently has a single Section, so one opt-in is the whole rule.
  const src = read("components/sections/DashboardSection.tsx");
  assert.ok((src.match(/<Section\b/g) ?? []).length > 0, "the dashboard renders a Section");
  assert.equal(
    (src.match(/headingLevel=\{1\}/g) ?? []).length,
    1,
    "exactly one Section opts into the page h1",
  );
  assert.match(
    src.slice(src.indexOf("<Section")),
    /^<Section\b[\s\S]{0,400}?headingLevel=\{1\}/,
    "the h1 belongs to the dashboard's root Section, not a nested one",
  );
});

test("the unused ViewPage shell is gone, not a third heading opinion", () => {
  assert.equal(ui.ViewPage, undefined);
  assert.doesNotMatch(read("components/ui.tsx"), /export function ViewPage\b/);
});
