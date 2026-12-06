/**
 * Deterministic, read-only endpoint manifest generated from axum route
 * registrations.
 *
 *   node scripts/api/endpoint-manifest.mjs            # print the manifest
 *   node scripts/api/endpoint-manifest.mjs --write    # rewrite qa/endpoint-manifest.json
 *   node scripts/api/endpoint-manifest.mjs --check    # exit 1 when the checked-in manifest is stale
 *
 * Scope: `crates/hosts/**\/src/**\/*.rs`. The scanner is deliberately a static
 * source reader, not a Rust compiler:
 *
 *  - `.route("literal" | CONST, get(..).post(..) | axum::routing::..)` calls are
 *    the endpoint bindings. Methods are read from the top level of the method
 *    router expression only, so a `.any(...)` inside a handler closure is not
 *    mistaken for a method router.
 *  - `.nest("prefix", ...)` prefixes everything registered inside the nested
 *    expression. Literal/constant prefixes are applied; dynamic prefixes are
 *    reported as unresolved.
 *  - `.merge(fn())` and `merge_route_group!("...", fn())` are followed when a
 *    nested router is a function call, so `nest("/api/gateway", commands::router())`
 *    expands to the gateway surface as well as the original commands surface.
 *  - `Router::new()` chains are understood structurally (route/nest/merge), but
 *    there is no type checking, macro expansion, feature evaluation, or control
 *    flow. Anything that cannot be resolved statically is listed in
 *    `unresolved` with its `file:line` and is never turned into a guessed path.
 *
 * The manifest is a source inventory: it proves which registrations exist in
 * source, not which ones are mounted or reachable at runtime.
 */
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { walkFiles } from "../lib/fs-walk.mjs";
import { maskRust } from "../inventory/surrealdb-audit.mjs";

export const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
export const MANIFEST_PATH = "qa/endpoint-manifest.json";
export const HOSTS_SUBDIR = "crates/hosts";

const HTTP_METHODS = new Set(["get", "post", "put", "delete", "patch", "head", "options", "any"]);
const TRANSPARENT_METHOD_CALLS = new Set([
  "fallback", "merge", "layer", "route_layer", "with_state", "method_not_allowed",
]);

// ---------------------------------------------------------------------------
// Small source-reading helpers. The mask keeps byte offsets identical while
// blanking comments and string/char contents, so structural matching never
// trips over parentheses inside a string.
// ---------------------------------------------------------------------------

function portable(root, path) {
  return relative(root, path).split(sep).join("/");
}

function lineAt(text, index) {
  return text.slice(0, index).split("\n").length;
}

function matching(mask, open, left, right) {
  let depth = 1;
  for (let index = open + 1; index < mask.length; index++) {
    if (mask[index] === left) depth++;
    else if (mask[index] === right && --depth === 0) return index;
  }
  return null;
}

/** Split mask[start, end) on top-level commas, returning [from, to) ranges. */
function splitTopLevel(mask, start, end) {
  const parts = [];
  let depth = 0;
  let last = start;
  for (let index = start; index < end; index++) {
    const char = mask[index];
    if (char === "(" || char === "[" || char === "{") depth++;
    else if (char === ")" || char === "]" || char === "}") depth--;
    else if (char === "," && depth === 0) {
      parts.push([last, index]);
      last = index + 1;
    }
  }
  parts.push([last, end]);
  return parts;
}

