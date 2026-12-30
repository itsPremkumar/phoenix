// project-deep-links.test.mjs — a project that is *named* anywhere in the shell
// must also be *openable* from there.
//
// The gap this pins: the per-project drill-down (`ProjectInspectorSection`,
// reached through `ProjectsSection`) was reachable from exactly one place — the
// card's own "View more" — while a project was named in a dozen others (the
// conversation you are reading it from, the sidebar group it owns, the company
// that links it, the war room watching it, the board filtered to it). In each
// of those the only route was "go to Projects, then find it in the list", which
// is a search exercise the moment a second project exists.
//
// Two properties are asserted for the redirect itself, because both have a
// plausible wrong implementation:
//
//   1. it is a *request* carrying the project id (plus a nonce), not a mirror
//      of local state — the section lives in another view, so a bare
//      `setView("projects")` lands on the list rather than on the project;
//   2. it is consumed exactly once — a request left standing re-fires every
//      time the view is mounted, so closing the drill-down and coming back
//      would pop it open again.
//
// The per-surface tests then pin that each entry point exists *and* that a
// control which could open nothing (no project selected, "All projects", a
// project id that could not be resolved) is not offered at all.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

function read(rel) {
  return readFileSync(new URL(`../../src/components/${rel}`, import.meta.url), "utf8");
}

const chat = [
  read("ChatView.tsx"),
  read("chat/WorkspaceSections.tsx"),
  read("chat/use-surface-requests.ts"),
  read("chat/use-navigation-wiring.ts"),
  read("chat/WorkspaceSections.tsx"),
  read("chat/ComposerFooter.tsx"),
  read("chat/ChatInspectorColumn.tsx"),
].join("\n");
const section = read("sections/ProjectsSection.tsx");
const sidebar = read("ThreadSidebar.tsx");
const company = read("sections/CompanySection.tsx");
const detail = read("chat-shell/ProjectDetailPanel.tsx");
const menu = read("chat-shell/ProjectDropdownMenu.tsx");
const header = read("chat-shell/ProjectContextHeader.tsx");
const workforce = read("sections/WorkforceSection.tsx");
const board = read("sections/KanbanSection.tsx");

