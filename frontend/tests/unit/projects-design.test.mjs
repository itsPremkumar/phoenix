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
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");
const section = read("../../src/components/sections/ProjectsSection.tsx");
const detailPanel = read("../../src/components/projects/project-detail-panel.tsx");
const staffingPanel = read("../../src/components/projects/project-staffing-panel.tsx");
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
    "toggleInspector(p.id)",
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
  assert.match(
    section,
    /refreshProjectRead\(\s*projectId,\s*projectThreads,\s*setThreads,\s*setThreadsErrors,\s*setThreadsLoading,?\s*\)/,
    "project thread reads still pass through the shared read-state handler",
  );
  assert.match(
    section,
    /refreshProjectRead\(\s*projectId,\s*projectRooms,\s*setRoomsByProject,\s*setRoomsErrors,\s*setRoomsLoading,?\s*\)/,
    "project room reads still pass through the shared read-state handler",
  );
});

// ------------------------------------------------------------ presentation

test("no raw JSON <pre> remains; unprojected fields are labelled rows in a details", () => {
  assert.doesNotMatch(combined, /<pre[\s>]/, "a <pre> is raw JSON by another name");
  assert.match(detailPanel, /<details/, "unprojected presentation fields need a disclosure");
  assert.match(detailPanel, /presentationRows\(p\.presentation\)/, "and readable rows inside it");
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
  assert.match(
    combined,
    /focus-visible:ring-agent-line-focus/,
    "interactive elements carry a focus ring",
  );
});

// ------------------------------------------------------------- project page

