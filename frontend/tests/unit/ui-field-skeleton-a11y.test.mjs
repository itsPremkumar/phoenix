// ui-field-skeleton-a11y.test.mjs - Field must name one thing, SkeletonList
// must say it is loading.
//
// WHY REAL RENDERS. Both are plain markup decisions (which element is the
// label attached to, where the hint lives, what a loading region announces),
// so the test renders them through `react-dom/server` exactly as
// ui-primitives-a11y.test.mjs does: ui.tsx is transpiled, its two runtime
// imports point at the installed React and a no-op a11y stub, and the markup
// is asserted directly.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "typescript";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;
const escapeRegExp = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// Field and SkeletonList do not call the a11y hooks; the import only has to
// resolve.
const a11yUrl = dataUrl("export function useFocusTrap() {} export function useScrollLock() {}");
// ui.tsx renders the shared tab pill from primitives/Tabs; Field and
// SkeletonList never touch it, so the import only has to resolve.
const tabsUrl = dataUrl(
  "export const TAB_FOCUS = ''; export const TAB_DISABLED = ''; export function TabCount(props) { return props.count; }",
);

const uiCode = ts
  .transpileModule(read("../../src/components/ui.tsx"), {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  })
  .outputText.replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
  .replace(/from\s+"@\/lib\/a11y"/, `from "${a11yUrl}"`)
  .replace(/from\s+"\.\/primitives\/Tabs"/, `from "${tabsUrl}"`)
  .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`);

const ui = await import(dataUrl(uiCode));
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

test("Field labels a single control with htmlFor and describes it with the hint", () => {
  const markup = renderToStaticMarkup(
    h(ui.Field, { label: "Project name", hint: "Required." }, h("input", { defaultValue: "Atlas" })),
  );

  const label = markup.match(/<label\b([^>]*)>(.*?)<\/label>/);
  assert.ok(label, "Field must render a label element");
  // THE REGRESSION: the hint used to sit inside the label, so it joined the
  // accessible name ("Project name Required."). The label's whole content is
  // the label text.
  assert.equal(label[2], "Project name", "the hint must not be part of the label");

  const controlId = label[1].match(/\bfor="([^"]+)"/)?.[1];
  assert.ok(controlId, "the label must point at its control with htmlFor");

  const input = markup.match(/<input\b([^>]*)\/?>/);
  assert.ok(input, "the control must render");
  assert.match(input[1], new RegExp(`\\bid="${escapeRegExp(controlId)}"`), "the control carries the id the label names");

  const hintId = markup.match(/<span\b[^>]*\bid="([^"]+)"[^>]*>Required\.<\/span>/)?.[1];
  assert.ok(hintId, "the hint must render as a sibling with its own id");
  assert.match(
    input[1],
    new RegExp(`\\baria-describedby="${escapeRegExp(hintId)}"`),
    "the hint is the control's description, not its name",
  );
});

test("Field keeps a caller's own aria-describedby and adds the hint to it", () => {
  const markup = renderToStaticMarkup(
    h(ui.Field, { label: "Name", hint: "Short." }, h("input", { "aria-describedby": "format-note" })),
  );
  const describedBy = markup.match(/aria-describedby="([^"]+)"/)?.[1];
  assert.ok(describedBy, "the control must keep a description");
  assert.match(describedBy, /^format-note /, "the caller's description comes first");
  assert.equal(describedBy.split(" ").length, 2, "the hint is appended, not dropped");
});

test("Field does not wrap a composite in one label", () => {
  const markup = renderToStaticMarkup(
    h(
      ui.Field,
      { label: "Project folder", hint: "Optional." },
      h(
        "div",
        { className: "flex gap-2" },
        h("input", { "aria-label": "Folder path" }),
        h("button", { type: "button" }, "Browse"),
      ),
    ),
  );

  const label = markup.match(/<label\b([^>]*)>(.*?)<\/label>/);
  assert.ok(label, "Field must still render a visible label");
  assert.doesNotMatch(label[1], /\bfor=/, "a composite has no single control to point at");
  assert.match(markup, /<div role="group"/, "the composite is a named group");
  assert.match(markup, /aria-labelledby="[^"]+"/, "the group is named by the label");
  assert.match(markup, /aria-describedby="[^"]+"/, "the group is described by the hint");
  // The wrapper was the only child, and it must not have been cloned into a
  // pretend control: no id on the div that holds the input and button.
  assert.doesNotMatch(markup, /<div class="flex gap-2"[^>]*\bid=/, "a wrapper is not a control");
});

test("SkeletonList announces what is loading instead of pulsing silently", () => {
  const markup = renderToStaticMarkup(h(ui.SkeletonList, { rows: 2, what: "conversations" }));
  assert.match(markup, /^<div role="status"/, "the root is a status region");
  assert.match(markup, /aria-live="polite"/);
  assert.match(markup, /aria-busy="true"/);
  assert.match(markup, /Reading conversations…/, "the region names what is being read");
  assert.match(markup, /data-loading-what="conversations"/);
  assert.equal(markup.match(/animate-pulse/g)?.length, 2, "the requested number of rows still renders");
});

test("SkeletonList defaults to a named read rather than silence", () => {
  const markup = renderToStaticMarkup(h(ui.SkeletonList, {}));
  assert.match(markup, /Reading content…/);
  assert.equal(markup.match(/animate-pulse/g)?.length, 4, "the default row count is unchanged");
});
