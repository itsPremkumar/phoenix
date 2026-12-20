// chat-header-inspector.test.mjs - Task C2: one header, one inspector.
//
// Extracted from the two right asides BEFORE the consolidation, so a later
// edit that drops a panel has to delete a pinned id on purpose:
//
//   WorkspaceSheet (the 400px xl aside)   data-workspace-sheet
//     tabs: changes, terminal, browser, artifacts   data-workspace-tab
//   ProjectDetailPanel (the 320px lg aside) data-shell="project-detail"
//     tabs: overview, conversations, files, tasks, settings
//
// ...plus the header switcher itself: Conversation, Files, Tasks, Knowledge,
// Agent, where Agent navigated to the Agents view.
//
// The asides were `hidden xl:block` / `hidden lg:block`: below those widths
// their information disappeared. Retention now also means reachability, so the
// inspector is a column at xl and the shared Sheet below it.
//
// node --test tests/unit/chat-header-inspector.test.mjs - no server, no browser.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const CHAT = "../../src/components/ChatView.tsx";
const INSPECTOR_WIRING = "../../src/components/chat/use-inspector-wiring.ts";
const HEADER = "../../src/components/chat/ChatHeader.tsx";
const INSPECTOR = "../../src/components/chat/ChatInspector.tsx";
const INSPECTOR_COLUMN = "../../src/components/chat/ChatInspectorColumn.tsx";

/** Comments quote the anti-patterns they explain; scan only real code. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

/** The `const chatInspector = ( ... );` element in ChatView. */
function chatInspectorBlock(chat) {
  const start = chat.indexOf("const chatInspector = (");
  assert.notEqual(start, -1, "ChatView must declare the inspector element");
  const end = chat.indexOf("\n  );", start);
  assert.notEqual(end, -1, "the inspector element must be terminated");
  return chat.slice(start, end);
}

/** One tab's slice of the `panels={{ ... }}` record, up to the next tab. */
function panelSlice(block, tab, next) {
  const start = block.indexOf(`${tab}:`);
  assert.notEqual(start, -1, `no ${tab} panel in the inspector`);
  const end = next ? block.indexOf(`${next}:`, start) : block.length;
  assert.ok(end > start, `${tab} must come before ${next}`);
  return block.slice(start, end);
}

// ---------------------------------------------------------------------------
// 1. Retention: every panel the two asides rendered is under an inspector tab
// ---------------------------------------------------------------------------

const RETAINED_ASIDE_PANELS = {
  // WorkspaceSheet's four tabs, extracted before the change.
  workspace: ["changes", "terminal", "browser", "artifacts"],
  // ProjectDetailPanel's five tabs, extracted before the change.
  project: ["overview", "conversations", "files", "tasks", "settings"],
};

test("every panel the old asides rendered is still rendered under a tab", () => {
  const workspace = read("../../src/components/WorkspaceSheet.tsx");
  for (const id of RETAINED_ASIDE_PANELS.workspace) {
    assert.match(workspace, new RegExp(`id: "${id}"`), `workspace tab ${id} was lost`);
  }

  const project = read("../../src/components/chat-shell/ProjectDetailPanel.tsx");
  for (const id of RETAINED_ASIDE_PANELS.project) {
    assert.match(project, new RegExp(`\\["${id}",`), `project tab ${id} was lost`);
  }

  const block = chatInspectorBlock(read(CHAT)) + read(INSPECTOR_COLUMN);

  // The project inspector (the old 320px aside) is the Conversation tab. The
  // pinned aside markup is the shell's own keep-out wrapper, so it stays
  // exactly as the companion-layout test measures it.
  assert.match(
    panelSlice(block, "conversation", "files"),
    /conversation:[\s\S]*<aside data-lion-pet-keepout=""[\s\S]*<ProjectDetailPanel/,
  );
  // The files / tasks / knowledge registry sections the header used to swap
  // into the main column.
  assert.match(panelSlice(block, "files", "tasks"), /<RegistrySection\s+id="files"/);
  assert.match(panelSlice(block, "tasks", "knowledge"), /<RegistrySection\s+id="kanban"/);
  assert.match(panelSlice(block, "knowledge", "agent"), /<RegistrySection\s+id="memory"/);
  // The agent workspace (the old 400px aside), plus the Agents view the old
  // header's Agent tab navigated to.
  const agent = panelSlice(block, "agent", null);
  assert.match(agent, /<WorkspaceSheet/);
  assert.match(agent, /setView\("agents"\)/);
});

// ---------------------------------------------------------------------------
// 2. The five tabs, in order
// ---------------------------------------------------------------------------

