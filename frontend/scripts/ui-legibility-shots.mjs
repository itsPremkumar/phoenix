// ui-legibility-shots.mjs — render the workspace header to a standalone HTML
// file, using the app's own compiled Tailwind CSS, so a change can be SEEN
// rather than argued about.
//
//   node scripts/ui-legibility-shots.mjs [outDir]   (default: .ui-legibility)
//
// It is not a test and starts no server. It server-renders `VitalsStrip` — the
// real component — at the viewport width where the labels used to be hidden,
// writes the markup plus the app's own stylesheet to disk, and prints the path.
// Open that file and you are looking at the shipped look, because the CSS is
// produced by this repo's real `tailwind.config.cjs` over the real source tree.
//
// It exists because the desktop capture tool needs a visible window, which a
// headless session does not have; the DOM evidence in `ui-legibility.test.mjs`
// is the authoritative record and this is its visual companion.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";
// Shared loaders from the test support pack: they already resolve src/lib
// modules (and their relative imports) and the lucide ESM entry into data:
// URLs, which is exactly what this harness needs and must not re-implement.
import { lucideReactUrl } from "../tests/support/lucide-entry.mjs";
import { moduleUrl } from "../tests/support/test-modules.mjs";

const require = createRequire(import.meta.url);
const here = (rel) => fileURLToPath(new URL(rel, import.meta.url));
// This file lives in `scripts/`; the frontend root is one level up.
const frontend = resolve(here("."), "..");
const outDir = resolve(process.argv[2] || join(frontend, ".ui-legibility"));
mkdirSync(outDir, { recursive: true });

const resolveUrl = (s) => pathToFileURL(require.resolve(s)).href;
/** Read a file relative to the frontend root. */
const read = (rel) => readFileSync(join(frontend, rel), "utf8");
const dataUrl = (c) => `data:text/javascript;charset=utf-8,${encodeURIComponent(c)}`;
const tr = (s) =>
  ts.transpileModule(s, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.ReactJSX },
  }).outputText;

/* ── the app's own CSS, compiled from its own Tailwind config ───────────── */

// `globals.css` is already the app's Tailwind v4 entrypoint: it imports
// `tailwindcss` with `source(none)` and loads `tailwind.config.cjs` through
// `@config`, so it is compiled as-is - no v3 `@tailwind` directives prepended.
//
// `from` is the real globals.css path rather than the output dir, so
// `@import "tailwindcss"` and `@config "../../tailwind.config.cjs"` resolve
// exactly as they do in the app build. `base` pins class-candidate scanning to
// the frontend root, so the result does not depend on the caller's cwd.
//
// Resolve through Node's public package resolution rather than depending on a
// package manager's private node_modules layout.
const postcss = require(require.resolve("postcss", { paths: [frontend] }));
// Tailwind v4 dropped the PostCSS plugin from `tailwindcss` itself; the
// supported standalone plugin is `@tailwindcss/postcss` (dev-only tooling,
// installed with `bun add -d`).
const tailwind = require(require.resolve("@tailwindcss/postcss", { paths: [frontend] }));
const result = postcss([tailwind({ base: frontend })]).process(read("src/styles/globals.css"), {
  from: join(frontend, "src/styles/globals.css"),
  to: join(outDir, "app.css"),
});
const css = await new Promise((res, rej) => result.then((r) => res(r.css), rej));
writeFileSync(join(outDir, "app.css"), css);

/* ── the real component ─────────────────────────────────────────────────── */

