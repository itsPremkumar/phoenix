// companies-design.test.mjs - the Companies command center contract.
//
// The redesign reorganises the section into a page header, a summary strip, a
// master/detail list and a six-tab company hub. A redesign is exactly where
// capabilities disappear quietly, so this suite pins the two things that must
// survive it: every read/action/link the old section offered, and the honesty
// rules (a failed read is not an empty state; an unknown count is not zero).
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");
const section = read("../../src/components/sections/CompanySection.tsx");
const companyClient = read("../../src/lib/company.ts");
const companiesDir = new URL("../../src/components/companies/", import.meta.url);
const companySources = readdirSync(companiesDir)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [`companies/${file}`, readFileSync(new URL(file, companiesDir), "utf8")]);
const sources = [["sections/CompanySection.tsx", section], ...companySources];
const combined = sources.map(([, source]) => source).join("\n");
// Formatting is not behaviour: `api\n  .listArchetypes()` is the same read.
const normalized = combined.replace(/\bapi\s*\.\s*/g, "api.");

/* ── Render the pure primitives for real ─────────────────────────────────── */

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;
const jsxRuntimeUrl = resolveUrl("react/jsx-runtime");
const stateUrl = dataUrl(
  ts
    .transpileModule(read("../../src/components/companies/company-state.tsx"), {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
        jsx: ts.JsxEmit.ReactJSX,
      },
    })
    .outputText.replace(/from\s+"react\/jsx-runtime"/, `from "${jsxRuntimeUrl}"`),
);
const state = await import(stateUrl);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

/* ── 1. Retention: the inventory is still reachable ─────────────────────── */

// [what the operator could do, the code that proves it still exists]
const RETAINED = [
  ["the company registry read", "api.listCompanies("],
  ["the company overview read", "api.getCompany("],
  ["the archetype catalogue read", "api.listArchetypes("],
  ["the org-chart preview", "api.previewBlueprint("],
  ["company creation", "api.createCompany("],
  ["hiring/assigning a bot", "api.hireEmployee("],
  ["promotion", "api.promoteEmployee("],
  ["termination", "api.terminateEmployee("],
  ["creating a work card", "api.createWorkItem("],
  ["moving a work card", "api.moveWorkItem("],
  ["creating a group room", "api.createGroup("],
  ["announcing to a room", "api.announce("],
  ["linking a project", "api.attachProject("],
  ["the tick ledger read", "api.listTicks("],
  ["running one tick", "api.runTick("],
  ["loop policy changes", "api.setLoopPolicy("],
  ["charter edits", "api.patchCompany("],
  ["company deletion", "api.deleteCompany("],
  ["approval decisions", "api.decideApproval("],
  ["archiving", "api.archiveCompany("],
  ["the project catalogue read", "listProjects("],
  ["the project drill-down", "onOpenProjectDetails(p.project_id)"],
  ["the project board link", "onOpenProjectBoard(p.project_id)"],
  ["the room link", "onOpenRoom("],
  ["the employee bot shortcut", "onOpenEmployeeBot(e.agent_handle)"],
  ["the employee's canonical bot link", "href={botDetailUrl(e.agent_handle)}"],
  ["the missing-profile warning", "roster.missing_profiles.some("],
  ["the Bots workspace shortcut", "onOpenBots"],
  ["company workspace navigation", "onOpenCompanyWorkspace"],
  ["the one-shot company request", "openCompanyRequest"],
  ["acknowledging that request", "onOpenCompanyRequestHandled"],
  ["the workspace directory", "CompanyWorkspacePanel"],
  ["the charter", "charter"],
  ["employments", "employments"],
  ["the org chart", "OrgChart"],
  ["projects", "projects"],
  ["the board", "board"],
  ["messages", "messages"],
  ["budget", "budget"],
  ["the perpetual loop", "loop"],
  ["approvals", "approvals"],
  ["archive", "archive"],
  ["refresh", "Refresh"],
];

test("every read, action and link from the inventory is still reachable", () => {
  for (const [label, needle] of RETAINED) {
    assert.ok(normalized.includes(needle), `lost ${label} (expected to find ${needle})`);
  }
});

/* ── 2. No raw JSON block ────────────────────────────────────────────────── */

test("no raw JSON <pre> block is rendered anywhere", () => {
  for (const [name, source] of sources) {
    assert.doesNotMatch(source, /<pre[\s>]/, `${name} renders a raw <pre> block`);
  }
  assert.doesNotMatch(
    combined,
    /JSON\.stringify\([^)]*null,\s*2\)/,
    "pretty-printed JSON is not a UI",
  );
});

/* ── 3. The tab contract and the failed-read state ──────────────────────── */

test("the hub tab contract is Overview, Workforce, Projects, Board, Messages, Settings", () => {
  const body = /const PANELS[\s\S]*?=\s*\[([\s\S]*?)\];/.exec(section)?.[1] ?? "";
  const labels = [...body.matchAll(/label:\s*"([^"]+)"/g)].map((match) => match[1]);
  assert.deepEqual(labels, ["Overview", "Workforce", "Projects", "Board", "Messages", "Settings"]);
  // Deep links from the old eight-panel contract still land somewhere real.
  for (const legacy of ["work", "groups", "budget", "loop", "approvals"]) {
    assert.match(
      section,
      new RegExp(`case "${legacy}":`),
      `legacy panel ${legacy} must map to a tab`,
    );
  }
});

