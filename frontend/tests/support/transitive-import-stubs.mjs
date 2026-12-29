/**
 * Shared stubs for the transitive imports of lib modules under unit test.
 *
 * W2 made `http.ts` a configured `createApiClient` and moved envelope helpers
 * into `api-envelope.ts`. A test loader that rewires only `./http` now leaves
 * `./api-client`, `./api-envelope`, `./sse-channel`, etc. unresolvable inside a
 * `data:` URL, and a CommonJS loader that asserts a single dependency rejects
 * them. Every one of those modules is a real, importable `src/lib/*.ts` file,
 * so the faithful stub is the module itself: transpile its real source and
 * point its own relative imports at the same helper. This keeps each test's
 * own stub (the recording `./http`, the queued `./api-client`) in charge of the
 * behaviour it asserts, while every other transitive import behaves exactly
 * as production does.
 *
 * A new `./whatever` import in a lib module needs no per-test edit: if
 * `src/lib/whatever.ts` exists it is stubbed here automatically. The coverage
 * test (`tests/unit/transitive-import-stubs.test.mjs`) pins that every import
 * of every updated module resolves through this map.
 */
import { existsSync, readFileSync } from "node:fs";
import ts from "@typescript/typescript6";

const LIB = new URL("../../src/lib/", import.meta.url);
const esmUrls = new Map();
const cjsModules = new Map();
const nativeFetch = globalThis.fetch;

/** Modules whose test loaders were updated to use this helper. */
export const UPDATED_MODULES = [
  "api",
  "apex",
  "benchmarks",
  "bots",
  "channels",
  "completion",
  "company",
  "evolution",
  "external-alpha",
  "files",
  "harness-lab",
  "http",
  "inbox",
  "comm",
  "teamops",
  "integration",
  "intelligence",
  "memory",
  "mods",
  "notifications",
  "overview",
  "policy",
  "preferences",
  "side-effects",
  "supervision",
  "systemMonitor",
  "workforce",
  "workshop",
];

export const libSource = (name) => readFileSync(new URL(`${name}.ts`, LIB), "utf8");

/** Does a real lib module exist for this (possibly `./`-prefixed) specifier? */
export function hasStub(specifier) {
  const name = String(specifier).replace(/^\.\//, "");
  if (!name || name.includes("..") || name.includes("\\")) return false;
  return existsSync(new URL(`${name}.ts`, LIB));
}

const toDataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
const transpile = (source, module) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module },
  }).outputText;

/** All relative `from "./x"` specifiers of a source string (unique, in order). */
export function relativeLibImports(source) {
  const found = new Set();
  for (const match of source.matchAll(/from\s+"(\.\/[\w/-]+)"/g)) found.add(match[1]);
  return [...found];
}

/**
 * Point every resolvable relative lib import at this helper's real-module URL,
 * except for specifiers the caller overrides with its own recording stub.
 */
export function rewriteLibImports(code, overrides = {}) {
  return code.replace(/from\s+"(\.\/[\w/-]+)"/g, (whole, specifier) => {
    if (Object.hasOwn(overrides, specifier)) return `from "${overrides[specifier]}"`;
    return hasStub(specifier) ? `from "${stubModuleUrl(specifier)}"` : whole;
  });
}

