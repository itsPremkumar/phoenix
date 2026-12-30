import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";
import { lucideReactUrl } from "./lucide-entry.mjs";

const urls = new Map();

const transpile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText;

const toDataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;

/** Fresh globals for module tests that must never reach the browser transport. */
export function createNoNetworkTestGlobals() {
  return {
    process: { env: {} },
    console: { error: () => {} },
    fetch: () => {
      throw new Error("Raw fetch must not be used");
    },
  };
}

/** Shared file, package-resolution and ESM transpile helpers for inline tests. */
export function createInlineTestModuleTools(baseUrl) {
  const require = createRequire(baseUrl);
  const read = (relative) => readFileSync(new URL(relative, baseUrl), "utf8");
  const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
  const compile = (source, compilerOptions = {}) =>
    ts.transpileModule(source, {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
        ...compilerOptions,
      },
    }).outputText;

  const importCode = (code) => import(toDataUrl(code));

  return { dataUrl: toDataUrl, importCode, read, resolveUrl, transpile: compile };
}

/**
 * Wrap stub source text as a `data:` module URL, using the same transpile and
 * base64 encoding `moduleUrl` applies to real lib modules. Deterministic:
 * the same source always yields the same URL, hence the same module instance.
 */
export function stubUrl(source) {
  return toDataUrl(transpile(source));
}

/** Shared browser-event behavior for server-backed preference adapter stubs. */
export function preferenceWriteFailureStubSource() {
  return `
export function reportPreferenceWriteFailure(eventName, error, details) {
  if (typeof window === "undefined") return;
  const reason = error instanceof Error && error.message
    ? error.message
    : String(error) || "the Gateway refused the write";
  window.dispatchEvent(new CustomEvent(eventName, { detail: { ...details, reason } }));
}
`;
}

/**
 * Stub for the initial-load hook in server-rendered component tests.
 * `useEffect` never runs during server rendering, so these suites need only a
 * resolvable export while preserving the component's initial markup.
 */
export function initialLoadStubUrl() {
  return stubUrl("export function useInitialLoad() {}");
}

/** Load a real component hook while resolving React for a `data:` module. */
function componentHookUrl(name, reactUrl) {
  const source = readFileSync(
    new URL(`../../src/components/hooks/${name}.ts`, import.meta.url),
    "utf8",
  );
  return toDataUrl(transpile(source).replace(/from\s+"react"/g, `from "${reactUrl}"`));
}

export function pendingFeedbackModuleUrl(reactUrl) {
  return componentHookUrl("use-pending-feedback", reactUrl);
}

export function readMutationFeedbackModuleUrl(reactUrl) {
  return componentHookUrl("use-read-mutation-feedback", reactUrl);
}

/** A stub value is either a ready `data:` URL or stub source text to wrap. */
function resolveStub(value) {
  if (typeof value !== "string") {
    throw new TypeError(`moduleUrl stub values must be strings, got ${typeof value}`);
  }
  return value.startsWith("data:") ? value : stubUrl(value);
}

const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Rewrite listed static import specifiers and report any that were absent. */
export function rewriteModuleImports(source, replacements) {
  const unmatched = [];
  for (const [specifier, url] of Object.entries(replacements)) {
    let matched = false;
    const pattern = new RegExp(`from\\s*["']${escapeRegExp(specifier)}["']`, "g");
    source = source.replace(pattern, () => {
      matched = true;
      return `from "${url}"`;
    });
    if (!matched) unmatched.push(specifier);
  }
  return { source, unmatched };
}

