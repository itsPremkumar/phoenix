// phoenix-coverage.mjs — which of the routes this UI reads are connected to
// the Phoenix runtime.
//
// The UI's clients address the gateway below `/api`. This script reads the
// paths they actually use, reads the runtime's own route table, and reports
// the difference:
//
//   wired       the runtime serves the route and the relay forwards it
//               unchanged;
//   translated  the runtime serves it under another name, or with another
//               payload shape, and the relay bridges the two;
//   unavailable the runtime does not serve it. The relay answers these with
//               `501` and a reason, so the surface says so instead of
//               rendering an empty success.
//
// Usage: bun scripts/phoenix-coverage.mjs [--json]
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const frontendRoot = path.resolve(fileURLToPath(new URL("..", import.meta.url)));
const repoRoot = path.resolve(frontendRoot, "..");
const apiRoot = path.join(frontendRoot, "src");

/** Every source file under a directory, recursively. */
function* walk(directory, extension) {
  for (const entry of readdirSync(directory)) {
    const full = path.join(directory, entry);
    if (statSync(full).isDirectory()) {
      if (entry === "node_modules" || entry === ".next" || entry === "target") continue;
      yield* walk(full, extension);
    } else if (extension.test(entry) && !entry.endsWith(".d.ts")) {
      yield full;
    }
  }
}

/**
 * The path literals a source file uses as a request target.
 *
 * Only the call sites count: the shared client's `get`, `send` and `req`, and
 * the raw `apiFetch` and `fetch`. A string that merely starts with a slash
 * is not a route — `"/absent"` and `"/g"` are values, not addresses.
 */
function pathsIn(source) {
  const found = new Set();
  const call =
    /\b(?:get|send|req|apiFetch|fetch)\s*(?:<[^>]{0,400}>)?\s*\(\s*(`[^`]*`|"[^"]*"|'[^']*')/g;
  for (const match of source.matchAll(call)) {
    const raw = match[1].slice(1, -1);
    if (!raw.startsWith("/")) continue;
    const normalized = raw
      // Query strings are often composed as template expressions, e.g.
      // `/bots${suffix}` or `/projects/${id}/state${refresh ? "?refresh=true" : ""}`.
      // Drop those expressions before route matching: the runtime path ends
      // before `?`, so representing the suffix as `{}` invents a path segment.
      .replace(/\$\{([^}]*)\}/g, (_expression, body) => {
        const expression = body.trim();
        if (/^(?:query|suffix)$/i.test(expression)) return "";
        if (expression.includes("?") && /["']\?/.test(expression)) return "";
        return "{}";
      })
      .replace(/[?#].*$/, "")
      .replace(/\/+$/, "");
    if (!/^\/[A-Za-z0-9_\-./{}]*$/.test(normalized)) continue;
    found.add(normalized);
  }
  return found;
}

/** The routes the runtime declares. */
function phoenixRoutes() {
  const routes = new Set();
  const sourceRoot = path.join(repoRoot, "crates/hosts/phoenix-api/src");
  for (const file of walk(sourceRoot, /\.rs$/)) {
    const source = readFileSync(file, "utf8");
    for (const match of source.matchAll(/\.route\(\s*"([^"]+)"/g)) {
      routes.add(match[1].replace(/\{[^}]*\}/g, "{}"));
    }
  }
  return routes;
}

/** True when a runtime route serves a path. */
function routeMatches(route, path) {
  const routeParts = route.split("/").filter(Boolean);
  const pathParts = path.split("/").filter(Boolean);
  if (routeParts.length !== pathParts.length) return false;
  return routeParts.every((part, index) => part === "{}" || part === pathParts[index]);
}

/** The rules the relay declares, read from its own source. */
function relayRules() {
  const source = readFileSync(path.join(apiRoot, "lib/phoenix/rules.ts"), "utf8");
  const rules = [];
  for (const match of source.matchAll(/alpha:\s*"([^"]+)"[\s\S]*?methods:\s*\[([^\]]*)\]/g)) {
    const methods = match[2].match(/"([A-Z]+)"/g)?.map((m) => m.replace(/"/g, "")) ?? [];
    rules.push({ alpha: match[1], methods });
  }
  return rules;
}

const alphaPaths = new Map();
for (const file of walk(apiRoot, /\.(ts|tsx)$/)) {
  // The shared clients live in `lib/`; a component never addresses the
  // gateway on its own, so the components are not a source of routes.
  if (!path.relative(apiRoot, file).startsWith(`lib${path.sep}`)) continue;
  const relative = path.relative(apiRoot, file);
  for (const route of pathsIn(readFileSync(file, "utf8"))) {
    if (!alphaPaths.has(route)) alphaPaths.set(route, new Set());
    alphaPaths.get(route).add(relative);
  }
}

const routes = phoenixRoutes();
const rules = relayRules();
const _translated = new Set(rules.map((rule) => rule.alpha));

// A small number of clients intentionally put a finite action union in the
// final path segment. Phoenix registers each action as a literal endpoint, so
// a path-only matcher cannot compare `{}` with those literals. Keep these
// alternatives explicit and grounded in the frontend's exported unions.
const dynamicActionRoutes = new Map([
  [
    "/memory/prospective/{}/{}",
    ["/api/memory/prospective/{}/complete", "/api/memory/prospective/{}/cancel"],
  ],
  [
    "/swarms/{}/{}",
    [
      "/api/swarms/{}/pause",
      "/api/swarms/{}/resume",
      "/api/swarms/{}/cancel",
      "/api/swarms/{}/step",
      "/api/swarms/{}/run-async",
    ],
  ],
]);

const report = [];
for (const [alpha, sources] of [...alphaPaths.entries()].sort()) {
  // A path the UI builds below the gateway base, as `apiUrl` resolves it.
  const resolved = alpha.startsWith("/api/") ? alpha : `/api${alpha}`;
  const alternatives = dynamicActionRoutes.get(resolved) ?? [];
  const exact =
    [...routes].some((route) => routeMatches(route, resolved)) ||
    alternatives.every((route) => routes.has(route));
  const rule = rules.find((entry) => {
    const ruleParts = entry.alpha.split("/").filter(Boolean);
    const pathParts = alpha.split("/").filter(Boolean);
    return (
      ruleParts.length === pathParts.length &&
      ruleParts.every((part, index) => part.startsWith("{") || part === pathParts[index])
    );
  });
  const wired = exact || Boolean(rule);
  const state = !wired ? "unavailable" : rule ? "translated" : "wired";
  report.push({ alpha, resolved, state, exact, rule: rule?.alpha ?? null, sources: [...sources] });
}

const counts = report.reduce((acc, entry) => {
  acc[entry.state] = (acc[entry.state] ?? 0) + 1;
  return acc;
}, {});

if (process.argv.includes("--json")) {
  console.log(JSON.stringify({ counts, report }, null, 2));
} else {
  for (const entry of report) {
    const mark = entry.state === "wired" ? " " : entry.state === "translated" ? "~" : "x";
    console.log(
      `${mark} ${entry.alpha.padEnd(46)} ${entry.state}${entry.rule ? ` (${entry.rule})` : ""}`,
    );
  }
  console.log("");
  console.log(`wired       ${counts.wired ?? 0}`);
  console.log(`translated  ${counts.translated ?? 0}`);
  console.log(`unavailable ${counts.unavailable ?? 0}`);
}
