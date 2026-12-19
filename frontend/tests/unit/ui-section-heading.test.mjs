// ui-section-heading.test.mjs - one page root, one h1.
//
// `Section` always emitted an h2 while `PageHeader` and the unused `ViewPage`
// emitted an h1, so a page built from `Section` (the dashboard) had no top-level
// heading at all. `Section` now takes an explicit heading level - default 2,
// because a section inside a page is not the page - and the dead `ViewPage`
// shell is gone rather than left as a third, unreachable opinion.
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
const dataUrl = (code) =>
  `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

// ui.tsx imports browser focus/scroll hooks; this test only renders markup, so
// explicit no-op hooks keep the alias resolvable from inside a data: module.
const a11yUrl = dataUrl(
  "export function useFocusTrap() {} export function useScrollLock() {}",
);
// ui.tsx renders the shared tab pill, so primitives/Tabs is loaded too.
const utilsUrl = dataUrl(
  'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
);
const tabsUrl = dataUrl(
  ts
    .transpileModule(read("components/primitives/Tabs.tsx"), {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
        jsx: ts.JsxEmit.ReactJSX,
      },
    })
    .outputText.replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);
const uiUrl = dataUrl(
  ts
    .transpileModule(read("components/ui.tsx"), {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
        jsx: ts.JsxEmit.ReactJSX,
      },
    })
    .outputText.replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/a11y"/, `from "${a11yUrl}"`)
    .replace(/from\s+"\.\/primitives\/Tabs"/, `from "${tabsUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);

const ui = await import(uiUrl);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

test("Section is an h2 by default: it is a block inside a page, not the page", () => {
  const markup = renderToStaticMarkup(h(ui.Section, { title: "Usage" }, "body"));
  assert.match(markup, /<h2[^>]*>Usage<\/h2>/);
  assert.doesNotMatch(markup, /<h1\b/);
});

test("Section emits the page h1 when it is explicitly the page root", () => {
  const markup = renderToStaticMarkup(
    h(ui.Section, { title: "Usage", headingLevel: 1 }, "body"),
  );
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
