import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

const HARNESS_COMPILER_OPTIONS = {
  target: ts.ScriptTarget.ES2022,
  module: ts.ModuleKind.ESNext,
};

/**
 * Shared transpile/render harness for server-rendered frontend unit tests.
 * `importMetaUrl` must be the calling test's `import.meta.url` so relative
 * source reads resolve against that test file.
 */
export function createRenderHarness(importMetaUrl) {
  const require = createRequire(importMetaUrl);
  const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
  const read = (relative) => readFileSync(new URL(relative, importMetaUrl), "utf8");
  const toDataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
  const transpile = (source, extra = {}) =>
    ts.transpileModule(source, {
      compilerOptions: { ...HARNESS_COMPILER_OPTIONS, ...extra },
    }).outputText;
  /** Import a module that has ALREADY been wrapped in a data: URL by the caller. */
  const loadUrl = (url) => import(url);

  // UI primitives import browser focus/scroll helpers. Server-rendered section
  // tests do not exercise those effects, so supply explicit no-op hooks rather
  // than leaving the `@/lib/a11y` alias unresolved from a data-URL module.
  const A11Y_URL = toDataUrl(
    "export function useFocusTrap() {} export function useScrollLock() {}",
  );
  // The owned notice timer is a React hook; a static render harness never
  // exercises its clearing, so a no-op stub keeps the import resolvable.
  const USE_NOTICE_URL = toDataUrl(
    "export function useNoticeTimer(setNotice) { return { flash: (m) => setNotice(m), clear: () => setNotice(null) }; }",
  );
  // ui.tsx renders the shared tab pill from primitives/Tabs; this harness does
  // not exercise the strip, so the import only has to resolve.
  const TABS_URL = toDataUrl(
    "export const TAB_FOCUS = ''; export const TAB_DISABLED = ''; export function TabCount(props) { return props.count; }",
  );
  const reactRewrites = (code) =>
    code
      .replace(/from "react\/jsx-runtime"/g, `from "${resolveUrl("react/jsx-runtime")}"`)
      .replace(/from "react"/g, `from "${resolveUrl("react")}"`)
      .replace(/from "@\/lib\/a11y"/g, `from "${A11Y_URL}"`)
      .replace(/from "@\/lib\/use-notice"/g, `from "${USE_NOTICE_URL}"`)
      .replace(/from "\.\/primitives\/Tabs"/g, `from "${TABS_URL}"`);

  return { require, resolveUrl, read, toDataUrl, transpile, loadUrl, reactRewrites };
}
