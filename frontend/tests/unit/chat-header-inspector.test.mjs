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
import test from "node:test";
import {
  assertNoForbiddenConstructs,
  chatInspectorBlock,
  createChatTsxLoader,
  read,
  stripComments,
} from "./chat-test-helpers.mjs";

const CHAT = "../../src/components/ChatView.tsx";
const INSPECTOR_WIRING = "../../src/components/chat/use-inspector-wiring.ts";
const HEADER = "../../src/components/chat/ChatHeader.tsx";
const INSPECTOR = "../../src/components/chat/ChatInspector.tsx";
const INSPECTOR_COLUMN = "../../src/components/chat/ChatInspectorColumn.tsx";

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
    assert.match(project, new RegExp(`\\[\\s*"${id}",`), `project tab ${id} was lost`);
  }

  const block = chatInspectorBlock(read(CHAT)) + read(INSPECTOR_COLUMN);

  // The project inspector (the old 320px aside) is the Conversation tab. The
  // pinned aside markup is the shell's own keep-out wrapper, so it stays
  // exactly as the companion-layout test measures it.
  assert.match(
    panelSlice(block, "conversation", "files"),
    /conversation:[\s\S]*<aside\s+data-lion-pet-keepout=""[\s\S]*<ProjectDetailPanel/,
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
  assert.doesNotMatch(
    chat,
    /<ProjectContextHeader\b/,
    "the old tab-row header is no longer rendered",
  );

  const inspector = stripComments(read(INSPECTOR));
  for (const label of ["Conversation", "Files", "Tasks", "Knowledge", "Agent"]) {
    assert.match(
      inspector,
      new RegExp(`label: "${label}"`),
      `the ${label} tab is in the inspector`,
    );
  }
});

// ---------------------------------------------------------------------------
// 4. Narrow widths: a sheet, not a disappearing panel
// ---------------------------------------------------------------------------

test("below xl the inspector is a sheet and its toggle is reachable", () => {
  const source = stripComments(read(INSPECTOR));
  assert.match(source, /\(min-width: 1280px\)/, "the one wide-layout breakpoint must be declared");
  assert.match(
    source,
    /export function useWideInspectorLayout/,
    "the breakpoint is a shared signal",
  );
  assert.match(source, /hidden xl:flex/, "the wide layout is the column");
  assert.match(
    source,
    /if \(!wide\)\s*\{[\s\S]*?<Sheet\b/,
    "the narrow layout is the shared sheet",
  );
  const wiring = stripComments(read(INSPECTOR_WIRING));
  assert.match(
    wiring,
    /useWideInspectorLayout\(\)/,
    "the shell reads the same signal as the inspector",
  );

  const header = stripComments(read(HEADER));
  const marker = header.indexOf("data-inspector-toggle");
  assert.notEqual(marker, -1, "the header owns the inspector toggle");
  const toggle = header.slice(
    header.lastIndexOf("<button", marker),
    header.indexOf("</button>", marker),
  );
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
  assert.match(
    wiring,
    /inspectorSurfaceVisible\(\{/,
    "the shell decides through the tested helper",
  );
  assert.match(
    wiring,
    /setWorkspaceAutoOpened\(true\)/,
    "the content effect marks its selection as automatic",
  );
});

// ---------------------------------------------------------------------------
// 5. Forbidden constructs in the new modules and the added ChatView blocks
// ---------------------------------------------------------------------------

test("no forbidden construct in the new modules or the added ChatView blocks", () => {
  const chat = read(CHAT);
  const headerBlock = chat.slice(
    chat.indexOf("<ChatHeader"),
    chat.indexOf("/>", chat.indexOf("<ChatHeader")) + 2,
  );
  const entries = [
    ["ChatHeader.tsx", read(HEADER)],
    ["ChatInspector.tsx", read(INSPECTOR)],
    ["ChatView.tsx <ChatHeader>", headerBlock],
    ["ChatView.tsx chatInspector", chatInspectorBlock(chat)],
  ];
  assertNoForbiddenConstructs(entries, (name) => `${name} introduces a forbidden construct`);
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

const { moduleUrl, packageUrl } = createChatTsxLoader({
  lucideNames: [
    "Brain",
    "FileText",
    "ListTodo",
    "MessageSquare",
    "SlidersHorizontal",
    "X",
    "Loader2",
    "Bot",
  ],
});

async function loadInspector() {
  return import(moduleUrl(new URL("../../src/components/chat/ChatInspector.tsx", import.meta.url)));
}

async function loadHonest() {
  return import(moduleUrl(new URL("../../src/components/chat-shell/Honest.tsx", import.meta.url)));
}