test("a project row opens the project page", () => {
  // The Projects tab is the list; the project is a page of its own. The two
  // never render together, which is what replaced the master-detail pane.
  assert.match(section, /\{!open && \(/, "the list is the no-selection page");
  assert.match(section, /\{open && \(/, "a selection renders the project page");
  assert.match(section, /data-slot="project-page"/);
  assert.match(
    section,
    /aria-current=\{selected \? "true" : undefined\}/,
    "the selected row is announced",
  );
  assert.match(section, /onClick=\{\(\) => void toggle\(p\)\}/, "the row opens the project");
  assert.match(
    section,
    /const selectedProject = projects\.find\(\(project\) => project\.id === open\)/,
    "the page follows the selection",
  );
  assert.match(
    section,
    /projects\s*\.filter\(\(p\) => p\.id === open\)/,
    "only the selected project renders",
  );
  assert.match(section, /\{open === p\.id && \(/, "the detail body is guarded by the selection");
  assert.match(section, /View more/, "the card says how to reach the page");
  assert.doesNotMatch(section, /<MasterDetail/, "no side-by-side pane remains");
});

test("a failed list read renders the reason and Retry, never the empty state", () => {
  const list = section.slice(
    section.indexOf('<section aria-label="Find a project"'),
    section.indexOf("{open && ("),
  );
  assert.match(
    list,
    /projects\.length === 0 \? \(\s*error \? \(\s*<UnavailableNotice[^>]*reason=\{error\}[^>]*onRetry=\{\(\) => void load\(\)\}/,
    "an errored empty list must show the reason and a retry, not 'No projects yet'",
  );
  const errorBranch = list.search(/<UnavailableNotice\s+what="the project list"/);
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
  assert.doesNotMatch(
    summary.source,
    /tile\.value \?\? 0/,
    "an absent count is never defaulted to zero",
  );
  assert.match(summary.source, /Board tasks/);
});

// -------------------------------------------------------------- destructive

test("delete goes through the shared pending-action dialog", () => {
  const dialog = read("../../src/components/primitives/overlays/ConfirmDialog.tsx");
  assert.match(section, /<PendingActionDialog\s+pending=\{confirm\}/);
  assert.match(section, /onClose=\{\(\) => setConfirm\(null\)\}/);
  assert.match(dialog, /export function PendingActionDialog/);
  assert.match(dialog, /await pending\.run\(\)/);
  assert.match(dialog, /<ConfirmDialog/);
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
    assert.doesNotMatch(
      file.source,
      /@ts-ignore|@ts-expect-error/,
      `${file.name} suppresses a type error`,
    );
    assert.doesNotMatch(file.source, /\bas any\b/, `${file.name} erases its type with 'as any'`);
    assert.doesNotMatch(file.source, /as unknown as/, `${file.name} double-casts`);
    assert.doesNotMatch(file.source, /eslint-disable/, `${file.name} suppresses a lint`);
    assert.doesNotMatch(file.source, /\bdebugger\b/, `${file.name} commits a debugger`);
    assert.doesNotMatch(
      file.source,
      /text-\[\d+px\]/,
      `${file.name} invents a type size below the scale`,
    );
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

// ------------------------------------------------------- review round 1 fixes

test("the project page can return to the list", () => {
  // Back is a real history step: the page URL is pushed on open, so the
  // control both clears the selection and restores the list URL.
  assert.match(
    section,
    /<Btn variant="ghost" onClick=\{closeProjectPage\}/,
    "the back action clears the selection",
  );
  assert.match(section, /Back to projects/);
  assert.match(
    section,
    /const closeProjectPage = useCallback\(\(\) => \{\s*setOpen\(null\);\s*setProjectPanels\(\(current\) => \(\{ \.\.\.current, projectId: null \}\)\);\s*reflectProjectPage\(null, null, "push"\);/,
    "back clears both the page and its panel URL",
  );
});

test("a failed or unread roster is never painted as an empty crew", () => {
  assert.match(
    section,
    /const membersKnown =\s*membersByProject\[p\.id\] !== undefined &&\s*!teamLoading\[p\.id\] &&\s*!teamErrors\[p\.id\]/,
    "the roster's known state is the same rule the list row uses",
  );
  assert.match(
    staffingPanel,
    /membersKnown\s*\?\s*`\(\$\{members\.length\}\)`\s*:\s*"\(not reported\)"/,
    "the heading reports a count only when it was read",
  );
  assert.match(
    staffingPanel,
    /!membersKnown \? \(\s*<p className="text-xs text-agent-ink-secondary">\s*The project team is not reported/,
    "the empty-crew sentence is gated on a successful read",
  );
  assert.match(
    section,
    /value: teamLoading\[p\.id\] \? "reading…" : "not reported"/,
    "the Agents relation says what it knows",
  );
  assert.match(section, /note: teamError \?\? "The project team has not been read\."/);
});

test("files are held per project and never shown across a switch", () => {
  assert.doesNotMatch(
    section,
    /const \[projectFiles, setProjectFiles\]/,
    "one global file array let another project's entries render under this folder",
  );
  assert.match(
    section,
    /const \[filesByProject, setFilesByProject\] = useState<\s*Record<string, Array<\{ name: string; kind: string \}>>\s*>\(\{\}\)/,
    "entries are keyed by the project they were read for",
  );
  assert.match(
    section,
    /const \[filesLoading, setFilesLoading\] = useState<Record<string, boolean>>\(\{\}\)/,
  );
  assert.match(section, /const fileEntries = filesByProject\[p\.id\] \?\? \[\]/);
  assert.match(section, /const fileError = filesErrors\[p\.id\]/);
  assert.match(section, /const fileLoading = Boolean\(filesLoading\[p\.id\]\)/);
  assert.match(detailPanel, /readProjectFiles\(p\.id, folder\)/);
  const controls = detailPanel.slice(
    detailPanel.indexOf('title="Project controls"'),
    detailPanel.indexOf('<ProjectCard title="Live project state"'),
  );
  const loadingAt = controls.indexOf("fileLoading ? (");
  const errorAt = controls.indexOf("fileError ? (");
  const emptyAt = controls.indexOf("fileEntries.length === 0 ? (");
  const listAt = controls.indexOf("fileEntries.map");
  assert.ok(loadingAt !== -1, "the files card has a loading state");
  assert.ok(
    loadingAt < errorAt && errorAt < emptyAt && emptyAt < listAt,
    "loading and failure are decided before empty or entries, so stale entries never render",
  );
});

test("every indexed company is a destination, not only the first", () => {
  assert.match(section, /const indexedCompanies = companiesByProject\?\.get\(p\.id\) \?\? \[\]/);
  assert.match(section, /const companyTargets = Array\.from\(\s*new Map\(\[/);
  assert.match(section, /\.\.\.indexedCompanies\.map\(/, "the whole index is carried");
  assert.match(
    section,
    /\.\.\.\(p\.company_id \?/,
    "and the project's own company id is not dropped",
  );
  assert.match(
    section,
    /\.\.\.companyTargets\.map\(\(company\) => \(\{/,
    "one relation per company",
  );
  assert.match(
    section,
    /href: companyViewUrl\(company\.company_id\)/,
    "each one is a real company link",
  );
});
