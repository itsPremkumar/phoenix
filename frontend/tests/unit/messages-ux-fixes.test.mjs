// messages-ux-fixes.test.mjs - the Messages UX-audit fix lane.
//
// Findings from PHOENIX_SWEEP_FINDINGS.md (UI/UX table): UX-2, UX-4, UX-7,
// UX-10, UX-13, UX-17..21. Each test states the defect it pins, so a regression
// fails with the reason instead of only a changed string.
//
// The pure rules are driven for real by transpiling the shipped source; the
// JSX wiring is pinned from the modules, the same contract style the other
// Messages suites use.
//
// node --test tests/unit/messages-ux-fixes.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("@typescript/typescript6");

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";

const MESSAGES_VIEW = read("../../src/lib/messages-view.ts");
const HOOK = moduleSource("useMessagesWorkspace.ts");
const SSE = moduleSource("use-room-sse.ts");
const ROOM_LIST = moduleSource("use-room-list.ts");
const LIST = moduleSource("ConversationList.tsx");
const TRANSCRIPT = moduleSource("RoomTranscript.tsx");
const MEMBERS = moduleSource("MembersPanel.tsx");
const HEADER = moduleSource("RoomHeader.tsx");
const DETAILS = moduleSource("DetailsPane.tsx");
const COMPOSER = moduleSource("MessageComposer.tsx");
const FLOATING_MENU_SHARED = read("../../src/components/floatingMenuShared.ts");

/* -- load the shipped pure modules ---------------------------------------- */

/**
 * Transpile one TS module to CommonJS and evaluate it with a require that only
 * resolves the modules it is allowed to depend on. A dependency the module
 * should not have throws, so an accidental import is a test failure rather
 * than a second implementation drifting beside this one.
 */
function compile(source, dependencies = {}) {
  const compiled = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
    },
  }).outputText;
  const shim = { exports: {} };
  const requireThatResolves = (name) => {
    const dependency = dependencies[name];
    if (dependency) return dependency;
    throw new Error(`${name} must not be imported by this module`);
  };
  new Function("require", "module", "exports", compiled)(
    requireThatResolves,
    shim,
    shim.exports,
  );
  return shim.exports;
}

const view = compile(MESSAGES_VIEW);
const headerRules = compile(moduleSource("room-header.ts"), {
  "@/lib/messages-view": view,
});
const composerRules = compile(moduleSource("composer.ts"), {
  "./room-header": headerRules,
});

/* -- UX-2: a live event re-reads without blanking the transcript ---------- */

test("reReadRoomState keeps an already-readable transcript readable", () => {
  const { reReadRoomState } = view;
  const ok = { name: "atlas", state: "ok" };
  // A live message/edit/reaction arrives while atlas is on screen: the
  // re-read must not flip the view back to "Reading #atlas…", which unmounted
  // the scroller and lost the operator's position.
  assert.equal(reReadRoomState(ok, "atlas"), ok, "same room, same object");
  // A failed or first read still shows the loading state it always did.
  assert.deepEqual(reReadRoomState({ name: "atlas", state: "failed" }, "atlas"), {
    name: "atlas",
    state: "loading",
  });
  assert.deepEqual(reReadRoomState(null, "atlas"), {
    name: "atlas",
    state: "loading",
  });
  // Switching rooms is a different transcript, so it starts over.
  assert.deepEqual(reReadRoomState(ok, "beacon"), {
    name: "beacon",
    state: "loading",
  });
});

test("opening a room re-reads through the shared state rule", () => {
  assert.match(
    ROOM_LIST,
    /setRoomRead\(\(prev\) => reReadRoomState\(prev, name\)\)/,
    "openRoom must not reset an ok read to loading on a live re-read",
  );
});

/* -- UX-4: "Open direct chat" opens the DM, it does not just register ----- */

