// chat-roster.test.mjs - Task C3: one roster role for agents and chats.
//
// Retention inventory, extracted from the sidebar BEFORE the change (the rail
// branch of ThreadSidebar plus the ChatShell/BotWorkspaceRail it rendered):
//
//   agents    agent summary + "All profiles", current-agent dropdown
//             (BotDropdownMenu), New Conversation
//   chats     standalone conversations (+ Show more/fewer, +),
//             projects with nested conversations (+ Show more/fewer),
//             per-project menus (ProjectDropdownMenu), NewProjectDialog
//   search    the conversations search box, server hits, local message hits
//   footer    storage stats, Backup, Restore, Settings, Erase local history,
//             version chip
//
// Every one of those stays reachable: the roster is the one surface for
// agents and chats, and the footer/frame stay in ThreadSidebar. The workspace
// rail (AppRail, product areas) is a separate navigation layer and must not be
// folded into the roster.
//
// node --test tests/unit/chat-roster.test.mjs - no server, no browser.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const ROSTER = "../../src/components/chat/ChatRoster.tsx";
const SIDEBAR = "../../src/components/ThreadSidebar.tsx";
const RAIL = "../../src/components/chat-shell/BotWorkspaceRail.tsx";
const CHAT = "../../src/components/ChatView.tsx";

