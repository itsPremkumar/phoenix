// shared-panels.test.mjs — the same-screen panel pairs must share their read
// and their overlapping row, without either view losing what only it shows.
//
// Pair 1, vitals/system: `SystemMonitorSection` (full host screen) and
// `WorkspaceVitals` (header strip) both read the host snapshot from the ONE
// client, `fetchSystemVitals` in `lib/systemMonitor`. The system screen adds
// history/alerts/processes; the strip adds probes, console stats, version and
// connectivity. Those unique reads stay. What was duplicated was the display:
// `formatGiB` existed twice (already drifted: `5.3G` vs `5.3 GiB`) and the
// 70/90 load thresholds were written twice. `lib/vitals-format.ts` and
// `components/common/LoadIndicator.tsx` now own both.
//
// Pair 2, company directories: `CompanySection` lists the core Company OS
// registry (`GET /api/companies`) and `CompanyWorkspacePanel` lists the
// workspace plugin registry (`/api/plugins/phoenix.company.workspace/v1/companies`).
// They are different resources with different ids, so merging the reads would
// mis-join records; each keeps exactly one list client. What they render is the
// same row (name, archetype, status), now adapted by `lib/company-directory.ts`
// and drawn by `components/common/CompanyDirectoryCard.tsx`.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";
import { moduleUrl } from "../support/test-modules.mjs";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;
const dataUrl = (code) =>
  `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

const reactUrl = resolveUrl("react");
const jsxRuntimeUrl = resolveUrl("react/jsx-runtime");
const vitalsFormatUrl = moduleUrl("vitals-format");
const companyDirectoryUrl = moduleUrl("company-directory");

const vitalsFormat = await import(vitalsFormatUrl);
const companyDirectory = await import(companyDirectoryUrl);

/* ── The shared components, rendered for real ─────────────────────────────── */

const loadIndicatorUrl = dataUrl(
  transpile(read("../../src/components/common/LoadIndicator.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"react\/jsx-runtime"/, `from "${jsxRuntimeUrl}"`)
    .replace(/from\s+"@\/lib\/vitals-format"/, `from "${vitalsFormatUrl}"`),
);

// The card's only UI dependency is the Badge primitive; a real React element
// keeps the rendered markup comparable to the app's.
const uiUrl = dataUrl(`
import { createElement } from "${reactUrl}";
export function Badge({ tone = "gray", children }) {
  return createElement("span", { "data-badge-tone": tone }, children);
}
`);

const companyCardUrl = dataUrl(
  transpile(read("../../src/components/common/CompanyDirectoryCard.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"react\/jsx-runtime"/, `from "${jsxRuntimeUrl}"`)
    .replace(/from\s+"@\/components\/ui"/, `from "${uiUrl}"`)
    .replace(/from\s+"@\/lib\/company-directory"/, `from "${companyDirectoryUrl}"`),
);

const { LoadIndicator } = await import(loadIndicatorUrl);
const { CompanyDirectoryCard } = await import(companyCardUrl);
const { createElement: h } = await import(reactUrl);
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

/* ══ 1. Vitals/system pair ════════════════════════════════════════════════ */

const systemMonitor = read("../../src/components/sections/SystemMonitorSection.tsx");
const workspaceVitals = read("../../src/components/WorkspaceVitals.tsx");
const vitalsSection = read("../../src/components/sections/VitalsSection.tsx");

test("both vitals views read the host snapshot through the one client", () => {
  for (const [name, src] of [
    ["SystemMonitorSection", systemMonitor],
    ["WorkspaceVitals", workspaceVitals],
    ["VitalsSection", vitalsSection],
  ]) {
    assert.match(
      src,
      /import\s*\{[^}]*fetchSystemVitals[^}]*\}\s*from\s*"@\/lib\/systemMonitor"/s,
      `${name} must import the shared host client, not re-implement it`,
    );
    assert.doesNotMatch(
      src,
      /get\(["'`]\/system\/vitals/,
      `${name} must not call the endpoint behind the shared client`,
    );
  }
  // The unique reads stay unique: the full screen owns history/alerts/processes,
  // the strip owns connectivity/console stats.
  assert.match(systemMonitor, /fetchSystemHistory/);
  assert.match(systemMonitor, /fetchSystemAlerts/);
  assert.match(systemMonitor, /fetchSystemProcesses/);
  assert.doesNotMatch(workspaceVitals, /fetchSystemHistory|fetchSystemAlerts|fetchSystemProcesses/);
  assert.match(workspaceVitals, /fetchConnectivity/);
  assert.match(workspaceVitals, /fetchConsoleStats/);
  assert.doesNotMatch(systemMonitor, /fetchConnectivity|fetchConsoleStats/);
});