// `ui.tsx` pulls in browser-only helpers and sibling primitives that are not
// exercised when only `Badge` is rendered here; a data-URL module cannot
// resolve path aliases or relative imports, so supply explicit no-op stubs.
const inertA11y = dataUrl("export function useFocusTrap() {}\nexport function useScrollLock() {}");
const inertTabs = dataUrl(
  'export const TAB_FOCUS = "";\nexport const TAB_DISABLED = "";\nexport function TabCount({ count }) { return count; }',
);
const uiUrl = dataUrl(
  tr(read("src/components/ui.tsx"))
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`)
    .replace(/from\s+"@\/lib\/a11y"/, `from "${inertA11y}"`)
    .replace(/from\s+"\.\/primitives\/Tabs"/, `from "${inertTabs}"`),
);
const inert = dataUrl(
  ["probeAll", "fetchConsoleStats", "fetchOpsVersion", "fetchSystemVitals"]
    .map((n) => `export const ${n} = async () => { throw new Error("stub"); };`)
    .join("\n"),
);
// The load meter is a real component with one pure dependency; transpile it
// rather than stubbing it so the header keeps its shipped reading.
const loadIndicatorUrl = dataUrl(
  tr(read("src/components/common/LoadIndicator.tsx"))
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`)
    .replace(/from\s+"@\/lib\/vitals-format"/, `from "${moduleUrl("vitals-format")}"`),
);
const { VitalsStrip } = await import(
  dataUrl(
    tr(read("src/components/WorkspaceVitals.tsx"))
      .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
      .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`)
      .replace(/from\s+"lucide-react"/, `from "${lucideReactUrl}"`)
      // The three fetching deps are inert: this harness supplies the state.
      .replace(/from\s+"@\/components\/ui"/, `from "${uiUrl}"`)
      .replace(/from\s+"@\/lib\/system"/, `from "${inert}"`)
      .replace(/from\s+"@\/lib\/workspace"/, `from "${inert}"`)
      .replace(/from\s+"@\/lib\/systemMonitor"/, `from "${inert}"`)
      // Everything else is loaded for real, so the rendered text is the
      // shipped one: formatting, the connectivity verdict and the host meter.
      .replace(/from\s+"@\/lib\/network"/, `from "${moduleUrl("network")}"`)
      .replace(/from\s+"@\/lib\/http"/, `from "${moduleUrl("http")}"`)
      .replace(/from\s+"@\/lib\/visibility"/, `from "${moduleUrl("visibility")}"`)
      .replace(/from\s+"@\/lib\/vitals-format"/, `from "${moduleUrl("vitals-format")}"`)
      .replace(/from\s+"@\/components\/common\/LoadIndicator"/, `from "${loadIndicatorUrl}"`),
  )
);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

/* ── fixtures: the payloads the live Gateway returned ───────────────────── */

const PROBES = [
  { key: "gateway", label: "Gateway", blurb: "Core API answering", ok: true, detail: "online", ms: 4 },
  { key: "memory", label: "Memory", blurb: "Facts the agent remembers", ok: true, detail: "5 facts", ms: 7 },
  { key: "skills", label: "Skills", blurb: "Toggleable abilities", ok: true, detail: "24 skills", ms: 5 },
  { key: "scheduled", label: "Scheduler", blurb: "Recurring background work", ok: true, detail: "0 schedules", ms: 6 },
  { key: "channels", label: "Chat channels", blurb: "Telegram / Slack / Discord…", ok: true, detail: "none connected", ms: 9 },
  { key: "mcp", label: "App connections (MCP)", blurb: "External tool servers", ok: true, detail: "5 servers", ms: 8 },
  { key: "watchdog", label: "Safety watchdog", blurb: "Worker health + self-heal", ok: true, detail: "watching", ms: 3 },
  {
    key: "company",
    label: "Autonomous company",
    blurb: "Owner-scoped Company OS directory",
    ok: true,
    detail: "1 active · 1 total",
    ms: 11,
  },
];

const HOST = {
  ram: { total_mb: 5996.1, used_mb: 5028.6, available_mb: 967.5, free_mb: 967.5, percent: 83.9 },
  cpu: { percent: 12, cores: 16 },
};

const CASES = {
  "01-healthy": {
    online: true,
    version: "2.1.0",
    stats: { runs: 49, threads: 49, agents: 0, tokens: 3612844, cost: null, currency: null, raw: {} },
    probes: PROBES,
    probesFailed: false,
    host: HOST,
  },
  "02-stats-failed": {
    online: true, version: "2.1.0", stats: null, probes: PROBES, probesFailed: false, host: HOST,
  },
  "03-probes-failed": {
    online: null, version: "2.1.0",
    stats: { runs: 49, threads: 49, agents: 0, tokens: 3612844, cost: null, currency: null, raw: {} },
    probes: [], probesFailed: true, host: HOST,
  },
  "04-offline-no-host": {
    online: false, version: "unknown", stats: null, probes: [], probesFailed: false, host: null,
  },
  "06-probed-but-empty": {
    // The probe request SUCCEEDED and the Gateway listed no subsurfaces. A real
    // answer that must not render as a `0/0` ratio.
    online: true, version: "2.1.0",
    stats: { runs: 0, threads: 0, agents: 0, tokens: 0, cost: null, currency: null, raw: {} },
    probes: [], probesFailed: false, host: HOST,
  },
  "05-priced": {
    online: true, version: "2.1.0",
    stats: { runs: 49, threads: 49, agents: 3, tokens: 3612844, cost: 12.5, currency: "USD", raw: {} },
    probes: PROBES.map((p) => ({ ...p, ok: true })), probesFailed: false, host: HOST,
  },
};

for (const [name, vitals] of Object.entries(CASES)) {
  const markup = renderToStaticMarkup(h(VitalsStrip, { vitals }));
  const html = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>${name}</title>
<link rel="stylesheet" href="app.css">
<style>
  body { padding: 16px; background: hsl(var(--background)); }
  .hsl { }
</style></head>
<body>
  <p style="font:11px ui-monospace,monospace;color:#94a3b8;margin:0 0 8px">viewport 1000px — the width at which every label was display:none</p>
  <div style="width:1000px;max-width:100%">
    ${markup}
  </div>
</body></html>`;
  writeFileSync(join(outDir, `${name}.html`), html);
  console.log(join(outDir, `${name}.html`));
}
