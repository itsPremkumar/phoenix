// Architecture gate for the Phoenix frontend (see FRONTEND_BUG_PREVENTION_PLAN.md, layer 3).
//
// Run from the repository root:
//   bunx depcruise frontend/src --config .dependency-cruiser.cjs --output-type err
//
// Rules match paths at the `src/` boundary so the same config works whether the
// cruise starts at the repository root (`frontend/src/...`) or inside frontend
// (`src/...`). Every rule is an invariant, not a style preference: violations are
// reported, never suppressed.
const path = require("node:path");

const FRONTEND = path.join(__dirname, "frontend");

// Resolve a package the way the frontend workspace would, so parser selection is
// based on what is actually installed next to the tools (bunx sandboxes cannot
// see workspace dependencies).
function canResolve(packageName) {
  try {
    require.resolve(packageName, { paths: [FRONTEND] });
    return true;
  } catch {
    return false;
  }
}

// swc is the fastest parser but is an optional install; the frontend always
// ships TypeScript, so tsc is the honest default until @swc/core is added.
function pickParser() {
  if (canResolve("@swc/core")) return "swc";
  if (canResolve("typescript")) return "tsc";
  return undefined;
}

const parser = pickParser();

/** @type {import('dependency-cruiser').IConfiguration} */
module.exports = {
  forbidden: [
    {
      name: "no-circular",
      severity: "error",
      comment:
        "A circular import lets Vite evaluate a module before one of its imports is initialized - the classic runtime `undefined`/TDZ bug. Break the cycle by moving shared code down a layer instead of adding lazy-import workarounds.",
      from: {},
      to: { circular: true },
    },
    {
      name: "lib-must-not-import-components",
      severity: "error",
      comment:
        "src/lib is the framework-agnostic, unit-testable core (no JSX, no DOM); importing UI components statically inverts the layering and makes pure logic depend on rendering. A dynamic import() is exempt because the section registry deliberately lazy-loads views from lib/workspace-view.ts - that is code splitting, not a static coupling.",
      from: { path: "(^|/)src/lib/" },
      to: { path: "(^|/)src/components/", dynamic: false },
    },
    {
      name: "components-must-not-import-sections-internals",
      severity: "error",
      comment:
        "Section components are composed by the shell (and are lazily loaded); ordinary components must not reach into sections/ internals. Only sections/ may import sections/, keeping each section a self-contained, swappable unit.",
      from: { path: "(^|/)src/components/(?!sections/)" },
      to: { path: "(^|/)src/components/sections/" },
    },
    {
      name: "types-must-stay-leaf",
      severity: "error",
      comment:
        "src/types holds shared type declarations and must depend on nothing else under src/, so every layer can import it without pulling runtime code (or creating cycles) along.",
      from: { path: "(^|/)src/types/" },
      to: { path: "(^|/)src/", pathNot: "(^|/)src/types/" },
    },
    {
      name: "no-orphans",
      severity: "warn",
      comment:
        "An orphan module is imported by nothing and is not an entry point - dead code that rots. Kept at warn because entries and declaration files legitimately have no importers; each remaining orphan should be deleted or justified.",
      from: {
        orphan: true,
        pathNot: ["(^|/)src/main\\.tsx$", "\\.d\\.(c|m)?ts$", "(^|/)\\.[^/]+\\.(js|cjs|mjs|ts|json)$"],
      },
      to: {},
    },
    {
      name: "no-deprecated-core",
      severity: "error",
      comment:
        "Node's deprecated/legacy built-ins (punycode, domain, constants, sys) are frozen or slated for removal; use node:url, node:events, node:os or node:util instead.",
      from: {},
      to: {
        dependencyTypes: ["core"],
        path: "^(node:)?(punycode|domain|constants|sys)$",
      },
    },
    {
      name: "not-to-unresolvable",
      severity: "error",
      comment:
        "An import that resolves to nothing fails the build at best and silently at runtime at worst; fix the specifier or add the missing package.",
      from: {},
      to: {
        couldNotResolve: true,
        // Vite's virtual module namespace and the PWA client types are
        // generated at build time - they have no file on disk to resolve to,
        // so they are excluded here rather than treated as missing imports.
        pathNot: ["^virtual:", "^vite-plugin-pwa/client$"],
      },
    },
    {
      name: "no-duplicate-dep-types",
      severity: "error",
      comment:
        "A package declared in more than one dependency section (e.g. both dependencies and devDependencies) makes installs non-deterministic and hides whether it ships at runtime.",
      from: {},
      to: {
        moreThanOneDependencyType: true,
        // Type-only imports often resolve through @types packages that are
        // legitimately dev-only; they are not runtime dependencies.
        dependencyTypesNot: ["type-only"],
      },
    },
    {
      name: "no-dev-deps-in-prod",
      severity: "error",
      comment:
        "src/ is shipped production code: importing a devDependency (Vite, Playwright, TypeScript tooling...) breaks the production bundle or drags build-only code into it. Ambient .d.ts files are excluded because a types reference (e.g. vite/client) is not runtime code.",
      from: { path: "(^|/)src/", pathNot: "\\.d\\.(c|m)?ts$" },
      to: { dependencyTypes: ["npm-dev"] },
    },
  ],
  options: {
    doNotFollow: {
      path: "node_modules",
      dependencyTypes: ["npm", "npm-dev", "npm-optional", "npm-peer", "npm-bundled", "npm-no-pkg"],
    },
    // Generated/output directories are not source; everything else is cruised.
    exclude: {
      path: "(^|/)(dist|\\.verification|test-results|playwright-report|coverage)(/|$)",
    },
    // Follow explicit `import type` statements too: type edges still create
    // layering couplings and can hide cycles.
    tsPreCompilationDeps: "specify",
    tsConfig: { fileName: path.join(FRONTEND, "tsconfig.json") },
    ...(parser === undefined ? {} : { parser }),
    enhancedResolveOptions: {
      exportsFields: ["exports"],
      conditionNames: ["import", "require", "node", "default"],
    },
  },
};
