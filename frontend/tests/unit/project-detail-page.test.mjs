// project-detail-page.test.mjs - the Projects tab is a list page, and a
// project's full detail is its own page.
//
// The operator asked for exactly this split: the Projects tab shows only the
// project list, and "View more" on a project opens everything about it on a
// page instead of a side-by-side pane. What a later cleanup could quietly
// break, and what this pins:
//
//   * the list and the project page never render together;
//   * opening a project is a real history step (push), while a panel change
//     is a disclosure (replace) and a deep-link request is already in the URL
//     (replace);
//   * Back/Forward re-derive the page from the URL, not from stale state;
//   * the `?project=&panel=` deep link and the `/projects/:id` alias both
//     still land on the same project page.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");

const section = read("../../src/components/sections/ProjectsSection.tsx");
const app = read("../../src/App.tsx");

const between = (source, start, end) => {
  const from = source.indexOf(start);
  assert.notEqual(from, -1, `missing start marker: ${start}`);
  const to = source.indexOf(end, from);
  assert.notEqual(to, -1, `missing end marker: ${end}`);
  return source.slice(from, to);
};

test("the list and the project page are mutually exclusive", () => {
  const listAt = section.indexOf("{!open && (");
  const pageAt = section.indexOf("{open && (");
  assert.notEqual(listAt, -1, "the list renders when no project is open");
  assert.notEqual(pageAt, -1, "the project page renders when one is");
  assert.ok(listAt < pageAt, "one page at a time, in render order");
  assert.match(section, /data-slot="project-page"/, "the project page is its own surface");
  assert.doesNotMatch(section, /<MasterDetail/, "no side-by-side pane remains");
  // The list page is what the operator sees by default.
  assert.doesNotMatch(section, /detail=\{/, "the detail is no longer handed to a two-pane layout");
});

test("the card's View more opens the project page through one helper", () => {
  assert.match(section, /View more/);
  assert.match(section, /onClick=\{\(\) => void toggle\(p\)\}/);
  assert.match(
    between(section, "const toggle = async", "const act = async"),
    /openInspector\(project\.id\)/,
    "the card opens the project page, not a hidden accordion",
  );
  assert.match(
    section,
    /const openInspector = useCallback\(\s*\(\s*projectId: string,\s*tab\?: InspectorTab,\s*options\?: \{ history\?: "push" \| "replace" \| "none" \},/,
    "one helper owns selection, panel and URL",
  );
});

test("opening pushes, disclosures replace, deep links replace", () => {
  const pageWriter = between(section, "const reflectProjectPage", "const resolveInspectorPanel");
  assert.match(pageWriter, /if \(mode === "push"\) window\.history\.pushState\(null, "", next\)/);
  assert.match(pageWriter, /else window\.history\.replaceState\(null, "", next\)/);
  assert.match(
    pageWriter,
    /url\.searchParams\.set\("view", "projects"\)/,
    "the canonical URL keeps the view",
  );
  assert.match(pageWriter, /url\.searchParams\.set\("project", projectId\)/);
  assert.match(pageWriter, /url\.searchParams\.delete\("project"\)/, "closing clears the project");

  const panelWriter = between(section, "const reflectProjectPanel", "const reflectProjectPage");
  assert.doesNotMatch(panelWriter, /pushState/, "a panel change is not a page visit");

  // A jump between panels of the project already on screen replaces; only a
  // project that was not open gets a history entry.
  assert.match(
    between(section, "const openInspector = useCallback", "const closeProjectPage"),
    /openRef\.current === projectId \? "replace" : "push"/,
  );

  // A request already named the project in the URL, so it replaces.
  assert.match(
    section,
    /openInspector\(request\.projectId, request\.tab, \{ history: "replace" \}\)/,
    "a deep link does not stack a second history entry",
  );
});

test("Back/Forward re-derive the page from the URL", () => {
  assert.match(section, /window\.addEventListener\("popstate", onPopState\)/);
  assert.match(section, /window\.removeEventListener\("popstate", onPopState\)/);
  const listener = between(section, "const onPopState = () => {", "window.addEventListener");
  assert.match(listener, /projectPanelsFromUrl\(window\.location\.search\)/);
  assert.match(listener, /setOpen\(fromUrl\.projectId\)/);
  assert.match(listener, /setOpen\(null\)/, "back to the list closes the page");
});

test("the back control returns to the list URL", () => {
  assert.match(section, /Back to projects/);
  assert.match(
    section,
    /const closeProjectPage = useCallback\(\(\) => \{\s*setOpen\(null\);\s*setProjectPanels\(\(current\) => \(\{ \.\.\.current, projectId: null \}\)\);\s*reflectProjectPage\(null, null, "push"\);/,
  );
});

test("the ?panel= deep link still selects the requested section", () => {
  assert.match(section, /projectPanelsFromUrl\(window\.location\.search\)/);
  assert.match(
    section,
    /return tab \?\? \(fromUrl\.projectId === projectId \? fromUrl\.panel : "overview"\)/,
    "a panel only applies to the project it was opened for",
  );
  assert.match(section, /initialTab=\{inspectedTab\}/);
});

test("the list chrome belongs to the list page only", () => {
  // The page header, fleet summary and create form are list-page furniture:
  // rendering them above a project page was visible clutter (live-checked).
  assert.match(section, /\{!open && \(\s*<PageHeader/);
  assert.match(section, /\{!open && \(\s*<ProjectSummaryStrip/);
  assert.match(section, /\{!open && createOpen && \(/);
});

test("the /projects/:id alias lands on the same page", () => {
  assert.match(app, /path="\/projects\/:projectId"/);
  assert.match(app, /function ProjectPageAliasRoute\(\)/);
  assert.match(app, /<Navigate to=\{projectViewUrl\(id\)\} replace \/>/);
  assert.match(
    app,
    /path="\/projects" element=\{<Navigate to=\{workspaceViewUrl\("projects"\)\} replace \/>\}/,
  );
  // A blank id is not a project.
  assert.match(
    app,
    /if \(id\.trim\(\) === ""\) \{\s*return <Navigate to=\{workspaceViewUrl\("projects"\)\} replace \/>;/,
  );
});
