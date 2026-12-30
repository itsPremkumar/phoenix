/**
 * Stale-UI tripwire.
 *
 * The gateway serves `frontend/dist` from disk (tower-http ServeDir), so a
 * developer who edits the UI and forgets to rebuild sees an outdated interface
 * with no error anywhere. This check compares the newest frontend input with
 * the built artifact:
 *
 *  - no dist build at all  -> pass (clean checkout / CI builds its own artifact)
 *  - dist older than input -> fail with the exact rebuild command
 *  - dist newer than input -> pass
 *
 * Run with `bun run check:dist`; it is part of `bun run verify`.
 */
import { readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const distIndex = join(root, "dist", "index.html");

/** Directories that are outputs/tooling, never UI inputs. */
const SKIP = new Set([
  "node_modules",
  "dist",
  "tests",
  "test-results",
  "playwright-report",
  ".pw-cache",
  ".pw-tmp",
  ".verification",
  "src-tauri",
  ".well-known",
  "scripts",
]);

/** Tooling files that do not change the rendered UI. */
const SKIP_FILES = new Set(["package.json", "bun.lock", "bun.lockb", ".gitignore"]);

function newestInput(directory) {
  let newest = { path: null, mtimeMs: 0 };
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      if (SKIP.has(entry.name)) continue;
      const candidate = newestInput(path);
      if (candidate.mtimeMs > newest.mtimeMs) newest = candidate;
    } else if (entry.isFile()) {
      if (SKIP_FILES.has(entry.name)) continue;
      const { mtimeMs } = statSync(path);
      if (mtimeMs > newest.mtimeMs) newest = { path, mtimeMs };
    }
  }
  return newest;
}

let builtAt = 0;
try {
  builtAt = statSync(distIndex).mtimeMs;
} catch {
  console.log(
    "check:dist - no frontend/dist build present; nothing to verify (CI/clean checkout).",
  );
  process.exit(0);
}

const newest = newestInput(root);
if (newest.mtimeMs <= builtAt) {
  const age = Math.round((builtAt - newest.mtimeMs) / 1000);
  console.log(
    `check:dist - frontend/dist is current (newest input is ${age}s older than the build).`,
  );
  process.exit(0);
}

const delta = Math.round((newest.mtimeMs - builtAt) / 1000);
console.error(
  `check:dist - frontend/dist is STALE by ${delta}s: ${relative(root, newest.path)} is newer than dist/index.html.\n` +
    "The gateway serves frontend/dist from disk, so the browser would show an outdated UI.\n" +
    "Rebuild with `bun run build` (once) or keep it fresh with `bun run build:watch`.",
);
process.exit(1);