/** ESM data URL for a real lib module, with its own lib imports rewritten. */
export function stubModuleUrl(specifier) {
  const name = String(specifier).replace(/^\.\//, "");
  if (!hasStub(name)) throw new Error(`No lib stub for ${specifier}`);
  if (!esmUrls.has(name)) {
    // Cache a placeholder before recursing: http -> api-client -> ...
    const url = toDataUrl("");
    esmUrls.set(name, url);
    esmUrls.set(
      name,
      toDataUrl(rewriteLibImports(transpile(libSource(name), ts.ModuleKind.ESNext))),
    );
  }
  return esmUrls.get(name);
}

/** CommonJS exports for a real lib module, for `new Function(..., require)` loaders. */
export function stubModuleExports(specifier) {
  const name = String(specifier).replace(/^\.\//, "");
  if (!hasStub(name)) throw new Error(`No lib stub for ${specifier}`);
  if (!cjsModules.has(name)) {
    const exports = {};
    const module = { exports };
    const compiled = rewriteLibImports(transpile(libSource(name), ts.ModuleKind.CommonJS));
    new Function("exports", "module", "require", compiled)(exports, module, requireStub());
    cjsModules.set(name, module.exports);
  }
  return cjsModules.get(name);
}

/** Instantiate a TypeScript source string as CommonJS with strict lib imports. */
export function instantiateCommonJsSource(source, dependencies = {}) {
  const exports = {};
  const module = { exports };
  const compiled = transpile(source, ts.ModuleKind.CommonJS);
  const resolveDependency =
    typeof dependencies === "function" ? dependencies : requireStub(dependencies);
  new Function("exports", "module", "require", compiled)(exports, module, resolveDependency);
  return module.exports;
}

/** Read a repository-relative source file and instantiate it as CommonJS. */
export function instantiateCommonJsFile(relative, baseUrl, dependencies = {}) {
  const source = readFileSync(new URL(relative, baseUrl), "utf8");
  return instantiateCommonJsSource(source, dependencies);
}

/**
 * A `require` implementation for CommonJS loaders: caller-supplied stubs win,
 * every other real lib import comes from this helper, and an unknown specifier
 * fails loudly rather than silently becoming `{}` (which used to turn a new
 * dependency into a `TypeError` far from its cause).
 */
export function requireStub(overrides = {}) {
  return (specifier) => {
    if (Object.hasOwn(overrides, specifier)) return overrides[specifier];
    if (hasStub(specifier)) return stubModuleExports(specifier);
    throw new Error(
      `Unexpected dependency ${JSON.stringify(specifier)}: add a faithful stub to transitive-import-stubs.mjs`,
    );
  };
}

/**
 * `http.ts` now runs the real `createApiClient`, which reads the browser fetch
 * hook per request. Installing `globalThis.fetch` (rather than passing a
 * `fetch` option to a separate `apiFetch` instance) keeps the full `/api/...`
 * URL that the route assertions pin and exercises the same request init the
 * production transport builds.
 */
export function installFetchTransport(respond) {
  globalThis.fetch = (url, init) => respond(url, init);
}

export function restoreFetchTransport() {
  globalThis.fetch = nativeFetch;
}

/**
 * Source for the `configuredFetchWithTimeout` export that `api.ts` now imports.
 * api-client stubs in older tests only supplied `apiFetch`; a missing export
 * made the whole module fail to link. This mirrors the real 30s/32s policy:
 * an aborted deadline reports `ApiClientError("timeout")` with the combined
 * sentence, so `api.ts` can still emit its published ApiRequestTimeoutError.
 */
export const CONFIGURED_FETCH_WITH_TIMEOUT_STUB = `
export function configuredFetchWithTimeout(options = {}) {
  const primaryMs = options.timeoutMs ?? 30_000;
  const retryMs = options.retryTimeoutMs ?? 2_000;
  const sentence = (ms) => \`Request timed out after \${Math.round(ms / 1000)} seconds.\`;
  const attempt = (ms, text) => async (path, init = {}) => {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), ms);
    try {
      return await apiFetch(path, { ...init, signal: controller.signal });
    } catch (error) {
      if (error && error.name === "ApiRequestTimeoutError") throw error;
      if (controller.signal.aborted || (error && error.message === "aborted")) {
        throw new ApiClientError("timeout", 0, text);
      }
      throw error;
    } finally {
      clearTimeout(timer);
    }
  };
  const primary = attempt(primaryMs, sentence(primaryMs));
  // The second window is retryMs long; only its sentence names the combined
  // ceiling (30s + 2s = "32 seconds"), exactly as api-client.ts does.
  const retry = retryMs > 0 ? attempt(retryMs, sentence(primaryMs + retryMs)) : null;
  return async (path, init = {}, timeoutOverrideMs) => {
    const firstMs = typeof timeoutOverrideMs === "number" && timeoutOverrideMs > 0 ? timeoutOverrideMs : primaryMs;
    const first = firstMs === primaryMs ? primary : attempt(firstMs, sentence(firstMs));
    try {
      return await first(path, init);
    } catch (error) {
      if (retry && error instanceof ApiClientError && error.kind === "timeout") return retry(path, init);
      throw error;
    }
  };
}
`;
