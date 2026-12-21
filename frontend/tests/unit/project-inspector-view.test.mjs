// project-inspector-view.test.mjs — the wiring of the Projects drill-down.
//
// The defect this pins, found by using the product: the Projects tab answered
// "which projects exist, and how many chats and bots does this one hold". Every
// other `GET /projects/{id}/*` route was unreachable from it, and the surfaces
// that did expose those reads (Workforce) keep their own project picker
// defaulting to the FIRST project — so "open my project, find its state" landed
// on someone else's project.
//
// The client contract (routes, honesty inversions) is
// `project-inspector.test.mjs`. These assertions are the WIRING, read from the
// real component sources:
//
//   * the Projects tab is a top-level tab, positioned where it was asked for;
//   * every project is listed, with single-agent vs team-crew distinguished from
//     the server's roster rather than guessed;
//   * "View more" opens one project's full read, not another accordion row;
//   * the drill-down is read-only and hands the live surface THIS project.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

const nav = read("../../src/components/NavTabs.tsx");
const views = read("../../src/lib/workspace-view.ts");
const sectionLoaders = read("../../src/lib/workspace-registry.ts");
const chatView = [
  "../../src/components/chat/WorkspaceSections.tsx",
  "../../src/components/chat/WorkspaceNavHeader.tsx",
]
  .map((path) => read(path))
  .join("\n");
const projectsSection = read("../../src/components/sections/ProjectsSection.tsx");
const inspector = read("../../src/components/sections/ProjectInspectorSection.tsx");
const inspectorLib = read("../../src/lib/project-inspector.ts");

/**
 * Wave 7.1: WORKSPACE_TABS derives from VIEW_REGISTRY in
 * lib/workspace-view.ts. Ordering assertions read the registry entries and
 * sort by tabOrder — the seat each entry carries — instead of slicing a
 * hand-listed array out of NavTabs.
 */
const registryBlock = views.slice(
  views.indexOf("export const VIEW_REGISTRY"),
  views.indexOf("] as const"),
);
const registryEntries = [...registryBlock.matchAll(/\bid: "([a-z][a-z-]*)",([\s\S]*?)(?=\bid: "[a-z][a-z-]*",|\s*$)/g)].map(
  (m) => ({ id: m[1], chunk: m[2] }),
);
const entryFor = (id) => registryEntries.find((e) => e.id === id);
function tabOrderOf(id) {
  const entry = entryFor(id);
  assert.ok(entry, `expected a registry entry for ${id}`);
  return Number(entry.chunk.match(/tabOrder: (\d+)/)?.[1]);
}

// ------------------------------------------------------------------- the tab

test("Projects is a top-level tab, not something behind More Views", () => {
  const entry = entryFor("projects");
  assert.ok(entry, "projects still declares a registry tab entry");
  assert.match(
    entry.chunk,
    /isPrimary: true/,
    "the Projects tab must be in the primary row",
  );
  // A `projects` tab that was primary AND still listed in the dropdown would
  // render twice; the registry is the single source for both surfaces.
  assert.equal(
    (registryBlock.match(/\bid: "projects",/g) || []).length,
    1,
    "projects must be declared exactly once — the primary row and the dropdown both read this list",
  );
  assert.match(nav, /VIEW_REGISTRY/, "NavTabs derives WORKSPACE_TABS from the registry");
});

test("Projects sits between the Bots and Board tabs", () => {
  // The placement that was asked for, pinned so a future reorder is a deliberate
  // change rather than an accident: Bots -> Projects -> Board.
  assert.ok(tabOrderOf("bots") < tabOrderOf("projects"), "Projects sits after Bots");
  assert.ok(tabOrderOf("projects") < tabOrderOf("kanban"), "Projects sits before Board (kanban)");
  const order = registryEntries
    .filter((e) => /isPrimary: true/.test(e.chunk))
    .sort(
      (a, b) =>
        Number(a.chunk.match(/tabOrder: (\d+)/)?.[1]) - Number(b.chunk.match(/tabOrder: (\d+)/)?.[1]),
    )
    .map((e) => e.id);
  assert.deepEqual(
    order,
    [
      "overview",
      "chat",
      "warroom",
      "bots",
      "projects",
      "company",
      "kanban",
      "messages",
      "dashboard",
      "settings",
    ],
    "the primary row order changed",
  );
});

