import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";
import { lucideReactUrl } from "../support/lucide-entry.mjs";
import {
  initialLoadStubUrl,
  pendingFeedbackModuleUrl,
  readMutationFeedbackModuleUrl,
} from "../support/test-modules.mjs";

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
  const transpileComponent = (source) => transpile(source, { jsx: ts.JsxEmit.ReactJSX });
  /** Import a module that has ALREADY been wrapped in a data: URL by the caller. */
  const loadUrl = (url) => import(url);
  const loadCode = (code) => loadUrl(toDataUrl(code));
  const loadReactDom = async () => {
    const { createElement } = await loadUrl(resolveUrl("react"));
    const { renderToStaticMarkup } = await loadUrl(resolveUrl("react-dom/server"));
    return { createElement, renderToStaticMarkup };
  };
  const loadUiPrimitives = async ({ tabsUrl } = {}) => {
    const uiUrl = toDataUrl(
      reactRewrites(transpile(read("../../src/components/ui.tsx"), { jsx: ts.JsxEmit.ReactJSX }), {
        tabsUrl,
      }),
    );
    const ui = await loadUrl(uiUrl);
    const { createElement: h } = await loadUrl(resolveUrl("react"));
    const { renderToStaticMarkup } = await loadUrl(resolveUrl("react-dom/server"));
    return { h, renderToStaticMarkup, ui, uiUrl };
  };
  const createTabsPrimitivesUrl = () => {
    const utilsUrl = toDataUrl(
      'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
    );
    const tabsUrl = toDataUrl(
      transpile(read("../../src/components/primitives/Tabs.tsx"), { jsx: ts.JsxEmit.ReactJSX })
        .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
        .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
        .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`),
    );
    return { tabsUrl, utilsUrl };
  };
  const loadTabsPrimitives = async () => {
    const { tabsUrl, utilsUrl } = createTabsPrimitivesUrl();
    return { tabs: await loadUrl(tabsUrl), tabsUrl, utilsUrl };
  };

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
  const INITIAL_LOAD_URL = initialLoadStubUrl();
  const PENDING_FEEDBACK_URL = pendingFeedbackModuleUrl(resolveUrl("react"));
  const READ_MUTATION_FEEDBACK_URL = readMutationFeedbackModuleUrl(resolveUrl("react"));
  const SCALAR_VALUE_URL = toDataUrl(transpile(read("../../src/lib/scalar-value.ts")));
  const SECTION_HELPERS_HTTP_URL = toDataUrl(
    "export function errMsg(error) { return error instanceof Error ? error.message : String(error); }",
  );
  const SECTION_TABS_SELECTION_URL = toDataUrl(
    "export function pickSectionTab(items, id) { return items.find((item) => item.id === id)?.id ?? null; }",
  );
  const SECTION_HELPERS_URL = toDataUrl(
    transpile(read("../../src/components/sections/section-helpers.ts"))
      .replace(/from "@\/lib\/http"/g, `from "${SECTION_HELPERS_HTTP_URL}"`)
      .replace(/from "\.\/section-tabs"/g, `from "${SECTION_TABS_SELECTION_URL}"`),
  );
  const SECTION_TAB_PANEL_URL = toDataUrl(`
import { createElement } from ${JSON.stringify(resolveUrl("react"))};
export function SectionTabPanel(props) {
  return createElement("div", { role: "tabpanel", "aria-label": props.label, hidden: !props.active, className: props.className }, props.children);
}
`);
  const reactRewrites = (code, { tabsUrl = TABS_URL } = {}) =>
    code
      .replace(/from "react\/jsx-runtime"/g, `from "${resolveUrl("react/jsx-runtime")}"`)
      .replace(/from "react"/g, `from "${resolveUrl("react")}"`)
      .replace(/from "@\/lib\/a11y"/g, `from "${A11Y_URL}"`)
      .replace(/from "@\/lib\/use-notice"/g, `from "${USE_NOTICE_URL}"`)
      .replace(/from "@\/components\/hooks\/use-initial-load"/g, `from "${INITIAL_LOAD_URL}"`)
      .replace(
        /from "@\/components\/hooks\/use-pending-feedback"/g,
        `from "${PENDING_FEEDBACK_URL}"`,
      )
      .replace(
        /from "@\/components\/hooks\/use-read-mutation-feedback"/g,
        `from "${READ_MUTATION_FEEDBACK_URL}"`,
      )
      .replace(/from "@\/lib\/scalar-value"/g, `from "${SCALAR_VALUE_URL}"`)
      .replace(/from "\.\/section-helpers"/g, `from "${SECTION_HELPERS_URL}"`)
      .replace(/from "\.\/SectionTabPanel"/g, `from "${SECTION_TAB_PANEL_URL}"`)
      .replace(/from "\.\/primitives\/Tabs"/g, `from "${tabsUrl}"`);

  return {
    loadUiPrimitives,
    loadTabsPrimitives,
    createTabsPrimitivesUrl,
    require,
    resolveUrl,
    read,
    toDataUrl,
    transpile,
    transpileComponent,
    loadUrl,
    loadCode,
    loadReactDom,
    lucideUrl: lucideReactUrl,
    reactRewrites,
  };
}

/** Render harness with the real Tabs source wired once for tab-focused suites. */
export function createTabsRenderHarness(importMetaUrl) {
  const harness = createRenderHarness(importMetaUrl);
  return { ...harness, ...harness.createTabsPrimitivesUrl() };
}