/** Read a Rust string literal from the ORIGINAL text at [from, to). */
function readStringLiteral(text, from, to) {
  let index = from;
  while (index < to && /\s/.test(text[index])) index++;
  const raw = /^(?:br|r)(#*)"/.exec(text.slice(index, to));
  if (raw) {
    const close = `"${raw[1]}`;
    const end = text.indexOf(close, index + raw[0].length);
    if (end < 0 || end >= to) return null;
    return { value: text.slice(index + raw[0].length, end), start: index, end: end + close.length };
  }
  if (text[index] !== '"') return null;
  let cursor = index + 1;
  while (cursor < to) {
    if (text[cursor] === "\\") cursor += 2;
    else if (text[cursor] === '"') {
      cursor++;
      const literal = text.slice(index, cursor);
      try {
        return { value: JSON.parse(literal), start: index, end: cursor };
      } catch {
        return null;
      }
    } else cursor++;
  }
  return null;
}

/**
 * Resolve a route/nest path argument to a literal when possible.
 * Accepts `"..."` and a same-file `CONST` whose value is a string literal.
 */
function resolvePathArg(text, from, to, constants) {
  const literal = readStringLiteral(text, from, to);
  if (literal) return { path: literal.value, kind: "literal", expression: literal.value };
  const expression = text.slice(from, to).trim();
  const identifier = /^(?:[A-Za-z_]\w*::)*([A-Za-z_]\w*)$/.exec(expression.replace(/\s+/g, ""));
  if (identifier && constants.has(identifier[1])) {
    return { path: constants.get(identifier[1]), kind: "const", expression };
  }
  return { path: null, kind: "dynamic", expression };
}

/**
 * Methods declared at depth 0 of a method-router expression.
 * `get(a).post(b)` -> GET, POST; `get(move || x.any(..))` -> GET only.
 */
function extractMethods(mask, start, end) {
  const methods = new Set();
  const unresolved = [];
  let depth = 0;
  for (let index = start; index < end; index++) {
    const char = mask[index];
    if (char === "(" || char === "[" || char === "{") {
      depth++;
      continue;
    }
    if (char === ")" || char === "]" || char === "}") {
      depth--;
      continue;
    }
    if (depth !== 0 || !/[A-Za-z_]/.test(char)) continue;
    if (index > start && /[A-Za-z0-9_]/.test(mask[index - 1])) continue;
    const call = /^([A-Za-z_]\w*)\s*\(/.exec(mask.slice(index, end));
    if (!call) continue;
    const name = call[1];
    if (HTTP_METHODS.has(name)) {
      methods.add(name === "any" ? "ANY" : name.toUpperCase());
      continue;
    }
    if (name === "on") {
      const open = index + call[0].length - 1;
      const close = matching(mask, open, "(", ")");
      if (close === null) {
        unresolved.push("unterminated on(...) method filter");
        continue;
      }
      const [filter] = splitTopLevel(mask, open + 1, close);
      const filters = [...mask.slice(filter[0], filter[1]).matchAll(/MethodFilter\s*::\s*([A-Z]+)/g)]
        .map((match) => match[1]);
      if (!filters.length) unresolved.push("on(...) method filter is not statically analyzable");
      for (const filterName of filters) methods.add(filterName === "ANY" ? "ANY" : filterName);
      continue;
    }
    if (TRANSPARENT_METHOD_CALLS.has(name)) continue;
  }
  if (!methods.size && !unresolved.length) unresolved.push("method router is not statically analyzable");
  return { methods: [...methods].sort(), unresolved };
}

/** Module path of a file inside a hosts crate: src/routes/sub.rs -> routes::sub. */
function moduleInfo(root, file) {
  const rel = portable(root, file);
  const match = /^crates\/hosts\/([^/]+)\/src\/(.*)\.rs$/.exec(rel);
  if (!match) return { crateName: null, segments: [] };
  const crateName = match[1].replaceAll("-", "_");
  const parts = match[2].split("/");
  const last = parts.pop();
  if (last !== "lib" && last !== "main" && last !== "mod") parts.push(last);
  return { crateName, segments: parts };
}

function endsWith(values, suffix) {
  if (suffix.length > values.length) return false;
  return suffix.every((value, index) => values[values.length - suffix.length + index] === value);
}

/** Parse `foo::bar::router()` into { segments, name }; null when not a call. */
function parseCallExpression(expression) {
  const match = /^((?:[A-Za-z_]\w*::)*)([A-Za-z_]\w*)\s*\(/.exec(expression.trim());
  if (!match) return null;
  return { segments: match[1].split("::").filter(Boolean), name: match[2] };
}

// ---------------------------------------------------------------------------
// Per-file parsing
// ---------------------------------------------------------------------------

function constantsIn(text, mask) {
  const constants = new Map();
  const expression = /\b(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+([A-Za-z_]\w*)\s*:\s*&(?:'static\s+)?str\s*=/g;
  for (const match of mask.matchAll(expression)) {
    const literal = readStringLiteral(text, match.index + match[0].length, text.length);
    if (literal) constants.set(match[1], literal.value);
  }
  return constants;
}

function functionsIn(root, text, mask, file) {
  const functions = [];
  const rel = portable(root, file);
  const expression = /\bfn\s+([A-Za-z_]\w*)\s*(?:<[^>{;]*>)?\s*\(/g;
  for (const match of mask.matchAll(expression)) {
    const argsOpen = match.index + match[0].length - 1;
    const argsClose = matching(mask, argsOpen, "(", ")");
    if (argsClose === null) continue;
    let bodyStart = -1;
    for (let index = argsClose + 1; index < mask.length; index++) {
      if (mask[index] === "{") {
        bodyStart = index;
        break;
      }
      if (mask[index] === ";") break;
    }
    if (bodyStart < 0) continue;
    const bodyEnd = matching(mask, bodyStart, "{", "}");
    if (bodyEnd === null) continue;
    functions.push({
      name: match[1],
      file: rel,
      line: lineAt(text, match.index),
      bodyStart,
      bodyEnd,
      id: `${rel}::${match[1]}:${match.index}`,
    });
  }
  return functions;
}

function enclosingFunction(functions, index) {
  let found = null;
  for (const fn of functions) {
    if (index > fn.bodyStart && index < fn.bodyEnd && (!found || fn.bodyEnd - fn.bodyStart < found.bodyEnd - found.bodyStart)) {
      found = fn;
    }
  }
  return found;
}

function parseFile(root, file) {
  const text = readFileSync(file, "utf8");
  const mask = maskRust(text);
  const rel = portable(root, file);
  const constants = constantsIn(text, mask);
  const functions = functionsIn(root, text, mask, file);
  const routes = [];
  const nests = [];
  const merges = [];

  for (const match of mask.matchAll(/\.route\s*\(/g)) {
    const open = match.index + match[0].length - 1;
    const close = matching(mask, open, "(", ")");
    if (close === null) continue;
    const args = splitTopLevel(mask, open + 1, close);
    const [pathRange, methodRange] = args;
    if (!pathRange || !methodRange) continue;
    const path = resolvePathArg(text, pathRange[0], pathRange[1], constants);
    const methods = extractMethods(mask, methodRange[0], methodRange[1]);
    const fn = enclosingFunction(functions, match.index);
    routes.push({
      file: rel,
      line: lineAt(text, match.index),
      index: match.index,
      path: path.path,
      pathKind: path.kind,
      pathExpression: path.expression,
      methods: methods.methods,
      methodProblems: methods.unresolved,
      functionId: fn?.id ?? null,
    });
  }

  for (const match of mask.matchAll(/\.nest\s*\(/g)) {
    const open = match.index + match[0].length - 1;
    const close = matching(mask, open, "(", ")");
    if (close === null) continue;
    const args = splitTopLevel(mask, open + 1, close);
    const [prefixRange, targetRange] = args;
    if (!prefixRange || !targetRange) continue;
    const prefix = resolvePathArg(text, prefixRange[0], prefixRange[1], constants);
    const fn = enclosingFunction(functions, match.index);
    nests.push({
      file: rel,
      line: lineAt(text, match.index),
      index: match.index,
      open,
      close,
      prefix: prefix.path,
      prefixKind: prefix.kind,
      prefixExpression: prefix.expression,
      targetExpression: text.slice(targetRange[0], targetRange[1]).trim().replace(/\s+/g, " "),
      functionId: fn?.id ?? null,
    });
  }

  // Plugin route registration is a namespace mount for the contributed
  // router: `.register_route(NAMESPACE, router(...))`. It is not axum, but it
  // is the only static information that turns relative plugin routes into
  // real paths, so it is followed exactly like a nest.
  for (const match of mask.matchAll(/\.register_(?:required_)?route\s*\(/g)) {
    const open = match.index + match[0].length - 1;
    const close = matching(mask, open, "(", ")");
    if (close === null) continue;
    const args = splitTopLevel(mask, open + 1, close);
    const [prefixRange, targetRange] = args;
    if (!prefixRange || !targetRange) continue;
    const prefix = resolvePathArg(text, prefixRange[0], prefixRange[1], constants);
    const fn = enclosingFunction(functions, match.index);
    nests.push({
      file: rel,
      line: lineAt(text, match.index),
      index: match.index,
      open,
      close,
      prefix: prefix.path,
      prefixKind: prefix.kind,
      prefixExpression: prefix.expression,
      targetExpression: text.slice(targetRange[0], targetRange[1]).trim().replace(/\s+/g, " "),
      functionId: fn?.id ?? null,
    });
  }

  for (const match of mask.matchAll(/\.merge\s*\(/g)) {
    const open = match.index + match[0].length - 1;
    const close = matching(mask, open, "(", ")");
    if (close === null) continue;
    const fn = enclosingFunction(functions, match.index);
    if (!fn) continue;
    merges.push({
      file: rel,
      line: lineAt(text, match.index),
      functionId: fn.id,
      expression: text.slice(open + 1, close).trim().replace(/\s+/g, " "),
    });
  }

  // `merge_route_group!("name", routes::x::router())` is the parity router's
  // merge macro; follow its router argument like a `.merge(...)`.
  for (const match of mask.matchAll(/\bmerge_route_group\s*!\s*\(/g)) {
    const open = match.index + match[0].length - 1;
    const close = matching(mask, open, "(", ")");
    if (close === null) continue;
    const fn = enclosingFunction(functions, match.index);
    if (!fn) continue;
    const args = splitTopLevel(mask, open + 1, close);
    const target = args[1];
    if (!target) continue;
    merges.push({
      file: rel,
      line: lineAt(text, match.index),
      functionId: fn.id,
      expression: text.slice(target[0], target[1]).trim().replace(/\s+/g, " "),
    });
  }

  return { file: rel, text, mask, constants, functions, routes, nests, merges };
}

// ---------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------

function joinPath(prefix, path) {
  if (!prefix) return path;
  if (!path) return prefix;
  const left = prefix.endsWith("/") ? prefix.slice(0, -1) : prefix;
  const right = path.startsWith("/") ? path : `/${path}`;
  return `${left}${right}` || "/";
}

function isAbsolute(path) {
  return typeof path === "string" && path.startsWith("/");
}

function sourceFiles(root) {
  const skipped = [];
  const files = walkFiles(root, "inventory", { subdir: HOSTS_SUBDIR, extensions: [".rs"], skipped });
  return files
    .filter((file) => portable(root, file).includes("/src/"))
    .sort((a, b) => portable(root, a).localeCompare(portable(root, b), "en"));
}

/**
 * Generate the manifest for a repository root.
 *
 * @param {object} options
 * @param {string} [options.root] repository root
 * @param {string} [options.commit] generated_from.commit (CLI reads git HEAD)
 * @param {string} [options.generatedUtc] generated_from.generated_utc
 */
export function generateManifest({ root = ROOT, commit = "unknown", generatedUtc = new Date(0).toISOString() } = {}) {
  root = resolve(root);
  const parsed = sourceFiles(root).map((file) => parseFile(root, file));
  const functions = parsed.flatMap((item) => item.functions);
  const routes = parsed.flatMap((item) => item.routes);
  const nests = parsed.flatMap((item) => item.nests);
  const merges = parsed.flatMap((item) => item.merges);

  for (const fn of functions) {
    const info = moduleInfo(root, join(root, fn.file));
    fn.module = info.segments;
    fn.crateName = info.crateName;
  }

  const resolveCall = (expression, fromFile) => {
    const call = parseCallExpression(expression);
    if (!call) return null;
    const fromInfo = moduleInfo(root, join(root, fromFile));
    let candidates = functions.filter((fn) => fn.name === call.name);
    if (!candidates.length) return null;
    if (!call.segments.length) {
      const sameFile = candidates.filter((fn) => fn.file === fromFile);
      if (sameFile.length === 1) return sameFile[0];
      const sameCrate = candidates.filter((fn) => fn.crateName === fromInfo.crateName);
      if (sameCrate.length === 1) return sameCrate[0];
      return candidates.length === 1 ? candidates[0] : null;
    }
    let segments = [...call.segments];
    if (segments[0] === "crate") segments.shift();
    else if (segments[0] === "self") {
      segments.shift();
      segments = [...fromInfo.segments, ...segments];
    } else if (segments[0] === "super") {
      const base = [...fromInfo.segments];
      while (segments[0] === "super") {
        base.pop();
        segments.shift();
      }
      segments = [...base, ...segments];
    }
    const crateNames = new Set(functions.map((fn) => fn.crateName));
    while (segments.length && crateNames.has(segments[0])) segments.shift();
    const exact = candidates.filter((fn) => fn.module.length === segments.length && endsWith(fn.module, segments));
    if (exact.length === 1) return exact[0];
    const matches = candidates.filter((fn) => endsWith(fn.module, segments));
    if (matches.length === 1) return matches[0];
    const sameCrate = matches.filter((fn) => fn.crateName === fromInfo.crateName);
    if (sameCrate.length === 1) return sameCrate[0];
    return null;
  };

  const unresolved = [];
  const addUnresolved = (file, line, reason, expression) => {
    unresolved.push({ source_file: file, source_line: line, reason, expression: expression ?? "" });
  };

  // A router function that is ONLY mounted under a nest/namespace is
  // represented at that mounted path, not at its bare registration path. If it
  // is merged anywhere as well, both surfaces are real and both are kept.
  const mergedTargets = new Set();
  for (const merge of merges) {
    const target = resolveCall(merge.expression, merge.file);
    if (target) mergedTargets.add(target.id);
  }
  const nestedTargets = new Set();
  for (const nest of nests) {
    const target = resolveCall(nest.targetExpression, nest.file);
    if (target) nestedTargets.add(target.id);
  }
  const onlyNested = (functionId) => Boolean(functionId)
    && nestedTargets.has(functionId) && !mergedTargets.has(functionId);

  const enclosingNests = (route) => nests
    .filter((nest) => nest.file === route.file && nest.open < route.index && route.index < nest.close)
    .sort((a, b) => a.open - b.open);

  /** Lexical prefixes for a route site; null when any enclosing nest is dynamic. */
  const lexicalPrefixes = (route) => {
    const prefixes = [];
    for (const nest of enclosingNests(route)) {
      if (nest.prefix === null) return { prefixes, dynamic: nest };
      prefixes.push(nest.prefix);
    }
    return { prefixes, dynamic: null };
  };

  const endpoints = [];
  const pendingRelative = [];

  for (const route of routes) {
    const lexical = lexicalPrefixes(route);
    for (const problem of route.methodProblems) addUnresolved(route.file, route.line, problem, route.pathExpression);
    if (route.path === null) {
      addUnresolved(route.file, route.line, "dynamic route path", route.pathExpression);
      continue;
    }
    if (lexical.dynamic) {
      addUnresolved(route.file, route.line, "dynamic nest prefix", lexical.dynamic.prefixExpression);
      continue;
    }
    const path = lexical.prefixes.reduce((current, prefix) => joinPath(prefix, current), route.path);
    if (!route.methods.length) continue;
    if (onlyNested(route.functionId)) continue;
    if (!isAbsolute(path)) {
      pendingRelative.push({ route, path });
      continue;
    }
    for (const method of route.methods) {
      endpoints.push({ method, path, source_file: route.file, source_line: route.line });
    }
  }

  // Evaluate a router function's effective surface: its own lexical routes
  // (with lexical nest prefixes), merged routers, and nested routers.
  const memo = new Map();
  const evaluateFunction = (fn, stack = new Set()) => {
    if (memo.has(fn.id)) return memo.get(fn.id);
    if (stack.has(fn.id)) return { routes: [], cycle: true };
    stack.add(fn.id);
    const collected = [];
    let cycle = false;
    for (const route of routes.filter((item) => item.functionId === fn.id)) {
      const lexical = lexicalPrefixes(route);
      if (route.path === null || lexical.dynamic) continue;
      const path = lexical.prefixes.reduce((current, prefix) => joinPath(prefix, current), route.path);
      for (const method of route.methods) {
        collected.push({ method, path, source_file: route.file, source_line: route.line });
      }
    }
    for (const merge of merges.filter((item) => item.functionId === fn.id)) {
      const target = resolveCall(merge.expression, merge.file);
      if (!target) continue;
      const result = evaluateFunction(target, stack);
      collected.push(...result.routes);
      cycle ||= result.cycle;
    }
    for (const nest of nests.filter((item) => item.functionId === fn.id && item.prefix !== null)) {
      const target = resolveCall(nest.targetExpression, nest.file);
      if (!target) continue;
      const result = evaluateFunction(target, stack);
      cycle ||= result.cycle;
      for (const route of result.routes) {
        collected.push({ ...route, path: joinPath(nest.prefix, route.path) });
      }
    }
    stack.delete(fn.id);
    const value = { routes: collected, cycle };
    memo.set(fn.id, value);
    return value;
  };

  for (const nest of nests) {
    if (nest.prefix === null) {
      addUnresolved(nest.file, nest.line, "dynamic nest prefix", nest.prefixExpression);
      continue;
    }
    // Inline Router::new() chains were already prefixed lexically above.
    if (/^Router\s*::\s*new\b/.test(nest.targetExpression)) continue;
    const call = parseCallExpression(nest.targetExpression);
    if (!call) {
      addUnresolved(nest.file, nest.line, "nest target is not statically resolvable", nest.targetExpression);
      continue;
    }
    const target = resolveCall(nest.targetExpression, nest.file);
    if (!target) {
      addUnresolved(nest.file, nest.line, "nest target function is ambiguous or unknown", nest.targetExpression);
      continue;
    }
    const result = evaluateFunction(target);
    if (result.cycle) addUnresolved(nest.file, nest.line, "router function cycle", nest.targetExpression);
    for (const route of result.routes) {
      const path = joinPath(nest.prefix, route.path);
      if (!isAbsolute(path)) {
        pendingRelative.push({ route: { file: route.source_file, line: route.source_line }, path });
        continue;
      }
      endpoints.push({ method: route.method, path, source_file: route.source_file, source_line: route.source_line });
    }
  }

  // A relative route is only honest when some static mount resolved it.
  for (const item of pendingRelative) {
    const resolvedElsewhere = endpoints.some((endpoint) => endpoint.source_file === item.route.file
      && endpoint.source_line === item.route.line && isAbsolute(endpoint.path));
    if (!resolvedElsewhere) {
      addUnresolved(item.route.file, item.route.line, "relative path without a statically resolvable mount", item.path);
    }
  }

  const endpointKey = (endpoint) => `${endpoint.method}\u0000${endpoint.path}`;
  const groups = new Map();
  for (const endpoint of endpoints) {
    const key = endpointKey(endpoint);
    groups.set(key, [...(groups.get(key) ?? []), endpoint]);
  }
  const duplicates = [...groups.values()]
    .filter((group) => group.length > 1)
    .map((group) => ({
      method: group[0].method,
      path: group[0].path,
      sites: group.map((endpoint) => `${endpoint.source_file}:${endpoint.source_line}`).sort(),
    }))
    .sort((a, b) => a.path.localeCompare(b.path, "en") || a.method.localeCompare(b.method, "en"));

  const order = (a, b) => a.path.localeCompare(b.path, "en")
    || a.method.localeCompare(b.method, "en")
    || a.source_file.localeCompare(b.source_file, "en")
    || a.source_line - b.source_line;
  endpoints.sort(order);

  const unresolvedOrder = (a, b) => a.source_file.localeCompare(b.source_file, "en")
    || a.source_line - b.source_line
    || a.reason.localeCompare(b.reason, "en")
    || a.expression.localeCompare(b.expression, "en");
  const uniqueUnresolved = [...new Map(unresolved
    .map((item) => [`${item.source_file}\u0000${item.source_line}\u0000${item.reason}\u0000${item.expression}`, item]))
    .values()].sort(unresolvedOrder);

  return {
    generated_from: { commit, generated_utc: generatedUtc },
    endpoints,
    counts: {
      total: endpoints.length,
      distinct_method_paths: new Set(endpoints.map(endpointKey)).size,
      duplicates,
    },
    unresolved: uniqueUnresolved,
  };
}

export function renderManifest(manifest) {
  return `${JSON.stringify(manifest, null, 2)}\n`;
}

/** Compare only source-derived fields; generated_from is a timestamp, not a gate. */
export function manifestDifferences(expected, actual) {
  const differences = [];
  for (const field of ["endpoints", "counts", "unresolved"]) {
    const left = JSON.stringify(expected?.[field] ?? null);
    const right = JSON.stringify(actual?.[field] ?? null);
    if (left !== right) differences.push(field);
  }
  return differences;
}

function gitHead(root) {
  try {
    return execFileSync("git", ["rev-parse", "HEAD"], { cwd: root, encoding: "utf8" }).trim();
  } catch {
    return "unknown";
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = new Set(process.argv.slice(2));
  for (const arg of args) {
    if (!["--write", "--check"].includes(arg)) throw new Error(`Unknown option ${arg}`);
  }
  if (args.has("--write") && args.has("--check")) throw new Error("Choose --write or --check, not both");
  const manifest = generateManifest({
    root: ROOT,
    commit: gitHead(ROOT),
    generatedUtc: new Date().toISOString(),
  });
  const target = join(ROOT, MANIFEST_PATH);
  if (args.has("--write")) {
    writeFileSync(target, renderManifest(manifest));
    console.log(`wrote ${MANIFEST_PATH}: ${manifest.counts.total} endpoints, `
      + `${manifest.counts.distinct_method_paths} distinct method+path, `
      + `${manifest.counts.duplicates.length} duplicate key(s), ${manifest.unresolved.length} unresolved`);
  } else if (args.has("--check")) {
    if (!existsSync(target)) {
      console.error(`${MANIFEST_PATH} is missing; run node scripts/api/endpoint-manifest.mjs --write`);
      process.exit(1);
    }
    const actual = JSON.parse(readFileSync(target, "utf8").replace(/^\uFEFF/, ""));
    const differences = manifestDifferences(manifest, actual);
    if (differences.length) {
      console.error(`${MANIFEST_PATH} is stale (${differences.join(", ")}); run node scripts/api/endpoint-manifest.mjs --write`);
      process.exit(1);
    }
    console.log(`endpoint manifest is current: ${manifest.counts.total} endpoints, `
      + `${manifest.counts.distinct_method_paths} distinct method+path`);
  } else {
    process.stdout.write(renderManifest(manifest));
  }
}