test("starting a direct chat opens the thread it names", () => {
  const start = ROOM_LIST.indexOf("const startDm = () => {");
  assert.ok(start > -1, "startDm is defined");
  const end = ROOM_LIST.indexOf("const send = async", start);
  const body = ROOM_LIST.slice(start, end > start ? end : undefined);
  assert.match(body, /ensureRosterAgent\(/, "the agent is registered first");
  assert.match(body, /openDm\(/, "then the DM is opened");
  assert.ok(
    body.indexOf("openDm(") > body.indexOf("ensureRosterAgent("),
    "opening happens after registration, not instead of it",
  );
  // The list's control is the one that calls it.
  assert.match(LIST, /onClick=\{startDm\}/);
  assert.match(LIST, /aria-label="Open direct chat"/);
});

/* -- UX-7: per-message actions stay reachable on touch ------------------- */

test("the per-message action strip is visible on coarse pointers", () => {
  // It used to be hover-only (plus focus-within), so a touch device could
  // never reveal reply/react/edit/forward/delete at all.
  assert.match(
    TRANSCRIPT,
    /group-hover\/bubble:opacity-100 \[@media\(pointer:coarse\)\]:opacity-100/,
    "the hover reveal needs a coarse-pointer override",
  );
});

/* -- UX-10: the kanban card lands on the room's board, and says so ------- */

test("roomBoardId names the room's board scope", () => {
  const { roomBoardId } = view;
  assert.equal(roomBoardId("acme"), "company:acme");
  assert.equal(roomBoardId(null), "default");
  assert.equal(roomBoardId(undefined), "default");
  assert.equal(roomBoardId("  "), "default");
});

test("making a kanban card uses the room's board and scope, then confirms", () => {
  assert.match(
    TRANSCRIPT,
    /roomBoardId\(\s*activeConv\?\.companyId \?\? null,?\s*\)/,
    "the board comes from the room's company, not the literal default",
  );
  assert.match(TRANSCRIPT, /createPluginCard\(boardId,/);
  assert.doesNotMatch(
    TRANSCRIPT,
    /createPluginCard\("default"/,
    "a project-scoped room must not file its card on the shared board",
  );
  // The card carries the room's project/company binding.
  assert.match(TRANSCRIPT, /project_id: activeConv\?\.projectId \?\? null/);
  assert.match(TRANSCRIPT, /project_name: activeProject\?\.name \?\? null/);
  assert.match(TRANSCRIPT, /company_id: activeConv\?\.companyId \?\? null/);
  // Success was silent: the action must confirm where the card landed.
  assert.match(TRANSCRIPT, /data-kanban-card-notice/);
});

/* -- UX-13: the DM rail does not wear the group's copy ------------------- */

test("the DM rail names a direct chat and offers no add-member picker", () => {
  assert.match(
    MEMBERS,
    /isGroup \? "Members in this group" : "Members in this direct chat"/,
    "the heading branches on the conversation kind",
  );
  // The picker was dead in a DM: `roomName` is null there, so Add was
  // disabled forever and the select listed bots that could never be added.
  assert.match(MEMBERS, /\{isGroup && workspaceProps\.botNames\.length > 0 && \(/);
  const guardAt = MEMBERS.indexOf("{isGroup && workspaceProps.botNames.length > 0 && (");
  const selectAt = MEMBERS.indexOf("Bot to add to this room", guardAt);
  assert.ok(selectAt > guardAt, "the picker lives inside the group-only guard");
});

/* -- UX-17: the control says what it does -------------------------------- */

test("the close-view control is named honestly in the header and the rail", () => {
  // It never left the room - it only closed the view - so the destructive
  // "Leave room" wording was a false claim about membership.
  for (const [label, source] of [
    ["RoomHeader.tsx", HEADER],
    ["DetailsPane.tsx", DETAILS],
  ]) {
    assert.doesNotMatch(source, /Leave room/, label);
    assert.match(source, /Close conversation/, `${label} names the action`);
  }
});

/* -- UX-18: the header menu dismisses ------------------------------------ */

test("the header's more-actions menu closes on outside click and Escape", () => {
  assert.match(HEADER, /ref=\{menuRef\}/);
  assert.match(HEADER, /useDismissMenu\(menuOpen, menuRef, \(\) => setMenuOpen\(false\)\)/);
  assert.match(
    FLOATING_MENU_SHARED,
    /document\.addEventListener\("pointerdown", onPointerDown\)/,
  );
  assert.match(
    FLOATING_MENU_SHARED,
    /document\.removeEventListener\("pointerdown", onPointerDown\)/,
  );
  assert.match(
    FLOATING_MENU_SHARED,
    /if \(event\.key !== "Escape"\) return;[\s\S]{0,250}?event\.stopPropagation\(\);[\s\S]{0,100}?close\(\)/,
  );
});

/* -- UX-19: the composer menus dismiss ----------------------------------- */

test("the composer menus close on outside click and Escape", () => {
  assert.match(COMPOSER, /ref=\{composerCardRef\}/);
  assert.match(COMPOSER, /useDismissMenu\(menu !== null, composerCardRef, \(\) => setMenu\(null\)\)/);
  assert.match(
    FLOATING_MENU_SHARED,
    /document\.addEventListener\("pointerdown", onPointerDown\)/,
  );
  assert.match(
    FLOATING_MENU_SHARED,
    /document\.removeEventListener\("pointerdown", onPointerDown\)/,
  );
  assert.match(
    FLOATING_MENU_SHARED,
    /if \(event\.key !== "Escape"\) return;[\s\S]{0,250}?event\.stopPropagation\(\);[\s\S]{0,100}?close\(\)/,
  );
});

/* -- UX-20: forwarding destinations are selectable ----------------------- */

test("the forward picker offers the rooms as choices, not inert text", () => {
  assert.match(COMPOSER, /data-forward-destinations/);
  assert.match(COMPOSER, /onClick=\{\(\) => setForwardRoom\(r\.name\)\}/);
  assert.match(COMPOSER, /aria-pressed=\{forwardRoom === r\.name\}/);
});

/* -- UX-21: @ inserts at the caret ---------------------------------------- */

test("insertAtCaret inserts where the caret is and follows the text", () => {
  const { insertAtCaret } = composerRules;
  assert.deepEqual(insertAtCaret("hello world", 5, "@"), {
    text: "hello@ world",
    caret: 6,
  });
  assert.deepEqual(insertAtCaret("hello", 0, "@"), { text: "@hello", caret: 1 });
  assert.deepEqual(insertAtCaret("hello", 5, "@"), { text: "hello@", caret: 6 });
  assert.deepEqual(insertAtCaret("", 0, "@"), { text: "@", caret: 1 });
  // A stale caret is clamped, never trusted into a split string.
  assert.deepEqual(insertAtCaret("hello", -3, "@"), { text: "@hello", caret: 1 });
  assert.deepEqual(insertAtCaret("hello", 99, "@"), { text: "hello@", caret: 6 });
});

test("the @ button uses the caret-aware insert", () => {
  assert.match(COMPOSER, /insertAtCaret\(draft, caret, "@"\)/);
  assert.doesNotMatch(
    COMPOSER,
    /const next = `\$\{draft\}@`;/,
    "appending at the end is the defect",
  );
});

/* -- RT-11: a typing retraction clears the indicator ---------------------- */

test("a typing retraction clears the actor instead of showing them typing for 3s", () => {
  const start = SSE.indexOf('if (kind === "typing")');
  assert.ok(start > -1, "the typing branch lives in the room-event handler");
  const end = SSE.indexOf('if (kind === "poll"', start);
  const branch = SSE.slice(start, end > start ? end : undefined);
  // The frame is {type:"typing", actor, data:{is_typing}}; only an explicit
  // false retracts - a legacy frame without the field still means "typing".
  assert.match(branch, /\.is_typing/, "the frame's is_typing value is read");
  assert.match(branch, /=== false/, "only an explicit false retracts");
  const retractAt = branch.indexOf("=== false");
  const timerAt = branch.indexOf("setTimeout");
  assert.ok(
    retractAt > -1 && timerAt > retractAt,
    "the retraction is handled before the 3s auto-clear is armed",
  );
  assert.match(
    branch,
    /setTypingWho\(\(prev\) => \(prev === actor \? null : prev\)\)/,
    "the retraction clears only the actor who retracted",
  );
});