test("both vitals views render the shared formatting and load indicator", () => {
  for (const [name, src] of [
    ["SystemMonitorSection", systemMonitor],
    ["WorkspaceVitals", workspaceVitals],
  ]) {
    assert.match(
      src,
      /from\s+"@\/lib\/vitals-format"/,
      `${name} must use the one load/format owner`,
    );
    assert.match(
      src,
      /from\s+"@\/components\/common\/LoadIndicator"/,
      `${name} must render the shared load indicator`,
    );
    assert.doesNotMatch(
      src,
      /function formatGiB\(|function ramTone\(/,
      `${name} must not keep a local copy of the shared helpers`,
    );
  }
});

test("loadTone never paints an unreported load green", () => {
  assert.equal(vitalsFormat.loadTone(null), "gray");
  assert.equal(vitalsFormat.loadTone(Number.NaN), "gray");
  assert.equal(vitalsFormat.loadTone(0), "green");
  assert.equal(vitalsFormat.loadTone(69), "green");
  assert.equal(vitalsFormat.loadTone(70), "amber");
  assert.equal(vitalsFormat.loadTone(89), "amber");
  assert.equal(vitalsFormat.loadTone(90), "red");
  assert.equal(vitalsFormat.loadTone(100), "red");
});

test("formatGiB keeps a measured zero and refuses an absent reading", () => {
  assert.equal(vitalsFormat.formatGiB(0), "0 GiB");
  assert.equal(vitalsFormat.formatGiB(1536), "1.5 GiB");
  assert.equal(vitalsFormat.formatGiB(null), "—");
  assert.equal(vitalsFormat.formatGiB(-1), "—");
  assert.equal(vitalsFormat.formatGiB(Number.NaN), "—");
});

test("the load bar renders the measured percentage and the absence in words", () => {
  const measured = renderToStaticMarkup(
    h(LoadIndicator, { percent: 92.5, label: "RAM usage" }),
  );
  // The meter is the native <progress>; the painted bar is aria-hidden, so the
  // platform supplies the role, the range and the value.
  assert.match(measured, /<progress\b/);
  assert.doesNotMatch(measured, /role="progressbar"/);
  assert.match(measured, /value="93"/);
  assert.match(measured, /max="100"/);
  assert.match(measured, /aria-label="RAM usage 92\.5 percent"/);
  assert.match(measured, /aria-valuetext="RAM usage: 92\.5%"/);
  assert.match(measured, /aria-hidden="true"[\s\S]*width:92\.5%/);
  assert.match(measured, /bg-red-500/);

  const absent = renderToStaticMarkup(
    h(LoadIndicator, { percent: null, label: "RAM usage" }),
  );
  assert.match(absent, /<progress\b/);
  assert.doesNotMatch(absent, /value="/, "an absent reading has no value");
  assert.match(absent, /aria-valuetext="RAM usage: not reported"/);
  assert.match(absent, /width:0%/);
  assert.match(absent, /bg-muted-foreground\/40/);

  const dot = renderToStaticMarkup(
    h(LoadIndicator, { percent: 71, label: "Host RAM", variant: "dot" }),
  );
  assert.match(dot, /role="img"/);
  assert.match(dot, /aria-label="Host RAM: 71\.0%"/);
  assert.match(dot, /bg-amber-500/);
});

/* ══ 2. Company directory pair ════════════════════════════════════════════ */

const companySection = read("../../src/components/sections/CompanySection.tsx");
const companyWorkspace = read("../../src/components/workspace/CompanyWorkspacePanel.tsx");
const companyClient = read("../../src/lib/company.ts");
const workspaceClient = read("../../src/lib/workspace-api.ts");

test("each company directory keeps exactly one list client and no raw fetch", () => {
  assert.match(companySection, /import \* as api from "@\/lib\/company"/);
  assert.equal(
    (companySection.match(/api\.listCompanies\(/g) ?? []).length,
    1,
    "the Company OS directory must read its registry through the one client",
  );
  assert.match(companyWorkspace, /createWorkspaceApi/);
  assert.equal(
    (companyWorkspace.match(/client\.listCompanies\(/g) ?? []).length,
    1,
    "the workspace directory must read its registry through the one client",
  );
  for (const [name, src] of [
    ["CompanySection", companySection],
    ["CompanyWorkspacePanel", companyWorkspace],
  ]) {
    assert.doesNotMatch(src, /\bfetch\(/, `${name} must not bypass its client`);
  }
  // The two registries are different resources and stay that way.
  assert.match(companyClient, /get<unknown>\("\/companies"\)/);
  assert.match(workspaceClient, /`\$\{PLUGIN\}\/companies`/);
});

test("both company directories render the shared row and adapter", () => {
  for (const [name, src] of [
    ["CompanySection", companySection],
    ["CompanyWorkspacePanel", companyWorkspace],
  ]) {
    assert.match(
      src,
      /components\/common\/CompanyDirectoryCard/,
      `${name} must render the shared company row`,
    );
    assert.match(
      src,
      /lib\/company-directory/,
      `${name} must adapt its DTO into the shared entry`,
    );
  }
});

test("the company adapters carry the same row shape from both registries", () => {
  assert.deepEqual(
    companyDirectory.companyOsEntry({
      company_id: "co-1",
      name: "Apex Systems",
      archetype: "company",
      state: "active",
    }),
    { id: "co-1", name: "Apex Systems", archetype: "company", status: "active" },
  );
  assert.deepEqual(
    companyDirectory.workspaceCompanyEntry({
      id: "ws-1",
      name: "Apex Studio",
      archetype: "design_studio",
      status: "paused",
    }),
    { id: "ws-1", name: "Apex Studio", archetype: "design_studio", status: "paused" },
  );
});

test("company status tone is never green for an unknown status", () => {
  assert.equal(companyDirectory.companyStatusTone("active"), "green");
  assert.equal(companyDirectory.companyStatusTone("running"), "green");
  assert.equal(companyDirectory.companyStatusTone("paused"), "amber");
  assert.equal(companyDirectory.companyStatusTone("draft"), "amber");
  assert.equal(companyDirectory.companyStatusTone("retired"), "gray");
  assert.equal(companyDirectory.companyStatusTone(""), "gray");
});

test("the company card renders the overlapping fields and only its own extras", () => {
  const entry = {
    id: "co-1",
    name: "Apex Systems",
    archetype: "software_agency",
    status: "active",
  };
  const card = renderToStaticMarkup(
    h(CompanyDirectoryCard, {
      entry,
      variant: "card",
      onSelect: () => {},
      meta: h("span", null, "3 bots · 2 projects"),
      action: h("span", null, "View full company →"),
    }),
  );
  assert.match(card, /Apex Systems/);
  assert.match(card, /software agency/);
  assert.match(card, /active/);
  assert.match(card, /data-badge-tone="green"/);
  assert.match(card, /3 bots · 2 projects/);
  assert.match(card, /View full company →/);

  const chip = renderToStaticMarkup(
    h(CompanyDirectoryCard, { entry, active: true, onSelect: () => {} }),
  );
  assert.match(chip, /aria-pressed="true"/);
  assert.match(chip, /data-badge-tone="green"/);
});
