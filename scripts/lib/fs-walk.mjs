/**
 * Shared file walking with NAMED exclusion profiles.
 *
 *   walkFiles(root, "ci-gate", { extensions: [".rs"], maxDepth: 12 })
 *   walkFiles(root, { profile: "inventory", subdir: "crates" })
 *   walkFiles(root, "qa-rust-scan")                 // crates/ recursive .rs files
 *   walkFiles(root, "qa-rust-scan", { callSites: true }) // QA gate's call-site corpus
 *
 * Profiles reproduce the exclusions and depth semantics of the existing gates:
 *   ci-gate      -> scripts/check-model-config.mjs:28-59
 *   inventory    -> scripts/production-inventory.mjs:11,99-113
 *   qa-rust-scan -> scripts/qa-plugin-{format,reachability}.ps1 file filters
 *
 * WIRING PENDING: those gate files are owned by other agents and are not
 * changed here. This library currently coexists with their local walkers; the
 * profiles below are the contract they can import without behavior changes.
 */
import fs from "node:fs";
import path from "node:path";

/** Named profiles are frozen so callers cannot drift the gates' semantics. */
export const PROFILES = Object.freeze({
  /** check-model-config.mjs: bounded depth, ignored build/cache directories. */
  "ci-gate": Object.freeze({
    excludedDirs: Object.freeze([".git", "target", "node_modules", ".pnpm-store", ".npm-cache", ".tmp", ".phoenix"]),
    maxDepth: 12,
    extensions: null,
    sortNames: false,
    reportSymlinks: false,
    subdir: null,
  }),
  /** production-inventory.mjs: sorted, recursive, symlinks reported as skipped. */
  inventory: Object.freeze({
    excludedDirs: Object.freeze([".git", ".next", ".phoenix", ".verification", "dist", "node_modules", "target"]),
    maxDepth: Infinity,
    extensions: null,
    sortNames: true,
    reportSymlinks: true,
    subdir: null,
  }),
  /**
   * QA PowerShell gates: crates/**\/*.rs excluding tests?/examples/benches
   * components. `callSites` switches to their frontend/config consumer corpus,
   * which excludes the generated config/qa/*.json reports by construction.
   */
  "qa-rust-scan": Object.freeze({
    excludedDirs: Object.freeze(["tests", "test", "examples", "benches"]),
    maxDepth: Infinity,
    extensions: Object.freeze([".rs"]),
    sortNames: false,
    reportSymlinks: false,
    subdir: "crates",
    callSites: Object.freeze({
      roots: Object.freeze(["frontend/src", "config"]),
      extensions: Object.freeze([".ts", ".tsx", ".json", ".toml", ".yaml", ".yml"]),
      excludedGlobs: Object.freeze(["config/qa/*.json"]),
    }),
  }),
});

/** Alias used by callers that prefer an explicit "profiles" name. */
export const WALK_PROFILES = PROFILES;

function resolveConfig(profile, options) {
  const requested = typeof profile === "string" ? profile : profile?.profile ?? profile?.name ?? "ci-gate";
  if (!Object.prototype.hasOwnProperty.call(PROFILES, requested)) {
    throw new Error(`Unknown walk profile ${JSON.stringify(requested)}`);
  }
  const base = PROFILES[requested];
  const overrides = typeof profile === "object" && profile !== null ? profile : {};
  return { ...base, ...overrides, ...options, name: requested };
}

function globMatch(relative, pattern) {
  // Only the simple one-segment wildcard used by the QA report exclusion.
  const expression = `^${pattern.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, "[^/]*")}$`;
  return new RegExp(expression).test(relative);
}

function collect(root, cfg, skipped, relativeName) {
  const files = [];
  const start = cfg.subdir ? path.join(root, cfg.subdir) : root;
  const extensions = cfg.extensions;
  const accepts = (entry, full) => {
    if (!entry.isFile()) return false;
    if (extensions && !extensions.some((ext) => entry.name.endsWith(ext))) return false;
    if (cfg.excludedGlobs?.some((pattern) => globMatch(relativeName(full), pattern))) return false;
    return true;
  };

  if (cfg.maxDepth === Infinity) {
    const visit = (dir) => {
      if (!fs.existsSync(dir)) return;
      let entries = fs.readdirSync(dir, { withFileTypes: true });
      if (cfg.sortNames) entries = entries.sort((a, b) => a.name.localeCompare(b.name, "en"));
      for (const entry of entries) {
        const full = path.join(dir, entry.name);
        if (entry.isSymbolicLink()) {
          if (cfg.reportSymlinks) skipped.push({ path: relativeName(full), reason: "symbolic link: not followed" });
          continue;
        }
        if (entry.isDirectory()) {
          if (!cfg.excludedDirs.includes(entry.name)) visit(full);
        } else if (accepts(entry, full)) {
          files.push(full);
        }
      }
    };
    visit(start);
    return files;
  }

  // ci-gate's stack semantics: a directory at depth === maxDepth is scanned;
  // entries are consumed in readdir order (no sorting), as in the original.
  const stack = [[start, 0]];
  while (stack.length) {
    const [dir, depth] = stack.pop();
    if (depth > cfg.maxDepth || !fs.existsSync(dir)) continue;
    const entries = fs.readdirSync(dir, { withFileTypes: true });
    for (const entry of entries) {
      const full = path.join(dir, entry.name);
      if (entry.isSymbolicLink()) {
        if (cfg.reportSymlinks) skipped.push({ path: relativeName(full), reason: "symbolic link: not followed" });
        continue;
      }
      if (entry.isDirectory()) {
        if (!cfg.excludedDirs.includes(entry.name)) stack.push([full, depth + 1]);
      } else if (accepts(entry, full)) {
        files.push(full);
      }
    }
  }
  return files;
}

/**
 * Walk `root` using a named profile. Returns absolute paths.
 *
 * Options: `extensions`, `maxDepth`, `sortNames`, `subdir`, `callSites`, and
 * `skipped` (an array that receives `{ path, reason }` for symlinks when the
 * profile reports them). `callSites: true` on `qa-rust-scan` returns the QA
 * gates' frontend/config call-site corpus instead of the Rust source corpus.
 */
export function walkFiles(root, profile = "ci-gate", options = {}) {
  const rootPath = path.resolve(root);
  const relativeName = (full) => path.relative(rootPath, full).split(path.sep).join("/");
  const base = resolveConfig(profile, options);
  const skipped = options.skipped ?? [];
  if (base.name === "qa-rust-scan" && base.callSites === true) {
    const spec = PROFILES["qa-rust-scan"].callSites;
    const found = [];
    // Pattern-major then root-major order matches the PowerShell loops.
    for (const ext of options.extensions ?? spec.extensions) {
      for (const subdir of spec.roots) {
        found.push(...collect(rootPath, {
          ...base, subdir, extensions: [ext], excludedDirs: [], excludedGlobs: spec.excludedGlobs,
        }, skipped, relativeName));
      }
    }
    return found;
  }
  return collect(rootPath, base, skipped, relativeName);
}