test("one handler carries the project id across views", () => {
  assert.match(
    chat,
    /request: projectDetailRequest,[\s\S]{0,100}setRequest: setProjectDetailRequest,[\s\S]{0,120}= useOneShotSurfaceRequest/,
    "the redirect must be one-shot state the shell owns, not a view switch alone",
  );
  assert.match(
    chat,
    /openOneShotSurface\(\s*requestProjectDetail,\s*\{ projectId, tab \},\s*"projects",/,
    "the request must carry the project AND a nonce: re-opening the project the " +
      "section already shows would otherwise be a state change React sees as unchanged",
  );

  // Every destination uses the same helpers, which mint the nonce and record
  // the request before switching views.
  const nonce = chat.indexOf("nonceRef.current += 1");
  const record = chat.indexOf("setRequest({ ...payload, nonce: nonceRef.current })", nonce);
  const request = chat.indexOf("requestOnce(payload)");
  const view = chat.indexOf("setView(view, params)", request);
  assert.ok(nonce !== -1, "the shared request helper must mint a nonce");
  assert.ok(record > nonce, "the helper must record a request after minting its nonce");
  assert.ok(request !== -1, "the project payload must flow through the shared request helper");
  assert.ok(record < request, "the one-shot helper must assign the nonce before navigation");
  assert.ok(
    request < view,
    "the view must switch after the request is recorded, or the section mounts empty",
  );
});

test("every one-shot destination shares the nonce and navigation path", () => {
  for (const request of [
    "requestProjectDetail",
    "requestProjectBoard",
    "requestBoardAssignee",
    "requestRoomOpen",
    "requestCompanyOpen",
  ]) {
    assert.match(
      chat,
      new RegExp(`openOneShotSurface\\(\\s*${request},`),
      `${request} must use the shared request and navigation sequence`,
    );
  }
});

test("the requested project is opened once, then acknowledged", () => {
  // The request's URL already names the project, so opening it replaces the
  // history entry instead of stacking a second one for the same page.
  const open = section.indexOf(
    'openInspector(request.projectId, request.tab, { history: "replace" })',
  );
  assert.notEqual(open, -1, "the section must open the project the request names");

  const ack = section.indexOf("onOpenProjectRequestHandled?.()", open);
  assert.notEqual(
    ack,
    -1,
    "the request must be acknowledged, or it re-fires on the next mount and the " +
      "operator who closed the drill-down lands back in it",
  );

  assert.match(
    section,
    /if \(!request\) return;/,
    'a cleared request must be a no-op, not an open of project ""',
  );
  assert.match(
    section,
    /openProjectRequest\?: \{ projectId: string; nonce: number; tab\?: InspectorTab \} \| null;/,
    "the request carries the project, its nonce, and any tab a caller asked for",
  );
});

test("the shell passes the request to the Projects view both ways", () => {
  assert.match(chat, /openProjectRequest=\{projectDetailRequest\}/);
  assert.match(
    chat,
    /onOpenProjectRequestHandled=\{\(\) => setProjectDetailRequest\(null\)\}/,
    "the owner must clear the request it is told was handled",
  );
  // Every consumer receives the same handler, so no surface can quietly grow a
  // second, differently-behaving redirect.
  const wired = chat.match(/onOpenProjectDetails=\{openProjectDetails\}/g) ?? [];
  assert.ok(
    wired.length >= 8,
    `expected the shell to hand the handler to at least 7 project surfaces, found ${wired.length}`,
  );
});

test("the composer owns project scope and warns before moving a conversation", () => {
  assert.match(
    chat,
    /projectPicker=\{\s*<ProjectDropdownMenu/,
    "project scope belongs beside the message field where it applies",
  );
  assert.match(
    menu,
    /if \(scopeOnly && conversationHasMessages\)/,
    "an existing conversation requires an explicit decision before its project changes",
  );
  assert.match(menu, /Its messages stay in this conversation/);
  assert.match(menu, /Move conversation/);
  assert.doesNotMatch(read("chat/ChatHeader.tsx"), /ProjectDropdownMenu/);
  assert.doesNotMatch(detail, /onPickProject|Switch Project/);
});

test("the legacy project context header preserves its explicit details route", () => {
  assert.match(
    menu,
    /onOpenDetails\?: \(projectId: string\) => void;/,
    "the menu must declare the route it offers",
  );
  assert.match(
    menu,
    /onOpenDetails\(project\.id\)/,
    "the menu must open the project it was opened for, not the project list",
  );
  assert.match(
    menu,
    /Full project details/,
    "the row must say which of the two projects surfaces it opens",
  );
  assert.match(
    header,
    /\.\.\.\(onOpenProjectDetails \? \{ onOpenDetails: onOpenProjectDetails \} : \{\}\)/,
    "the header must thread the handler through to the menu",
  );
  assert.match(
    header,
    /No fallback here on purpose/,
    "a fallback that only switches the view would advertise a full read and open " +
      "the list instead — the row must be withheld rather than mislabelled",
  );
});

test("every other surface that names a project renders its own route", () => {
  // Sidebar: one route per project group header.
  assert.match(
    sidebar,
    /onOpenProjectDetails\(group\.key\)/,
    "the sidebar groups conversations BY project; its group header must reach that project",
  );
  assert.match(sidebar, /Open full project details for/);

  // Companies: the portfolio lists linked projects by id.
  assert.match(
    company,
    /onOpenProjectDetails\(p\.project_id\)/,
    "a company's linked projects are reached from outside the Projects tab by definition",
  );

  // The in-chat inspector's header, on every one of its tabs.
  assert.match(detail, /onOpenProjectDetails\(project\.id\)/);

  // The Workforce pickers: presence panel and war room.
  const opened = workforce.match(/props\.onOpenProjectDetails\?\.\(/g) ?? [];
  assert.equal(
    opened.length,
    2,
    `both project pickers in the Workforce view must offer the read, found ${opened.length}`,
  );

  // The board, while it is filtered to one project.
  assert.match(board, /props\.onOpenProjectDetails\?\.\(projectFilter\)/);
});

test("a control that could open nothing is not offered", () => {
  // Board: "All projects" is no project, and "" is the honest *No project*
  // half of the filter — neither has an id to open.
  assert.match(
    board,
    /projectFilter && projectFilter !== "all" && props\.onOpenProjectDetails/,
    "the link must be withheld rather than pointing at nothing",
  );

  // Workforce: a picker with no selection names no project.
  assert.match(workforce, /selectedProject && props\.onOpenProjectDetails/);
  assert.match(workforce, /projectId && props\.onOpenProjectDetails/);

  // The rail menu only exists when the shell can honour it.
  assert.match(
    read("chat-shell/BotWorkspaceRail.tsx"),
    /\.\.\.\(onOpenProjectDetails \? \{ onOpenDetails: onOpenProjectDetails \} : \{\}\)/,
    "the sidebar rail's project menu must carry the handler too",
  );

  // And the row itself needs a project to open.
  assert.match(menu, /project && onOpenDetails &&/);
});

test("a project id in the URL is an entry point — the cross-route case", () => {
  // The bot's own page (`/bots/[name]`) is a *different route*: none of the
  // in-memory requests above survive that jump, so the URL is the only
  // channel there is. It is folded into the same one-shot request rather than
  // into a second mechanism, so there stays exactly one owner of the answer
  // to "which project is open" — and the nonce/acknowledge contract above is
  // inherited instead of reimplemented.
  assert.match(
    chat,
    /new URLSearchParams\(window\.location\.search\)/,
    "the shell reads the URL it deep-links from",
  );
  assert.match(chat, /\.get\("project"\)/, "the shell reads the parameter the bot page links with");
  assert.match(
    chat,
    /if \(projectId\) openProjectDetails\(projectId\)/,
    "and hands it to the same handler every other surface uses",
  );

  // Declared after `openProjectDetails`, so the resolver closes over an
  // initialised binding, and it runs post-hydration for the reason the view
  // seed documents: reading `window` during the first render is the SSR
  // mismatch that discarded the server-rendered tree.
  const declared = chat.indexOf("const openProjectDetails = ");
  const resolver = chat.indexOf("const applyUrlTargets = ");
  assert.notEqual(declared, -1, "the handler must exist");
  assert.ok(resolver > declared, "the URL resolver must be declared after the handler it calls");
  const resolverBody = chat.slice(resolver, chat.indexOf("useEffect(applyUrlTargets"));
  assert.match(resolverBody, /\.get\("project"\)/, "the resolver reads the project parameter");
});

// ---------------------------------------- the third pass: navigation is not a mutation

const rail = read("chat-shell/BotWorkspaceRail.tsx");
const groupProfile = read("groups/GroupProfilePanel.tsx");
const messagesRoomView = read("messages/RoomView.tsx");

test("no navigation control in the sidebar moves the active conversation", () => {
  // `onPickProject` is `handlePickProject` in ChatView, which moves the active
  // thread into the project (or scopes an unsent draft). The rail used to call
  // it before opening a project's tasks, files, overview, settings and
  // knowledge — so browsing a project relocated whatever the operator was
  // working on, with no label anywhere saying it would. The only place that
  // may move the conversation is the explicit "Switch Project" action.
  const movingCalls = rail.match(/onPickProject\(row\.projectId\)/g) || [];
  assert.equal(
    movingCalls.length,
    0,
    `navigation must not move the chat; found ${movingCalls.length} call(s)`,
  );
  assert.match(
    rail,
    /onSwitchProject=\{onPickProject\}/,
    "the deliberate switch action keeps the mutation — it is named for what it does",
  );
  // Expanding a folder is not a move either.
  assert.match(rail, /onClick=\{\(\) => \{\s*toggleProjectExpand\(row\.projectId\);/);
});

test("a project's Tasks row lands on the filtered board, not an unfiltered one", () => {
  assert.match(
    rail,
    /onOpenTasks=\{\s*onOpenProjectBoard\s*\? \(\) => onOpenProjectBoard\(row\.projectId\)/,
    "the board the row opens must be THIS project's board",
  );
  // Without the handler the control is withheld: an unfiltered board shows
  // every project at once, which is not the row it was clicked from.
  assert.match(rail, /\{onOpenProjectBoard && \(/);
});

test("a project's Knowledge row lands on the project's memory tab", () => {
  // The workspace Memory view is conversation-scoped, so the project's shared
  // memory lives in the hub's own tab; the request therefore carries a tab.
  assert.match(
    rail,
    /onOpenKnowledge=\{\(\) => onOpenProjectDetails\?\.\(row\.projectId, "memory"\)\}/,
    "the destination is the project's memory, not the conversation's",
  );
  assert.match(chat, /const openProjectDetails = \(projectId: string, tab\?: InspectorTab\)/);
});

test("a project row no longer offers Files — the Gateway has no project-scoped files read", () => {
  // FilesSection reads one thread's workspace; the only way the row could
  // "work" was to move the chat first. The item is withheld in a project row
  // and stays in the chat header's own menu, whose subject is the conversation.
  assert.match(rail, /hideFiles/, "the project row hides the conversation-scoped item");
  assert.match(
    read("chat-shell/ProjectDropdownMenu.tsx"),
    /\{!hideFiles && \(/,
    "the menu can withhold it",
  );
  assert.doesNotMatch(
    rail,
    /onOpenView\("files"\)/,
    "no navigation path pretends files are project-scoped",
  );
});

test("a project's room can open the project it is bound to", () => {
  // The hub's Room shortcut lands here, so this is the way back: without it
  // the room names its project, can unlink it, and never opens it.
  assert.match(groupProfile, /Open project read/, "the group profile offers the project read");
  assert.match(groupProfile, /props\.onOpenProjectDetails\?\.\(projectId\)/);
  assert.match(
    messagesRoomView,
    /onOpenProjectDetails=\{props\.onOpenProjectDetails\}/,
    "the messages view threads the handler down to the group profile",
  );
  // Wave 7.1: the messages view renders through the registry map; the
  // shell still supplies the same handler prop.
  assert.match(
    chat,
    /<RegistrySection\s+id="messages"[\s\S]{0,600}onOpenProjectDetails=\{openProjectDetails\}/,
    "the shell supplies it",
  );
});
