// ui-primitives-a11y.test.mjs - the shared feedback primitives must not lie
// about their state.
//
//  1. `ErrorBox` is an assertive live region: a failure that arrives after the
//     first paint (a retry, a late rejection) is announced instead of silently
//     repainting a box the screen reader already passed.
//  2. `Notice` defaults to `neutral`. It used to default to the success green,
//     so every omitted-tone error ("the read failed", "could not save") was
//     painted as if it had worked. Success is now said explicitly.
//
// These are REAL renders through `react-dom/server`, following
// `ui-legibility.test.mjs`: `ui.tsx` is transpiled, its two runtime imports are
// pointed at the installed packages, and the a11y hooks are no-ops because
// these primitives never call them.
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

// Only `useFocusTrap`/`useScrollLock` are imported from a11y, and neither is
// called while rendering ErrorBox or Notice.
const a11yUrl = dataUrl("export function useFocusTrap() {} export function useScrollLock() {}");
// ui.tsx renders the shared tab pill from primitives/Tabs; neither ErrorBox
// nor Notice touches it, so the import only has to resolve.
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

test("ErrorBox is an assertive live region at its root", () => {
  const markup = renderToStaticMarkup(h(ui.ErrorBox, { message: "The read failed." }));
  assert.match(markup, /^<div role="alert"/, "the root element itself must carry role=alert");
});

test("ErrorBox keeps its message and actions inside the alert", () => {
  const markup = renderToStaticMarkup(
    h(ui.ErrorBox, { message: "The read failed.", onRetry: () => {}, onDismiss: () => {} }),
  );
  assert.match(markup, /The read failed\./);
  assert.match(markup, /Try again/);
  assert.match(markup, /Dismiss/);
});

test("Notice defaults to neutral, never to the success green", () => {
  const markup = renderToStaticMarkup(h(ui.Notice, { message: "Something happened." }));
  assert.match(markup, /data-notice-tone="neutral"/, "an omitted tone is a plain disclosure");
  assert.doesNotMatch(markup, /text-agent-status-online/, "success green must be opt-in");
});

test("Notice still renders success, warn and neutral when asked for each", () => {
  for (const tone of ["success", "warn", "neutral"]) {
    const markup = renderToStaticMarkup(h(ui.Notice, { message: "x", tone }));
    assert.match(markup, new RegExp(`data-notice-tone="${tone}"`), `tone=${tone} must render its own state`);
  }
  assert.match(
    renderToStaticMarkup(h(ui.Notice, { message: "x", tone: "success" })),
    /text-agent-status-online/,
    "an explicit success keeps the green",
  );
});
