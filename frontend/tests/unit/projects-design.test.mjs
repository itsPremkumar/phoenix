// projects-design.test.mjs — the Projects command center's contract.
//
// The redesign moved the surface from a wall of expandable cards to a
// master-detail hub, and this file pins the two things a redesign is allowed
// to change and the things it is not:
//
//   * allowed to change: the layout, the hierarchy, the visual language;
//   * never allowed to change: which reads, mutations and destinations exist.
//
// The retention test is deliberately a list of every capability the old
// surface had, so a later "cleanup" of one card cannot quietly delete a read.
// The forbidden-construct scan parses the real files rather than grepping for
// `!`, because a non-null assertion is a type escape and a `!==` is not.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");
const section = read("../../src/components/sections/ProjectsSection.tsx");
const projectDir = new URL("../../src/components/projects/", import.meta.url);
const projectFiles = readdirSync(projectDir)
  .filter((name) => /\.(ts|tsx)$/.test(name))
  .map((name) => ({
    name: `src/components/projects/${name}`,
    source: readFileSync(new URL(name, projectDir), "utf8"),
  }));
const projectSources = projectFiles.map((file) => file.source).join("\n");
const combined = `${section}\n${projectSources}`;

// --------------------------------------------------------------- retention

test("every read, mutation and destination from the old surface is still referenced", () => {
  const retained = [
    // reads
    "listProjects(",
    "listProjectAgents(",
    "projectThreads(",
    "projectRooms(",
    "projectCompanyIndex(",
    "listCompanies(",
    "listWorkspaceDir(",
    // mutations
    "createProject(",
    "updateProject(",
    "archiveProject(",
    "restoreProject(",
    "deleteProject(",
    "attachProjectAgents(",
    "detachProjectAgent(",
    "confirmProjectAgents(",
    "updateCollaboration(",
    "moveThread(",
    // deep panels mounted by the section
    "ProjectOverviewPanel",
    "ProjectCrewPanel",
    "ProjectInspectorSection",
    // shell wiring
    "onOpenThread",
    "onOpenRoom",
    "onOpenProjectBoard",
    "onOpenCompany",
    "onOpenLiveProject",
    "onThreadsChanged",
    "openProjectRequest",
    "onOpenProjectRequestHandled",
    // the one-shot inspector entries
    "openInspector(p.id)",
    'openInspector(p.id, "memory")',
    'openInspector(p.id, "conversations")',
    // the real deep-link builders
    "projectViewUrl(",
    "boardViewUrl(",
    "roomViewUrl(",
    "companyViewUrl(",
    "botDetailUrl(",
    // filters and dialogs
    "shapeFilter",
    "companyFilter",
    "botFilter",
    "FolderPicker",
    "ConfirmDialog",
  ];
  for (const token of retained) {
    assert.ok(combined.includes(token), `the redesign dropped ${JSON.stringify(token)}`);
  }
});

// ------------------------------------------------------------ presentation

test("no raw JSON <pre> remains; unprojected fields are labelled rows in a details", () => {
  assert.doesNotMatch(combined, /<pre[\s>]/, "a <pre> is raw JSON by another name");
  assert.match(section, /<details/, "unprojected presentation fields need a disclosure");
  assert.match(section, /presentationRows\(p\.presentation\)/, "and readable rows inside it");
});

test("the page is a command center: header, summary strip, master-detail", () => {
  const summary = projectFiles.find((file) => file.name.endsWith("ProjectSummaryStrip.tsx"));
  assert.ok(summary, "the summary strip is its own focused component");
  assert.match(section, /<PageHeader/);
  assert.match(section, /title="Projects"/);
  assert.match(section, /New project/);
  assert.match(section, /Refresh/);
  assert.match(section, /<ProjectSummaryStrip/);
  assert.match(summary.source, /grid-cols-2/, "2-up on mobile");
  assert.match(summary.source, /lg:grid-cols-4/, "4 wide on desktop");
  assert.match(combined, /focus-visible:ring-agent-line-focus/, "interactive elements carry a focus ring");
});

// ----------------------------------------------------------- master-detail

