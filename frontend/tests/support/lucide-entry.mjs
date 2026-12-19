import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";

// The ESM entry of lucide-react, resolved from the installed package instead of
// a pinned dist path. The 0.475 -> 1.94 upgrade renamed the bundle from
// dist/esm/lucide-react.js to dist/esm/lucide-react.mjs, which broke every
// harness that hardcoded the old path; resolving the package's own `module`
// field keeps the next upgrade from repeating that.
//
// Node's resolver is not used for the URL itself: its condition set matches the
// exports map's `node` condition before `import`, which points at the single
// CJS bundle. The harnesses import the ESM entry because they rewrite
// `from "lucide-react"` inside ESM sources and need real named exports, so the
// package manifest's `module` field is the honest source.
const require = createRequire(import.meta.url);
const cjsEntry = require.resolve("lucide-react");
const marker = `${path.sep}dist${path.sep}`;
const packageRoot = cjsEntry.slice(0, cjsEntry.indexOf(marker));
const manifest = JSON.parse(readFileSync(path.join(packageRoot, "package.json"), "utf8"));

export const lucideReactUrl = pathToFileURL(path.join(packageRoot, manifest.module)).href;