test("the inspector tabs are Conversation, Files, Tasks, Knowledge, Agent", () => {
  const source = stripComments(read(INSPECTOR));
  const start = source.indexOf("export const CHAT_INSPECTOR_TABS");
  assert.notEqual(start, -1, "the tab catalog must be exported for the order pin");
  const catalog = source.slice(start, source.indexOf("];", start));
  const ids = [...catalog.matchAll(/id: "([a-z]+)"/g)].map((m) => m[1]);
  assert.deepEqual(ids, ["conversation", "files", "tasks", "knowledge", "agent"]);
  const labels = [...catalog.matchAll(/label: "([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(labels, ["Conversation", "Files", "Tasks", "Knowledge", "Agent"]);
});

// ---------------------------------------------------------------------------
// 3. The tab row left the header
// ---------------------------------------------------------------------------

test("the header renders identity and actions only, never the tab row", () => {
  const header = stripComments(read(HEADER));
  assert.doesNotMatch(header, /role="tab(list)?"/, "the header must not own a tablist");
  for (const label of ["Conversation", "Files", "Tasks", "Knowledge", "Agent"]) {
    assert.doesNotMatch(
      header,
      new RegExp(`["'>]\\s*${label}\\s*["'<]`),
      `the ${label} tab still renders in the header`,
    );
  }

  const chat = stripComments(read(CHAT));
  assert.match(chat, /<ChatHeader\b/, "ChatView renders the extracted header");
  assert.doesNotMatch(chat, /<ProjectContextHeader\b/, "the old tab-row header is no longer rendered");

  const inspector = stripComments(read(INSPECTOR));
  for (const label of ["Conversation", "Files", "Tasks", "Knowledge", "Agent"]) {
    assert.match(inspector, new RegExp(`label: "${label}"`), `the ${label} tab is in the inspector`);
  }
});

// ---------------------------------------------------------------------------
// 4. Narrow widths: a sheet, not a disappearing panel
// ---------------------------------------------------------------------------

test("below xl the inspector is a sheet and its toggle is reachable", () => {
  const source = stripComments(read(INSPECTOR));
  assert.match(source, /\(min-width: 1280px\)/, "the one wide-layout breakpoint must be declared");
  assert.match(source, /export function useWideInspectorLayout/, "the breakpoint is a shared signal");
  assert.match(source, /hidden xl:flex/, "the wide layout is the column");
  assert.match(source, /if \(!wide\)\s*\{[\s\S]*?<Sheet\b/, "the narrow layout is the shared sheet");
  const wiring = stripComments(read(INSPECTOR_WIRING));
  assert.match(wiring, /useWideInspectorLayout\(\)/, "the shell reads the same signal as the inspector");

  const header = stripComments(read(HEADER));
  const marker = header.indexOf("data-inspector-toggle");
  assert.notEqual(marker, -1, "the header owns the inspector toggle");
  const toggle = header.slice(header.lastIndexOf("<button", marker), header.indexOf("</button>", marker));
  assert.match(toggle, /aria-expanded=\{inspectorOpen\}/);
  assert.match(toggle, /onClick=\{onToggleInspector\}/);
  assert.doesNotMatch(toggle, /\bhidden\b/, "the toggle must stay reachable at every width");
});

// ---------------------------------------------------------------------------
// 4b. The workspace auto-open cannot reveal the sheet at narrow widths
// ---------------------------------------------------------------------------

test("workspace auto-open reveals the inspector only in the wide layout", async () => {
  const { inspectorSurfaceVisible } = await loadInspector();
  const autoOpened = {
    inspectorOpen: false,
    workspaceRequested: true,
    workspaceAutoOpened: true,
  };
  // The expression this replaced was `inspectorOpen || workspaceOpen`, which is
  // exactly why the sheet opened over the chat: it is true for an automatic
  // selection. Pinned so the regression is visible rather than remembered.
  const legacyReveal = ({ inspectorOpen, workspaceRequested }) =>
    inspectorOpen || workspaceRequested;
  assert.equal(legacyReveal(autoOpened), true, "the replaced expression did reveal the sheet");
  assert.equal(
    inspectorSurfaceVisible({ ...autoOpened, isWideLayout: false }),
    false,
    "an automatic selection must not open the modal sheet over the chat",
  );
  assert.equal(
    inspectorSurfaceVisible({ ...autoOpened, isWideLayout: true }),
    true,
    "in the wide layout the same selection is the column it always was",
  );
  assert.equal(
    inspectorSurfaceVisible({
      inspectorOpen: false,
      workspaceRequested: true,
      workspaceAutoOpened: false,
      isWideLayout: false,
    }),
    true,
    "a workspace the reader opened still opens the sheet at narrow widths",
  );
  assert.equal(
    inspectorSurfaceVisible({
      inspectorOpen: true,
      workspaceRequested: false,
      workspaceAutoOpened: false,
      isWideLayout: false,
    }),
    true,
    "the project tab opens at narrow widths",
  );
  assert.equal(
    inspectorSurfaceVisible({
      inspectorOpen: false,
      workspaceRequested: false,
      workspaceAutoOpened: false,
      isWideLayout: true,
    }),
    false,
    "nothing selected, nothing revealed",
  );

  // The pure decision is what the shell calls, and the content effect is what
  // marks a selection as automatic - without this wiring the helper could be
  // right while the app still opened the sheet.
  const wiring = stripComments(read(INSPECTOR_WIRING));
  assert.match(wiring, /inspectorSurfaceVisible\(\{/, "the shell decides through the tested helper");
  assert.match(wiring, /setWorkspaceAutoOpened\(true\)/, "the content effect marks its selection as automatic");
});

// ---------------------------------------------------------------------------
// 5. Forbidden constructs in the new modules and the added ChatView blocks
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

test("no forbidden construct in the new modules or the added ChatView blocks", () => {
  const chat = read(CHAT);
  const headerBlock = chat.slice(chat.indexOf("<ChatHeader"), chat.indexOf("/>", chat.indexOf("<ChatHeader")) + 2);
  const entries = [
    ["ChatHeader.tsx", read(HEADER)],
    ["ChatInspector.tsx", read(INSPECTOR)],
    ["ChatView.tsx <ChatHeader>", headerBlock],
    ["ChatView.tsx chatInspector", chatInspectorBlock(chat)],
  ];
  for (const [name, source] of entries) {
    assert.deepEqual(forbiddenFindings(source), [], `${name} introduces a forbidden construct`);
  }
});

// ---------------------------------------------------------------------------
// 6. A failed panel read keeps its reason
// ---------------------------------------------------------------------------

test("a failed panel read still shows its reason, never an empty success", async () => {
  const { ChatInspector } = await loadInspector();
  const { Failed } = await loadHonest();
  const { createElement } = await import(packageUrl("react"));
  const { renderToStaticMarkup } = await import(packageUrl("react-dom/server"));

  const panels = {
    conversation: createElement("div", { "data-panel": "conversation" }, "conversation panel"),
    files: createElement(Failed, { what: "Files", reason: "gateway unreachable" }),
    tasks: createElement("div", { "data-panel": "tasks" }, "tasks panel"),
    knowledge: createElement("div", { "data-panel": "knowledge" }, "knowledge panel"),
    agent: createElement("div", { "data-panel": "agent" }, "agent panel"),
  };
  const markup = renderToStaticMarkup(
    createElement(ChatInspector, {
      open: true,
      activeTab: "files",
      onTabChange() {},
      onClose() {},
      panels,
    }),
  );
  assert.match(markup, /data-read="failed"/, "the failed read keeps its honest marker");
  assert.match(markup, /gateway unreachable/, "the server's reason is shown, not swallowed");
  assert.match(markup, /data-inspector-panel="files"/, "the failed panel is the one on screen");
  assert.doesNotMatch(markup, /data-panel="conversation"/, "inactive panels are not rendered");
});

// ---------------------------------------------------------------------------
// The component loader: transpile the real TSX module graph to data: URLs, so
// the failed-read assertion renders the actual inspector instead of a copy.
// ---------------------------------------------------------------------------

const require = createRequire(import.meta.url);

/**
 * The real lucide-react bundle is a 200KB ESM module that takes ~18s to
 * evaluate in this environment. The icons are decorative in these assertions,
 * so every name the loaded graph imports resolves to the same null-rendering
 * component. A new icon import fails loudly at module load instead of silently
 * rendering nothing.
 */
const lucideStub = (() => {
  const names = [
    "Brain", "FileText", "ListTodo", "MessageSquare", "SlidersHorizontal",
    "X", "Loader2", "Bot",
  ];
  const source = `const Icon = () => null;\n${names.map((name) => `export const ${name} = Icon;`).join("\n")}\n`;
  return `data:text/javascript;base64,${Buffer.from(source).toString("base64")}`;
})();

const packageUrl = (name) =>
  name === "lucide-react"
    ? lucideStub
    : pathToFileURL(require.resolve(name)).href;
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

async function loadInspector() {
  return import(moduleUrl(new URL("../../src/components/chat/ChatInspector.tsx", import.meta.url)));
}

async function loadHonest() {
  return import(moduleUrl(new URL("../../src/components/chat-shell/Honest.tsx", import.meta.url)));
}