test("a list selection drives the detail pane", () => {
  assert.match(section, /MasterDetail[\s\S]*from "@\/components\/patterns"/);
  assert.match(section, /<MasterDetail/);
  assert.match(section, /listLabel="Projects"/);
  assert.match(section, /aria-current=\{selected \? "true" : undefined\}/, "the selected row is announced");
  assert.match(section, /onClick=\{\(\) => void toggle\(p\)\}/, "the row selects the project");
  assert.match(
    section,
    /const selectedProject = projects\.find\(\(project\) => project\.id === open\)/,
    "the detail follows the selection",
  );
  assert.match(section, /projects\s*\.filter\(\(p\) => p\.id === open\)/, "only the selected project renders");
  assert.match(section, /\{open === p\.id && \(/, "the detail body is guarded by the selection");
  assert.match(section, /detail=\{/, "the detail is handed to the layout");
  assert.match(section, /empty=\{/, "and the no-selection state is explicit");
});

test("a failed list read renders the reason and Retry, never the empty state", () => {
  const list = section.slice(section.indexOf('listLabel="Projects"'), section.indexOf("empty={"));
  assert.match(
    list,
    /projects\.length === 0 \? \(\s*error \? \(\s*<UnavailableNotice[^>]*reason=\{error\}[^>]*onRetry=\{\(\) => void load\(\)\}/,
    "an errored empty list must show the reason and a retry, not 'No projects yet'",
  );
  const errorBranch = list.indexOf('<UnavailableNotice what="the project list"');
  const emptyBranch = list.indexOf("<EmptyState");
  assert.notEqual(errorBranch, -1, "the error branch exists");
  assert.notEqual(emptyBranch, -1, "the empty branch still exists for a real empty answer");
  assert.ok(errorBranch < emptyBranch, "the error branch is chosen first");
});

// ---------------------------------------------------------------- counts

test("a null count renders 'not reported', never 0", () => {
  const source = read("../../src/components/projects/project-presentation.ts");
  const compiled = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", compiled)(exports);

  assert.equal(exports.formatCount(null), "not reported");
  assert.equal(exports.formatCount(0), "0", "a real zero is a measurement");
  assert.equal(exports.formatCount(3), "3");

  // A partial read is a lower bound: zero confirmed plus unread rows is NOT 0.
  assert.equal(exports.partialCount(0, 2), null);
  assert.equal(exports.partialCount(3, 2), 3);
  assert.equal(exports.partialCount(0, 0), 0);

  const summary = projectFiles.find((file) => file.name.endsWith("ProjectSummaryStrip.tsx"));
  assert.ok(summary, "the summary strip exists");
  assert.match(summary.source, /formatCount\(tile\.value\)/);
  assert.doesNotMatch(summary.source, /tile\.value \?\? 0/, "an absent count is never defaulted to zero");
  assert.match(summary.source, /Board tasks/);
});

// -------------------------------------------------------------- destructive

test("delete goes through ConfirmDialog", () => {
  assert.match(section, /<ConfirmDialog/);
  assert.match(section, /open=\{confirm !== null\}/);
  assert.match(section, /onConfirm=\{async \(\) =>/);
  assert.match(
    section,
    /run: \(\) => act\(\(\) => deleteProject\(p\.id\), "Deleted\."\)/,
    "the confirmed action is the real delete, unchanged",
  );
  for (const file of [{ name: "ProjectsSection.tsx", source: section }, ...projectFiles]) {
    assert.doesNotMatch(
      file.source,
      /window\.confirm|window\.alert/,
      `${file.name} uses a blocking browser dialog`,
    );
  }
});

// --------------------------------------------------------------- forbidden

test("no forbidden construct in the redesigned surface", () => {
  const files = [{ name: "ProjectsSection.tsx", source: section }, ...projectFiles];
  for (const file of files) {
    assert.doesNotMatch(file.source, /@ts-ignore|@ts-expect-error/, `${file.name} suppresses a type error`);
    assert.doesNotMatch(file.source, /\bas any\b/, `${file.name} erases its type with 'as any'`);
    assert.doesNotMatch(file.source, /as unknown as/, `${file.name} double-casts`);
    assert.doesNotMatch(file.source, /eslint-disable/, `${file.name} suppresses a lint`);
    assert.doesNotMatch(file.source, /\bdebugger\b/, `${file.name} commits a debugger`);
    assert.doesNotMatch(file.source, /text-\[\d+px\]/, `${file.name} invents a type size below the scale`);
    assert.doesNotMatch(
      file.source,
      /\b(?:bg|text|border|ring|from|to)-(?:red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|slate|gray|zinc|neutral|stone)-\d{2,3}\b/,
      `${file.name} uses a raw palette class instead of a semantic token`,
    );

    // Non-null assertions are a type escape even though they are not text
    // suppression: parse the file so `!==` and `!condition` are not mistaken
    // for `value!`.
    const sourceFile = ts.createSourceFile(
      file.name,
      file.source,
      ts.ScriptTarget.Latest,
      true,
      file.name.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
    );
    const offenders = [];
    const visit = (node) => {
      if (ts.isNonNullExpression(node)) offenders.push(node.expression.getText(sourceFile));
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
    assert.deepEqual(offenders, [], `${file.name} asserts non-null: ${offenders.join(", ")}`);
  }
});
