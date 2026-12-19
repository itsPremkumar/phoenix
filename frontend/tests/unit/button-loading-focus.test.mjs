// button-loading-focus.test.mjs - a busy button must not eject focus.
//
// WHY THIS EXISTS. `loading` used to set the native `disabled` attribute. A
// disabled element cannot hold focus, so submitting a form from the keyboard
// moved focus to `<body>`: the operator lost their place in the dialog the
// submit was still updating, and the next Tab restarted from the top of the
// page. The fix keeps the control focusable (`aria-disabled`) and blocks the
// activation instead. The rendered attributes are asserted through
// `react-dom/server`; the click guard is a handler, so it is pinned in source.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

const utilsUrl = dataUrl(`export const cn = (...parts) => parts.filter(Boolean).join(" ");`);
// The spinner is decoration around the state; its icon library is not under
// test here.
const iconsUrl = dataUrl(`export const Loader2 = () => null;`);

const buttonSource = read("../../src/components/primitives/Button.tsx");
const buttonCode = ts
  .transpileModule(buttonSource, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  })
  .outputText.replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
  .replace(/from\s+"lucide-react"/, `from "${iconsUrl}"`)
  .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
  .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`);

const { Button } = await import(dataUrl(buttonCode));
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

test("a loading button stays focusable and reports busy + disabled", () => {
  const markup = renderToStaticMarkup(h(Button, { loading: true }, "Save"));
  assert.doesNotMatch(markup, /\sdisabled=""/, "loading must not remove the control from the tab order");
  assert.match(markup, /aria-disabled="true"/, "inertness is still stated to assistive tech");
  assert.match(markup, /aria-busy="true"/, "the in-flight state is announced");
  assert.match(markup, /data-loading="true"/, "the state is observable without reading the spinner");
});

test("an idle button carries none of the busy attributes", () => {
  const markup = renderToStaticMarkup(h(Button, {}, "Save"));
  assert.doesNotMatch(markup, /aria-disabled/);
  assert.doesNotMatch(markup, /aria-busy/);
  assert.doesNotMatch(markup, /data-loading/);
  assert.doesNotMatch(markup, /\sdisabled=""/);
});

test("a caller's disabled prop is still native", () => {
  const markup = renderToStaticMarkup(h(Button, { disabled: true }, "Save"));
  assert.match(markup, /\sdisabled=""/, "an intentionally disabled control must really be disabled");
  assert.match(markup, /aria-disabled="true"/);
});

test("the loading click guard refuses activation before calling the caller", () => {
  // The attribute alone blocks nothing: a focused aria-disabled button still
  // dispatches click on Enter/Space.
  assert.match(
    buttonSource,
    /if \(loading\) \{\s*event\.preventDefault\(\);\s*return;\s*\}\s*onClick\?\.\(event\);/,
    "loading must swallow the activation and only then delegate",
  );
  assert.doesNotMatch(
    buttonSource,
    /disabled=\{disabled \|\| loading\}/,
    "the focus-ejecting disabled expression must stay gone",
  );
});