/** Compile a real JSX component after rewiring its declared module imports. */
export function transpiledJsxModuleUrl(baseUrl, relative, stubs, jsxRuntimeStubUrl) {
  const tools = createInlineTestModuleTools(baseUrl);
  const { source, unmatched } = rewriteModuleImports(tools.read(relative), stubs);
  if (unmatched.length > 0) {
    throw new Error(`${relative} no longer imports ${unmatched[0]}`);
  }
  const code = tools.transpile(source, { jsx: ts.JsxEmit.ReactJSX });
  const linked = code.replace(/from\s*["']react\/jsx-runtime["']/g, `from "${jsxRuntimeStubUrl}"`);
  return tools.dataUrl(linked);
}

/**
 * Shared controllable `./http` stub for the client tests.
 *
 * The loaders this serves (workflows, goals, network, tasks, teamops, ...)
 * all carried the same hand-copied stub: a handler the test installs with
 * `setHttpHandler(fn)`, `get`/`send` delegating to it as
 * `handler(path, method, payload, timeoutMs)`, and faithful `pick`/`asList`
 * envelope helpers. This stub exports that whole surface — plus the
 * `setHandler` spelling the arena/subagent loaders use, `errMsg`, `ApiError`,
 * `DEFAULT_TIMEOUT_MS` and `GATEWAY_BASE` for the modules that import them —
 * so one instance serves every client whose `./http` imports are among them.
 * ESM named-import strictness means a name the stub lacks fails the import,
 * so the superset is deliberate; `extraExports` (extra stub source text,
 * appended verbatim) covers a module needing a name outside the core surface.
 *
 * The handler default throws: a call made before the test installs a handler
 * is a test bug and must say so, not silently resolve to a fabricated value.
 * `errMsg` is the simplified stub version the client loaders carried (the
 * real `http.ts` paraphrases 401/403/404 `ApiError`s); clients that assert
 * those sentences load the real `http` module instead.
 *
 * Usage mirrors the loaders it serves — the test imports the same URL the
 * module under test was rewired to, so both share one handler:
 *
 *   const httpUrl = controllableHttpStubUrl();
 *   const client = await import(moduleUrl("workflows", { stubs: { "./http": httpUrl } }));
 *   const { setHttpHandler } = await import(httpUrl);
 */
export function controllableHttpStubUrl(extraExports = "") {
  const source = `
let handler = (path, method, payload) => { throw new Error("no stub response configured"); };
export function setHttpHandler(fn) { handler = fn; }
export function setHandler(fn) { handler = fn; }
export async function get(path, timeoutMs) { return handler(path, "GET", undefined, timeoutMs); }
export async function send(path, method, payload, timeoutMs) { return handler(path, method, payload, timeoutMs); }
export function pick(obj, keys, fallback) {
  if (obj && typeof obj === "object") {
    for (const k of keys) { if (obj[k] !== undefined && obj[k] !== null) return obj[k]; }
  }
  return fallback;
}
export function asList(body, keys) {
  if (Array.isArray(body)) return body;
  for (const k of keys) {
    if (body && typeof body === "object" && Array.isArray(body[k])) return body[k];
  }
  return [];
}
export function errMsg(err) { return err instanceof Error ? err.message : "Something went wrong."; }
export class ApiError extends Error {
  constructor(status, message) { super(message); this.status = status; }
}
export const DEFAULT_TIMEOUT_MS = 60000;
export const GATEWAY_BASE = "/api";
${extraExports}
`;
  return stubUrl(source);
}

/** Short alias for `controllableHttpStubUrl` — the same shared stub instance. */
export function controllableStub(extraExports = "") {
  return controllableHttpStubUrl(extraExports);
}

/**
 * Faithful stand-in for `@/components/primitives/overlays/ConfirmDialog`.
 *
 * Section loaders transpile components into `data:` modules, which cannot
 * resolve the app's `@/` path alias. The real dialog reaches through `Dialog`
 * into `react-dom` and the browser focus/scroll hooks, none of which a static
 * server render exercises. This keeps the exact props contract and renders the
 * same operator-visible claims when open: title, optional description, and the
 * cancel/confirm actions with their labels. `reactUrl` must be the resolved
 * react module URL, because a `data:` module cannot resolve a bare specifier.
 */
export function confirmDialogStubUrl(reactUrl) {
  return stubUrl(`
import * as React from ${JSON.stringify(reactUrl)};
export function ConfirmDialog(props) {
  if (!props.open) return null;
  const {
    onCancel,
    onConfirm,
    title,
    description,
    confirmLabel = "Confirm",
    cancelLabel = "Cancel",
    destructive = false,
  } = props;
  return React.createElement(
    "div",
    { role: "dialog", "aria-modal": "true" },
    React.createElement("h2", null, title),
    description === undefined ? null : React.createElement("p", null, description),
    React.createElement(
      "div",
      { "data-slot": "confirm-dialog-actions" },
      React.createElement("button", { type: "button", onClick: onCancel }, cancelLabel),
      React.createElement(
        "button",
        { type: "button", "data-destructive": destructive || undefined, onClick: () => void onConfirm() },
        confirmLabel,
      ),
    ),
  );
}
export function PendingActionDialog(props) {
  const pending = props.pending;
  return React.createElement(ConfirmDialog, {
    open: pending !== null,
    onCancel: props.onClose,
    onConfirm: async () => {
      if (!pending) return;
      await pending.run();
      props.onClose();
    },
    title: pending?.title ?? "",
    ...(pending?.description === undefined ? {} : { description: pending.description }),
    confirmLabel: pending?.confirmLabel ?? "Confirm",
    destructive: props.forceDestructive === true || pending?.destructive === true,
  });
}
`);
}

/**
 * Transpiled `data:` URL for a `src/lib` module.
 *
 * `options.stubs` maps an import specifier exactly as written in the module
 * (usually `"./http"`) to a replacement: a `data:` URL used verbatim, or stub
 * source text, which is wrapped with `stubUrl`. Stubs are applied to the
 * named module's own imports before the built-in rewrites below, so a stub
 * wins over the real dependency; they are not propagated into dependencies
 * the loader resolves itself. The cache key includes the resolved stubs, so
 * a stubbed load never poisons the plain one-argument load (or vice versa),
 * and a stub specifier the module never imports throws instead of silently
 * falling through to the real module.
 */
export function moduleUrl(name, options = {}) {
  const stubs = options?.stubs ?? {};
  if (typeof stubs !== "object" || stubs === null || Array.isArray(stubs)) {
    throw new TypeError(
      "moduleUrl options.stubs must be an object mapping specifiers to stub URLs or stub source",
    );
  }
  const stubEntries = Object.entries(stubs).map(([specifier, value]) => [
    specifier,
    resolveStub(value),
  ]);
  const cacheKey = stubEntries.length ? `${name}\0${JSON.stringify(stubEntries)}` : name;
  if (urls.has(cacheKey)) return urls.get(cacheKey);
  let source = readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8");
  const { source: rewrittenSource, unmatched } = rewriteModuleImports(
    source,
    Object.fromEntries(stubEntries),
  );
  if (unmatched.length > 0) {
    throw new Error(
      `moduleUrl("${name}"): stub for ${JSON.stringify(unmatched[0])} never matched an import in src/lib/${name}.ts — ` +
        "stubs are keyed by the specifier exactly as written in the module",
    );
  }
  source = rewrittenSource;

  // Pure modules with no imports are loaded directly; modules whose relative
  // imports must resolve to the transpiled form get rewritten. A type-only
  // `import type` erases during transpile, so `@/types/chat` needs no entry
  // here — it never survives into the emitted JavaScript.
  source = source.replace(
    /from "\.\/(api-client|api-envelope|abortable-delay|coerce|dummy-url|group-rooms|project-inspector|project-thread-pagination|query-params|scalar-value|sanitize-sensitive-value|sentinel-signal|stable-hash|sse-lines|sse-reducer|http|chat-support-id|preferences|reasoning-effort|time|phoenix\/endpoints)"/g,
    (_, dependency) => `from "${moduleUrl(dependency)}"`,
  );
  // Generated protocol constants are a real value import from the config-driven
  // module; resolve it to its transpiled data URL like any other dependency.
  source = source.replace(
    /from "@\/lib\/generated\/protocol"/g,
    () => `from "${moduleUrl("generated/protocol")}"`,
  );
  if (name === "ui-catalog") {
    source = source.replace(/from "lucide-react"/g, () => `from "${lucideReactUrl}"`);
  }
  const url = toDataUrl(transpile(source));
  urls.set(cacheKey, url);
  return url;
}

const IDENTIFIER = /^[A-Za-z_$][\w$]*$/;
const RESERVED_GLOBAL_NAMES = new Set(["require", "module", "exports"]);

/**
 * Evaluate a `src/lib` module as CommonJS, the way the bespoke
 * `new Function("exports", "require", ...)` loaders do.
 *
 * `options.require` is either an object mapping an import specifier exactly as
 * written in the module to the value `require` returns, or a function with that
 * job (for example `requireStub` from `transitive-import-stubs.mjs`). An
 * unmapped specifier throws with the module and specifier named instead of
 * silently returning `{}` and failing later as an unrelated TypeError.
 *
 * `options.globals` maps free-variable names (`process`, `console`, `fetch`,
 * ...) to values injected as extra parameters. Values stay live, so a test can
 * hand over a recording function or a stub object; nothing is serialized.
 *
 * Each call evaluates a fresh instance and returns its `module.exports`.
 * Unlike `moduleUrl`, nothing is cached, because the CJS suites assert on
 * per-instance state.
 */
export function commonJsModule(name, options = {}) {
  const requires = options?.require ?? {};
  const globals = options?.globals ?? {};
  const isPlainObject = (value) =>
    typeof value === "object" && value !== null && !Array.isArray(value);
  if (!isPlainObject(requires) && typeof requires !== "function") {
    throw new TypeError(
      "commonJsModule options.require must be an object mapping specifiers to values, or a require function",
    );
  }
  if (!isPlainObject(globals)) {
    throw new TypeError(
      "commonJsModule options.globals must be an object mapping free-variable names to values",
    );
  }
  const globalNames = Object.keys(globals);
  for (const key of globalNames) {
    if (!IDENTIFIER.test(key) || RESERVED_GLOBAL_NAMES.has(key)) {
      throw new TypeError(
        `commonJsModule options.globals: ${JSON.stringify(key)} is not an injectable identifier`,
      );
    }
  }
  const source = readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8");
  const compiled = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const requireFn =
    typeof requires === "function"
      ? requires
      : (specifier) => {
          if (Object.hasOwn(requires, specifier)) return requires[specifier];
          throw new Error(
            `commonJsModule("${name}"): no require stub for ${JSON.stringify(specifier)}`,
          );
        };
  const module = { exports: {} };
  const evaluate = new Function("require", "module", "exports", ...globalNames, compiled);
  evaluate(requireFn, module, module.exports, ...globalNames.map((key) => globals[key]));
  return module.exports;
}

/** The transpiled presentation-catalog module, resolvable from nested data URLs. */
export function uiCatalogUrl() {
  return moduleUrl("ui-catalog");
}