test("the Projects tab is registered in all three places a view must be", () => {
  // A view id that exists in the tab bar but not the router, or vice versa, is
  // either unreachable or a dead render branch.
  assert.match(views, /"projects"/, "projects is in the workspace-view union");
  // The loader lives in the section registry; ChatView wraps registry loaders
  // in `dynamic(...)` and renders this bespoke branch through the map.
  assert.match(
    sectionLoaders,
    /import\("@\/components\/sections\/ProjectsSection"\)\.then\(\(m\) => \(\{ default: m\.ProjectsSection \}\)\)/,
  );
  assert.match(chatView, /SECTION_LOADERS\[entry\.id\]/);
  assert.match(chatView, /dynamic\(load/);
  assert.match(chatView, /view === "projects"/);
  assert.match(chatView, /<RegistrySection id="projects"/);
});

// ---------------------------------------------------------------- the listing

test("the tab badge counts real projects, not the bot roster", () => {
  // The Bots tab already shows a badge from `bots.length`. Projects must show
  // its own count from the project list, so an empty installation reads 0
  // projects rather than inheriting a bot count.
  assert.match(
    chatView,
    /badge=\{\{ bots: bots\.length[^}]*projects: projects\.length/,
  );
});

test("single-agent and team-crew projects are distinguished from the roster", () => {
  // The distinction is the server's, not a guess from the name: the crew service
  // provisions a shared room at the SECOND member, so >=2 is a crew.
  assert.match(
    projectsSection,
    /type ProjectShape = "crew" \| "solo" \| "empty" \| "unknown"/,
  );
  assert.match(projectsSection, /members\.length === 1 \? "solo" : "crew"/);
  // And the unreadable case is its own state: a failed roster read must never be
  // painted as a deliberately single-agent project.
  assert.match(
    projectsSection,
    /if \(teamLoading\[projectId\] \|\| teamErrors\[projectId\]\) return "unknown"/,
  );
  assert.match(
    projectsSection,
    /unknown: \{\s*label: "crew unknown"/,
    "the unknown shape has its own presentation",
  );
});

test("the shape badge and filter are rendered on the list", () => {
  assert.match(
    projectsSection,
    /SHAPE_META\[shapeOf\(p\.id\)\]/,
    "each card carries its crew type",
  );
  assert.match(
    projectsSection,
    /shapeFilter/,
    "the list can be narrowed to crews or single agents",
  );
  // The filter must not hide a project whose roster failed to read; that is a
  // separate disclosed count, not a silently smaller list.
  assert.match(projectsSection, /shapeCounts\.unknown/);
  assert.match(projectsSection, /crew not\s+reported/);
});

test("every project is listed, not only the ones a bot filter selects", () => {
  // The bot filter defaults to "all", and the shape filter defaults to "all" too,
  // so the default view is every project on the installation.
  // The shape filter also offers "empty" (unstaffed projects), which used to
  // be counted in code but had no chip — the list looked broken with 0/0.
  assert.match(projectsSection, /useState<"all" \| "crew" \| "solo" \| "empty">\("all"\)/);
  assert.match(projectsSection, /const visibleProjects = projects\.filter/);
  // And the empty state distinguishes "no projects at all" from "your filter
  // matched nothing", which are different situations with different fixes.
  assert.match(projectsSection, /No projects yet/);
});

// ---------------------------------------------------------------- the drill-down

test("View more opens the project page instead of a side pane", () => {
  assert.match(projectsSection, /View more/);
  // The list page and the project page are mutually exclusive: opening a
  // project replaces the list, and the back control returns to it.
  assert.match(projectsSection, /\{!open && \(/);
  assert.match(projectsSection, /\{open && \(/);
  assert.match(projectsSection, /data-slot="project-page"/);
  assert.match(projectsSection, /const closeProjectPage = useCallback/);
  assert.match(projectsSection, /onClick=\{closeProjectPage\}/);
  assert.doesNotMatch(
    projectsSection,
    /<MasterDetail/,
    "the side-by-side pane is gone: the list and the project page are pages of their own",
  );
  // Every entry into the stack still goes through `openInspector`, which pairs
  // the destination tab with the project id: a tab left behind by the hub
  // row's Memory chip must not be the tab a later "View more" opens on.
  assert.match(
    projectsSection,
    /const openInspector = useCallback\(\s*\(\s*projectId: string,\s*tab\?: InspectorTab,/,
    "the helper always pairs an id with a tab",
  );
  assert.doesNotMatch(
    projectsSection,
    /setInspectedProjectId\(p\.id\)/,
    "no caller opens the inspector without going through the helper",
  );
  // The stack is mounted on the project page, with its own close.
  assert.match(
    projectsSection,
    /inspectedProjectId === p\.id[\s\S]{0,400}<ProjectInspectorSection/,
    "the sections render under the project",
  );
  assert.match(projectsSection, /onClose=\{collapseInspector\}/);
  // …and it opens on the tab the caller asked for, not always Overview.
  assert.match(projectsSection, /initialTab=\{inspectedTab\}/);
});

test("the inspector is mounted, not dead code", () => {
  assert.match(
    projectsSection,
    /import\s*\{[^}]*ProjectInspectorSection[^}]*\}\s*from\s*"@\/components\/sections\/ProjectInspectorSection"/,
  );
});

test("the panel disclosure is wired to the URL without navigating", () => {
  // A deep link is read once, on open, and the disclosure writes back with
  // `replaceState`: expanding a section is not a page visit and must not fill
  // Back with panel changes.
  assert.match(projectsSection, /projectPanelsFromUrl\(window\.location\.search\)/);
  assert.match(projectsSection, /projectPanelUrl\(current, panel\)/);
  assert.match(projectsSection, /window\.history\.replaceState\(null, "", next\)/);
  const panelWriter = projectsSection.slice(
    projectsSection.indexOf("const reflectProjectPanel"),
    projectsSection.indexOf("const reflectProjectPage"),
  );
  assert.doesNotMatch(
    panelWriter,
    /window\.history\.pushState/,
    "panel changes must replace, never push",
  );
  // Opening the project itself IS a page visit, so that writer pushes - and
  // replaces when the project already came from the URL.
  const pageWriter = projectsSection.slice(
    projectsSection.indexOf("const reflectProjectPage"),
    projectsSection.indexOf("const resolveInspectorPanel"),
  );
  assert.match(pageWriter, /if \(mode === "push"\) window\.history\.pushState\(null, "", next\)/);
  assert.match(pageWriter, /else window\.history\.replaceState\(null, "", next\)/);
  // The panel headings carry the ids the URL scroll targets.
  assert.match(inspector, /project-panel-\$\{/);
});

test("the deep surface is handed the project that was opened", () => {
  // The Workforce view owns the mutating controls and keeps its own picker that
  // defaults to the first project, so "Live controls" must select this project
  // rather than merely switching views.
  assert.match(
    projectsSection,
    /onOpenLiveProject=\{props\.onOpenLiveProject\}/,
  );
  assert.match(chatView, /setFocusedProjectId\(projectId\)/);
  assert.match(
    inspector,
    /props\.onOpenLiveProject\?\.\(props\.projectId\)/,
    "the project id, not a bare view switch",
  );
});

test("the inspector covers the whole project end to end", () => {
  // Every cluster a project has, each on its own panel. The panel registry is
  // shared with the `?panel=` URL mapping (lib/project-hub), so a panel cannot
  // exist in the UI but be unreachable from a link. A panel that silently
  // omits a subsystem is exactly the "every detail" gap this surface closes.
  const hubLib = read("../../src/lib/project-hub.ts");
  assert.match(inspector, /PROJECT_PANELS/, "the inspector reads the shared registry");
  for (const tab of [
    "overview",
    "crew",
    "board",
    "conversations",
    "memory",
    "governance",
    "activity",
    "operations",
    "autonomy",
  ]) {
    assert.match(
      hubLib,
      new RegExp(`id: "${tab}"`),
      `the ${tab} panel is missing from the shared registry`,
    );
  }
  // And the sections inside them, all fed by the one client.
  for (const piece of [
    "RecordPanel",
    "StatePanel",
    "KillSwitchPanel",
    "CrewPanel",
    "ConversationsPanel",
    "MemoryPanel",
    "ContextPanel",
    "ConstitutionPanel",
    "DecisionsPanel",
    "ContractsPanel",
    "LivingSpecPanel",
    "EventsPanel",
    "StandupPanel",
    "CostPanel",
    "LocksPanel",
    "HandoffsPanel",
    "ApprovalsPanel",
    "CheckpointsPanel",
    "RSIPanel",
    "AVOPanel",
    "EpistemicsPanel",
    "TrajectoriesPanel",
    "LeaderboardPanel",
    "CanaryPanel",
    "SelfConfigPanel",
    "MetaCompilerPanel",
    "PerpetualPanel",
  ]) {
    assert.match(
      inspector,
      new RegExp(`function ${piece}\\b`),
      `${piece} is missing`,
    );
  }
});

test("a conversation in the drill-down opens in the chat view", () => {
  assert.match(projectsSection, /onOpenThread=\{props\.onOpenThread\}/);
  assert.match(
    inspector,
    /onClick=\{\(\) => props\.onOpenThread\(t\.thread_id\)\}/,
  );
});

test("the inspector is read-only and never claims to mutate", () => {
  // It never imports `send` from lib/http, so there is no code path here that
  // could write. Mutations belong to the project card and the Workforce view.
  // `errMsg` is the only thing it takes from lib/http — never `send`, which is
  // the only write helper the transport exposes.
  assert.match(inspector, /import \{ errMsg \} from "@\/lib\/http"/);
  assert.doesNotMatch(
    inspector,
    /import \{[^}]*\bsend\b[^}]*\} from "@\/lib\/http"/,
  );
  assert.doesNotMatch(inspector, /\bsend\s*[(<]/);
  assert.doesNotMatch(inspector, /method:\s*"(POST|PATCH|PUT|DELETE)"/);
});

// ------------------------------------------------------------------ honesty

test("the inspector never paints an unread or unknown value as a healthy one", () => {
  // A count the server did not send.
  assert.match(inspector, /props\.value === null \? "—" : props\.value/);
  // `last_verified: null` is never verified.
  assert.match(inspector, /never verified/);
  // The kill switch is tri-state; an unreported state cannot wear the "off" green.
  assert.match(
    inspector,
    /active === true \? "red" : active === false \? "green" : "gray"/,
  );
  assert.match(inspector, /unknown — not a healthy/);
  // A failed section is named with the server's reason, and a partial read is
  // disclosed up front rather than presenting itself as the whole project.
  assert.match(inspector, /could not be read/);
  assert.match(inspector, /\{props\.section\.error\}/);
  assert.match(inspector, /inspection\?\.partial/);
  assert.match(inspector, /Partly unreadable/);
});

test("an absent timestamp never reaches Date, which would claim the epoch", () => {
  // `new Date("")` is 1970. Every time in the inspector goes through the shared
  // parser, which returns null for an absent value and renders "not reported".
  assert.match(inspector, /const ms = parseTime\(props\.value \?\? null\)/);
  assert.match(inspector, /time not reported/);
  assert.doesNotMatch(inspector, /new Date\(props\.value\)/);
});

test("the three room states stay distinguishable in the drill-down", () => {
  // Absent (solo), parked, and unreadable are opposite claims about the same
  // field. The client rejects on unreadable; the panel shows the other two.
  assert.match(inspector, /room\.parked === true/, "parked is its own state");
  assert.match(
    inspector,
    /No room yet — a shared room opens once this project has 2 agents/,
  );
  assert.match(
    inspector,
    /parked: not reported/,
    "an unreported parked flag is unknown, not false",
  );
});

test("a refresh in flight disables itself", () => {
  // The inspector re-reads seventeen routes; a double-click must not open two
  // reads of every one of them.
  assert.match(
    inspector,
    /const \[refreshing, setRefreshing\] = useState\(false\)/,
  );
  assert.match(
    inspector,
    /onClick=\{\(\) => void load\(\)\} disabled=\{refreshing\}/,
  );
  assert.match(inspector, /finally \{[\s\S]{0,120}setRefreshing\(false\)/);
});

test("an absent member brief or verdict is never fabricated", () => {
  // The two places a plausible-looking default would invent a fact about the
  // project's agents or its evidence.
  assert.match(inspector, /The server reported no verified flag/);
  // The meta-compiler panel reads the lineage route's own fields. A regression
  // verdict is not one of them, so the panel must not claim one either way.
  assert.match(inspectorLib, /active_revision/);
  assert.match(inspectorLib, /revisions: collection\(record, "revisions"\)/);
  assert.doesNotMatch(inspectorLib, /passed_regression_suite/);
});
