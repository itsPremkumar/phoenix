import { createRequire } from "node:module";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);

export const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
export const jsxRuntime = {
  react: resolveUrl("react"),
  "react/jsx-runtime": resolveUrl("react/jsx-runtime"),
};

/**
 * Temp-dir transpile harness for the run-inspector unit suites.
 *
 * Modules are written to a per-suite temp directory and imported as real files,
 * not as nested `data:` URLs: the inspector graph stacks several modules deep
 * and that nesting does not survive the data-URL scheme. Relative specifiers are
 * rewritten to sibling files, so Node resolves the graph as it would for the app.
 */
export function makeHarness(baseUrl, outName) {
  const read = (relative) => readFileSync(new URL(relative, baseUrl), "utf8");
  const OUT_DIR = join(tmpdir(), `${outName}-${process.pid}`);
  mkdirSync(OUT_DIR, { recursive: true });

  /** Transpile a repo source file, rewriting its specifiers to real modules. */
  function compile(relative, { jsx = false, specifiers = {} } = {}) {
    let code = ts.transpileModule(read(relative), {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
        jsx: jsx ? ts.JsxEmit.ReactJSX : undefined,
      },
    }).outputText;
    for (const [from, to] of Object.entries(specifiers)) {
      code = code.replace(
        new RegExp(`(from\\s+)"${from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}"`, "g"),
        `$1"${to}"`,
      );
    }
    return code;
  }

  /** Write a transpiled module next to its siblings and return its file URL. */
  function emit(name, code) {
    writeFileSync(join(OUT_DIR, `${name}.mjs`), code, "utf8");
    // Absolute file URL: a relative `../../src/lib/...` only resolves when the OS
    // temp dir happens to sit two levels below `frontend/`.
    return pathToFileURL(join(OUT_DIR, `${name}.mjs`)).href;
  }

  const loadFile = (name) => import(pathToFileURL(join(OUT_DIR, `${name}.mjs`)).href);

  return { read, compile, emit, loadFile };
}

/** Route a stub by path suffix; anything else fails loudly. */
export function makeRoute(setHttpHandler) {
  return (table) => {
    const calls = [];
    setHttpHandler((path, method) => {
      calls.push(`${method} ${path}`);
      for (const [suffix, value] of Object.entries(table)) {
        if (path.endsWith(suffix)) return typeof value === "function" ? value(path) : value;
      }
      throw new Error(`unexpected request: ${method} ${path}`);
    });
    return calls;
  };
}

// Mirrors `api-client.ts`: a non-2xx becomes an error carrying the Gateway's
// own `detail`, so assertions test the real failure surface.
export const HTTP_STUB = `
let handler = (path) => { throw new Error("no stub response configured for " + path); };
export function setHttpHandler(fn) { handler = fn; }
export function setHttpFailure(status, detail) {
  handler = () => { throw new ApiError(status, "Request failed (HTTP " + status + ")." + (detail ? " " + detail : "")); };
}
export async function get(path) { return handler(path, "GET", undefined); }
export async function send(path, method, payload) { return handler(path, method, payload); }
export class ApiError extends Error {
  constructor(status, message) { super(message); this.status = status; }
}
export function errMsg(err) { return err instanceof Error ? err.message : "Something went wrong."; }
export function pick(obj, keys, fallback) {
  if (obj && typeof obj === "object") {
    for (const k of keys) { if (obj[k] !== undefined && obj[k] !== null) return obj[k]; }
  }
  return fallback;
}
export function asList(body, keys) {
  if (Array.isArray(body)) return body;
  for (const k of keys) { if (body && typeof body === "object" && Array.isArray(body[k])) return body[k]; }
  return [];
}
export const DEFAULT_TIMEOUT_MS = 60000;
export const GATEWAY_BASE = "/api";
`;

// UI primitives import browser focus/scroll helpers. Server-rendered markup
// tests do not exercise those effects, so emit explicit no-op hooks rather
// than leaving the `@/lib/a11y` alias unresolved.
export const A11Y_STUB = `export function useFocusTrap() {} export function useScrollLock() {}`;

export const TABS_STUB = `export const TAB_FOCUS = ""; export const TAB_DISABLED = ""; export function TabCount(props) { return props.count; }`;

// Stand-in for the `@/components/patterns` barrel. Renders the slots the
// inspector passes so rendered assertions can still see them.
export const PATTERNS_STUB = `
const el = (type, props) => ({ $$typeof: Symbol.for("react.transitional.element"), type, key: null, ref: null, props, _owner: null });
export function PageHeader(props) {
  return el("header", { "data-stub": "page-header", children: [props.title, props.description, props.badge, props.actions, props.tabs] });
}
export function PageTabs(props) {
  return el("div", {
    role: "tablist",
    "aria-label": props["aria-label"],
    "data-items": props.items.map((item) => item.label).join("|"),
    "data-value": props.value,
    children: props.items.map((item) => el("button", { key: item.id, type: "button", role: "tab", "aria-selected": item.id === props.value, children: item.label })),
  });
}
export function pageTabIds(base, id) {
  return { tab: base + "-tab-" + id, panel: base + "-panel-" + id };
}
export function StateBoundary(props) {
  if (props.error !== null && props.error !== undefined) return el("div", { role: "alert", "data-state": "error", children: props.error });
  if (props.loading) return el("div", { "data-state": "loading", "aria-busy": "true", children: props.skeleton ?? null });
  if (props.empty) return el("div", { "data-state": "empty", children: props.emptyState ?? null });
  return el("div", { "data-state": "ready", children: props.children });
}
export function SettingsCard(props) {
  return el("section", { "data-stub": "settings-card", children: [props.title, props.description, props.footer, props.children] });
}
`;