/** Comments quote the anti-patterns they explain; scan only real code. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

/** Markup with tags removed, for "what would an operator read" assertions. */
function visibleText(markup) {
  return markup
    .replace(/<[^>]*>/g, " ")
    .replace(/&#x27;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&")
    .replace(/\s+/g, " ")
    .trim();
}

// ---------------------------------------------------------------------------
// 1. Retention: every section the sidebar listed is still reachable
// ---------------------------------------------------------------------------

/**
 * The pinned retention list. Each entry is a marker that must still exist in
 * the file that owns it, paired with what an operator loses if it disappears.
 */
const RETAINED = [
  // Agents - the rail's agent surface.
  [RAIL, /<BotDropdownMenu/, "the agent selector"],
  [RAIL, /All profiles →/, "the all-agent-profiles entry"],
  [RAIL, /New Conversation/, "the new-conversation action"],
  // Chats - both groups, their manual expansion and their project controls.
  [RAIL, /aria-label="Standalone conversations"/, "the standalone chat group"],
  [RAIL, /visibleStandalone\.map/, "the standalone chat rows"],
  [RAIL, /Show \{pluralCount\(hiddenStandalone, "more chat"\)\}\.\.\./, "standalone Show more"],
  [RAIL, /aria-label="Projects"/, "the project group"],
  [RAIL, /projThreads\.map/, "the nested project chat rows"],
  [RAIL, /<ProjectDropdownMenu/, "the per-project menu"],
  [RAIL, /Show \{pluralCount\(hiddenProjects, "more project"\)\}\.\.\./, "projects Show more"],
  [RAIL, /<NewProjectDialog/, "the create-project dialog"],
  // Search - the roster owns the box and both result lists.
  [ROSTER, /aria-label="Search conversations"/, "the conversations search box"],
  [ROSTER, /serverHits/, "server search results"],
  [ROSTER, /messageHits/, "local message search results"],
  // Footer and frame - ThreadSidebar keeps them.
  [SIDEBAR, /\/> Backup/, "history backup"],
  [SIDEBAR, /\/> Restore/, "history restore"],
  [SIDEBAR, /Open Settings/, "the settings entry"],
  [SIDEBAR, /Erase local history/, "erase local history"],
  [SIDEBAR, /packageJson\.version/, "the version chip"],
  [SIDEBAR, /historyArchiveStats/, "the storage summary"],
  [SIDEBAR, /Collapse sidebar/, "the sidebar collapse control"],
];

test("the roster keeps every section the sidebar listed", () => {
  for (const [file, marker, what] of RETAINED) {
    assert.match(read(file), marker, `${what} was lost`);
  }
});

test("the roster hands every listed thread to the agent/chat body", async () => {
  const { ChatRoster } = await loadRoster();
  // The pinned conversation set: standalone, two project chats, one local draft.
  const pinned = [
    thread("t-standalone", "Standalone planning"),
    thread("t-project-a", "Rocket review", "p1"),
    thread("t-project-b", "Rocket follow-up", "p1"),
    thread("local-1", "Draft notes", "p2"),
    thread("t-untitled", ""),
  ];
  const markup = renderRoster(ChatRoster, {
    threads: pinned,
    children: (visible) => `visible:${visible.map((t) => t.thread_id).join(",")}`,
  });
  assert.match(
    markup,
    /visible:t-standalone,t-project-a,t-project-b,local-1,t-untitled/,
    "with no search every thread the sidebar listed must reach the roster body",
  );
});

// ---------------------------------------------------------------------------
// 2. The workspace rail stays separate
// ---------------------------------------------------------------------------

test("the roster renders no workspace-rail destinations", () => {
  const roster = stripComments(read(ROSTER));
  for (const marker of ["AppRail", "app-rail", "railGroups", "VIEW_REGISTRY"]) {
    assert.doesNotMatch(
      roster,
      new RegExp(marker),
      `the roster must not own the workspace rail (${marker})`,
    );
  }
  // The rail is the shell's separate column, rendered before the roster
  // sidebar and only in the opt-in grouped shell - not inside ThreadSidebar.
  const chat = stripComments(read(CHAT));
  const railAt = chat.indexOf("<AppRail");
  const sidebarAt = chat.indexOf("<ThreadSidebar");
  assert.notEqual(railAt, -1, "ChatView still renders the workspace rail");
  assert.notEqual(sidebarAt, -1, "ChatView renders the roster sidebar");
  assert.ok(railAt < sidebarAt, "the rail is its own column, before the roster");
  assert.match(chat, /shellV2 && \(\s*<AppRail/, "the rail stays opt-in and separate");
  assert.doesNotMatch(stripComments(read(SIDEBAR)), /AppRail/);
});

// ---------------------------------------------------------------------------
// 3. Search filters the roster
// ---------------------------------------------------------------------------

test("search filters the roster", async () => {
  const { ChatRoster, filterRosterThreads } = await loadRoster();
  const threads = [
    thread("a", "Alpha planning"),
    thread("b", "Beta review"),
    thread("c", "alpha follow-up"),
  ];
  const ids = (list) => list.map((t) => t.thread_id);
  assert.deepEqual(ids(filterRosterThreads(threads, "")), ["a", "b", "c"]);
  assert.deepEqual(ids(filterRosterThreads(threads, "   ")), ["a", "b", "c"]);
  assert.deepEqual(ids(filterRosterThreads(threads, "alpha")), ["a", "c"]);
  assert.deepEqual(ids(filterRosterThreads(threads, "ALPHA")), ["a", "c"]);
  assert.deepEqual(ids(filterRosterThreads(threads, "nothing")), []);

  const markup = renderRoster(ChatRoster, {
    threads,
    search: "alpha",
    children: (visible) => `visible:${visible.map((t) => t.thread_id).join(",")}`,
  });
  assert.match(markup, /visible:a,c/, "the body receives the filtered roster");
});

// ---------------------------------------------------------------------------
// 3b. Choosing a conversation dismisses the modal roster
// ---------------------------------------------------------------------------

test("selecting a conversation dismisses the roster only while it is an overlay", () => {
  const sidebar = stripComments(read(SIDEBAR));
  // One wrapper owns the dismiss, so every list (roster rows, agent/chat body,
  // legacy hits) behaves the same.
  assert.match(sidebar, /const selectThread = \(id: string\) => \{/);
  assert.match(sidebar, /onSelectThread\(id\);/);
  assert.match(sidebar, /if \(isOverlay\) closeOverlay\(\);/);
  // The rows received the wrapper, not the raw prop.
  assert.match(sidebar, /<ChatRoster[\s\S]*?onSelectThread=\{selectThread\}/);
  assert.match(sidebar, /<ChatShell[\s\S]*?onSelectThread=\{selectThread\}/);
  assert.doesNotMatch(sidebar, /onSelectThread=\{onSelectThread\}/, "no row may bypass the dismiss");
});

// ---------------------------------------------------------------------------
// 4. Rows are real controls, and the active one says so
// ---------------------------------------------------------------------------

test("roster rows are real controls with aria-current on the active one", async () => {
  const { ChatRoster } = await loadRoster();
  const markup = renderRoster(ChatRoster, {
    search: "rocket",
    activeThreadId: "t2",
    serverHits: [
      { thread_id: "t1", title: "One rocket" },
      { thread_id: "t2", title: "Two rocket" },
    ],
    messageHits: [
      { thread_id: "t3", title: "Three", snippet: "a rocket mention", messageId: "m1" },
    ],
  });
  const rows = markup.split("<button").slice(1);
  const rowFor = (title) => rows.find((row) => row.includes(title));
  for (const title of ["One rocket", "Two rocket", "Three"]) {
    const row = rowFor(title);
    assert.ok(row, `${title} must render as a row`);
    assert.match(row, /<\/button>/, `${title} must be a real button, not a div`);
  }
  assert.match(rowFor("Two rocket"), /aria-current="page"/, "the active thread says so");
  assert.doesNotMatch(rowFor("One rocket"), /aria-current/);
  assert.doesNotMatch(rowFor("Three"), /aria-current/);
  // The search field is a labelled control too.
  assert.match(markup, /<input[^>]*aria-label="Search conversations"/);
});

// ---------------------------------------------------------------------------
// 5. Forbidden constructs in the new/modified files
// ---------------------------------------------------------------------------

const COLOUR_PREFIXES = [
  "bg", "text", "border", "ring", "ring-offset", "divide", "outline", "fill",
  "stroke", "from", "via", "to", "placeholder", "accent", "caret", "decoration",
  "shadow",
];
const COLOUR_FAMILIES = [
  "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber",
  "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue",
  "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];
const RAW_PALETTE = new RegExp(
  `\\b(?:${COLOUR_PREFIXES.join("|")})-(?:${COLOUR_FAMILIES.join("|")})(?:-\\d{2,3})?\\b|` +
    `\\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\\b`,
  "g",
);

function forbiddenFindings(source) {
  const body = stripComments(source);
  const findings = [
    ["raw palette class", [...body.matchAll(RAW_PALETTE)].map((m) => m[0])],
    ["10px type", body.match(/text-\[10px\]/g) ?? []],
    ["window.confirm", body.match(/window\.confirm/g) ?? []],
    ["suppressed check", source.match(/@ts-ignore|@ts-expect-error|eslint-disable/g) ?? []],
    ["any cast", body.match(/\bas\s+any\b|\bas\s+unknown\s+as\b/g) ?? []],
    [
      "non-null assertion",
      [...body.matchAll(/[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/g)].map((m) => m[0]),
    ],
  ];
  return findings.filter(([, hits]) => hits.length > 0).map(([label, hits]) => `${label}: ${hits.join(", ")}`);
}

/** The `<ChatRoster ...> ... </ChatRoster>` block in ThreadSidebar. */
function rosterBlock(sidebar) {
  const start = sidebar.indexOf("<ChatRoster");
  assert.notEqual(start, -1, "ThreadSidebar must render the roster");
  const end = sidebar.indexOf("</ChatRoster>", start);
  assert.notEqual(end, -1, "the roster element must close");
  return sidebar.slice(start, end);
}

/** The `<ThreadSidebar ... />` element in ChatView. */
function threadSidebarBlock(chat) {
  const start = chat.indexOf("<ThreadSidebar");
  assert.notEqual(start, -1, "ChatView must render the roster sidebar");
  const end = chat.indexOf("\n          />", start);
  assert.notEqual(end, -1, "the sidebar element must close");
  return chat.slice(start, end);
}

test("no forbidden construct in the new roster or the modified blocks", () => {
  const entries = [
    ["ChatRoster.tsx", read(ROSTER)],
    ["ThreadSidebar.tsx <ChatRoster>", rosterBlock(read(SIDEBAR))],
    ["ChatView.tsx <ThreadSidebar>", threadSidebarBlock(read(CHAT))],
  ];
  for (const [name, source] of entries) {
    assert.deepEqual(forbiddenFindings(source), [], `${name} introduces a forbidden construct`);
  }
});

// ---------------------------------------------------------------------------
// 6. A failed thread read keeps its reason
// ---------------------------------------------------------------------------

test("a failed thread read shows its reason, never an empty roster", async () => {
  const { ChatRoster } = await loadRoster();
  const failed = renderRoster(ChatRoster, {
    threads: [],
    threadsError: "gateway unreachable",
    children: () => null,
  });
  assert.match(failed, /gateway unreachable/, "the reason is shown, not swallowed");
  assert.match(failed, /role="alert"/, "the failure is announced");
  assert.doesNotMatch(
    visibleText(failed),
    /No conversations|No chats|empty/i,
    "a failed read must never read as an empty success",
  );

  const loaded = renderRoster(ChatRoster, {
    threads: [],
    threadsError: null,
    children: () => null,
  });
  assert.doesNotMatch(loaded, /role="alert"/, "a successful empty read has no error");
});

// ---------------------------------------------------------------------------
// Helpers: pinned thread fixtures and the real roster
// ---------------------------------------------------------------------------

function thread(threadId, title, projectId) {
  return {
    thread_id: threadId,
    title,
    created_at: "2026-12-01T00:00:00Z",
    updated_at: "2026-12-01T00:00:00Z",
    ...(projectId ? { projectId } : {}),
  };
}

/** Default props for a roster render: nothing searched, nothing selected. */
const BASE_PROPS = {
  threads: [],
  search: "",
  onSearchChange() {},
  activeThreadId: null,
  onSelectThread() {},
  serverHits: null,
  messageHits: [],
  searchError: null,
  threadsError: null,
  children: () => null,
};

function renderRoster(ChatRoster, overrides) {
  const React = reactModule();
  const { renderToStaticMarkup } = reactDomServerModule();
  return renderToStaticMarkup(
    React.createElement(ChatRoster, { ...BASE_PROPS, ...overrides }),
  );
}

const require = createRequire(import.meta.url);

let cachedReact = null;
function reactModule() {
  if (!cachedReact) cachedReact = require("react");
  return cachedReact;
}

let cachedReactDomServer = null;
function reactDomServerModule() {
  if (!cachedReactDomServer) cachedReactDomServer = require("react-dom/server");
  return cachedReactDomServer;
}

// The real lucide-react bundle is a large ESM module that takes many seconds to
// evaluate here. The icons are decorative in these assertions, so every name
// the roster imports resolves to the same null-rendering component. A new icon
// import fails loudly at module load instead of silently rendering nothing.
const LUCIDE_NAMES = ["FileText", "MessageSquare", "Search"];
const lucideStub = (() => {
  const source = `const Icon = () => null;\n${LUCIDE_NAMES.map((name) => `export const ${name} = Icon;`).join("\n")}\n`;
  return `data:text/javascript;base64,${Buffer.from(source).toString("base64")}`;
})();

const packageUrl = (name) =>
  name === "lucide-react" ? lucideStub : pathToFileURL(require.resolve(name)).href;
const srcRoot = new URL("../../src/", import.meta.url);
const moduleUrls = new Map();

function moduleUrl(file) {
  let target = file;
  if (!/\.(ts|tsx)$/.test(target.pathname)) {
    target = [".ts", ".tsx"]
      .map((extension) => new URL(`${file.href}${extension}`))
      .find((candidate) => existsSync(fileURLToPath(candidate)));
    assert.ok(target, "every local value import must resolve to real source");
  }
  if (moduleUrls.has(target.href)) return moduleUrls.get(target.href);
  let code = ts.transpileModule(readFileSync(target, "utf8"), {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  }).outputText;
  const compiled = ts.createSourceFile("test-module.js", code, ts.ScriptTarget.ES2022, true, ts.ScriptKind.JS);
  const imports = compiled.statements.filter(
    (statement) =>
      ts.isImportDeclaration(statement) ||
      (ts.isExportDeclaration(statement) && statement.moduleSpecifier),
  );
  const rewrites = imports.map((statement) => {
    const name = statement.moduleSpecifier.text;
    const resolved = name.startsWith("@/")
      ? moduleUrl(new URL(name.slice(2), srcRoot))
      : name.startsWith(".")
        ? moduleUrl(new URL(name, target))
        : packageUrl(name);
    return {
      start: statement.moduleSpecifier.getStart(compiled),
      end: statement.moduleSpecifier.getEnd(),
      resolved,
    };
  });
  for (const { start, end, resolved } of rewrites.reverse()) {
    code = `${code.slice(0, start)}${JSON.stringify(resolved)}${code.slice(end)}`;
  }
  const url = `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
  moduleUrls.set(target.href, url);
  return url;
}

async function loadRoster() {
  return import(moduleUrl(new URL(ROSTER, import.meta.url)));
}