test("a failed company read renders the reason and Retry, never the empty state", () => {
  const markup = renderToStaticMarkup(
    h(state.CompanyReadState, {
      what: "this company",
      error: "Gateway unavailable",
      onRetry: () => {},
      empty: h("p", null, "Nothing here yet"),
      children: h("p", null, "Company hub"),
    }),
  );
  assert.match(markup, /Could not read this company/);
  assert.match(markup, /Gateway unavailable/);
  assert.match(markup, /Try again/);
  assert.doesNotMatch(markup, /Nothing here yet/, "a failure is not an empty state");
  assert.doesNotMatch(markup, /Company hub/, "a failure does not render as content");

  const empty = renderToStaticMarkup(
    h(state.CompanyReadState, {
      what: "this company",
      loading: false,
      error: null,
      empty: h("p", null, "Nothing here yet"),
    }),
  );
  assert.match(empty, /Nothing here yet/);
  assert.doesNotMatch(empty, /Could not read/);
});

/* ── 4. Unknown is not zero ──────────────────────────────────────────────── */

test("an unknown count renders 'not reported', never 0", () => {
  const unknown = renderToStaticMarkup(h(state.MeasuredCount, { value: null }));
  assert.match(unknown, /not reported/);
  assert.doesNotMatch(unknown, />0</, "an unknown count must not render as zero");

  const zero = renderToStaticMarkup(h(state.MeasuredCount, { value: 0 }));
  assert.match(zero, />0</, "a measured zero is still a measurement");

  // The summary strip hands unknown figures to the renderer as null.
  assert.match(section, /active_headcount\s*\?\?\s*null/);
  assert.match(section, /project_count\s*\?\?\s*null/);
  assert.match(combined, /work\.reachable\s*\?\s*\(work\.open_items\s*\?\?\s*null\)\s*:\s*null/);
});

/* ── 5. Archive is confirmed ─────────────────────────────────────────────── */

test("archive goes through ConfirmDialog and the canonical archive route", () => {
  assert.match(combined, /import \{ ConfirmDialog \}/);
  assert.match(combined, /<ConfirmDialog/);
  assert.match(combined, /title="Archive this company\?"/);
  assert.match(combined, /onConfirm=\{archiveCompany\}/);
  assert.doesNotMatch(combined, /window\.confirm/);

  // The dedicated lifecycle route owns `archived_at` and the loop shutdown;
  // the generic state patch only writes `state`, so archive must not use it.
  assert.match(
    companyClient,
    /export async function archiveCompany\(companyId: string\)/,
    "the client exposes the archive wrapper",
  );
  assert.match(
    companyClient,
    /\/companies\/\$\{encodeURIComponent\(companyId\)\}\/archive/,
    "the wrapper targets the canonical archive route",
  );
  assert.match(companyClient, /\/archive`,\s*"POST"/, "archive is a POST");
  assert.match(normalized, /api\.archiveCompany\(/, "the section calls the wrapper");
  assert.doesNotMatch(
    normalized,
    /setCompanyState\([^)]*"archived"\)/,
    "archive never falls back to the generic state route",
  );
});

/* ── 6. Narrow layout ───────────────────────────────────────────────────── */

test("below lg the detail replaces the list and offers a back control", () => {
  assert.match(section, /<MasterDetail/, "the two-pane pattern owns the narrow behaviour");
  assert.match(section, /lg:hidden/, "the back control is narrow-only");
  assert.match(
    section,
    /<button[\s\S]{0,400}?lg:hidden[\s\S]{0,400}?All companies/,
    "the detail pane has an All companies back control",
  );
});

/* ── 7. Forbidden constructs ────────────────────────────────────────────── */

const FORBIDDEN = [
  ["window.confirm", /window\.confirm/],
  ["window.alert", /window\.alert/],
  ["@ts-ignore", /@ts-ignore/],
  ["@ts-expect-error", /@ts-expect-error/],
  ["as any", /\bas any\b/],
  ["as unknown as", /as unknown as/],
  ["a lint suppression", /eslint-disable/],
  ["a 10px label", /text-\[10px\]/],
  ["an 11px label", /text-\[11px\]/],
  [
    "a raw palette colour",
    /\b(?:bg|text|border|from|via|to|ring|fill|stroke)-(?:red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|slate|gray|zinc|neutral|stone|white|black)-\d{2,3}\b/,
  ],
  ["a gradient", /\bbg-gradient-to-/],
  ["a committed debugger", /\bdebugger\b/],
  ["an emoji", /[\u{1F300}-\u{1FAFF}]/u],
  ["a non-null assertion", /(?:\w|\)|\])!(?=[.;,)\]])|!(?=\.)/],
];

test("no forbidden construct in the redesigned sources", () => {
  for (const [name, source] of sources) {
    for (const [label, pattern] of FORBIDDEN) {
      assert.doesNotMatch(source, pattern, `${name} contains ${label}`);
    }
  }
});
