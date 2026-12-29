// messages-navigation-a11y.test.mjs - M7 of the Messages workspace redesign.
//
// Keyboard, responsive and accessibility hardening:
//
// - ONE keyboard map (components/messages/keymap.ts): Ctrl/Cmd+K opens the room
//   switcher, `/` focuses the composer outside a field, Alt+Arrow opens the
//   neighbouring conversation, Esc closes search -> rail sheet -> composer, and
//   `?` lists the map.
// - The room switcher is a palette over the inbox (rooms and threads).
// - One responsive helper (components/messages/layout.ts) decides the four
//   widths: three columns >=1280, rail drawer 1024-1279, inbox sheet 768-1023,
//   one column <768.
// - Landmarks are labelled, the tab wiring is complete, sheets trap/return
//   focus, announcements exist for new messages and errors, and every touched
//   control reaches 44px on coarse pointers.
//
// The pure rules are driven for real by transpiling the shipped source; the
// JSX wiring is pinned from the modules, the same contract style the other
// Messages suites use.
//
// node --test tests/unit/messages-navigation-a11y.test.mjs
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

const SECTION = read("../../src/components/sections/MessagesSection.tsx");
const _WORKSPACE = [SECTION, ...MODULES.map(([, source]) => source)].join("\n");

const KEYMAP = moduleSource("keymap.ts");
const LAYOUT = moduleSource("layout.ts");
const PALETTE = moduleSource("palette.ts");
const SWITCHER = moduleSource("RoomSwitcher.tsx");
const PALETTE_SHELL = read("../../src/components/shell/palette-shared.tsx");
const HELP = moduleSource("ShortcutHelp.tsx");
const LIST = moduleSource("ConversationList.tsx");
const FILTER_BAR = moduleSource("MessagesFilterBar.tsx");
const RAIL = moduleSource("ContextRail.tsx");
const HEADER = moduleSource("RoomHeader.tsx");
const COMPOSER = moduleSource("MessageComposer.tsx");
const TRANSCRIPT = moduleSource("RoomTranscript.tsx");
const SHARED = moduleSource("shared.tsx");
const SEARCH = moduleSource("SearchResults.tsx");
// The workspace hook and the list model it composes: the openConversation
// opener moved to use-room-list.ts, the shortcut map stayed in the workspace.
const HOOK = ["useMessagesWorkspace.ts", "use-room-list.ts"]
  .map(moduleSource)
  .join("\n");

/** Evaluate one dependency-free module exactly as shipped. */
function loadModule(source, name) {
  const compiled = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
    },
  }).outputText;
  const shim = { exports: {} };
  const requireThatThrows = () => {
    throw new Error(`components/messages/${name} must stay dependency-free`);
  };
  new Function("require", "module", "exports", compiled)(
    requireThatThrows,
    shim,
    shim.exports,
  );
  return shim.exports;
}

const keymap = loadModule(KEYMAP, "keymap.ts");
const layout = loadModule(LAYOUT, "layout.ts");
const palette = loadModule(PALETTE, "palette.ts");

/* -- 1. the one keyboard map ---------------------------------------------- */

const NO_CONTEXT = {
  inEditable: false,
  searchActive: false,
  railSheetOpen: false,
  composerHasText: false,
};

test("each chord maps to its one action", () => {
  assert.equal(
    keymap.resolveShortcut({ key: "k", ctrlKey: true }, NO_CONTEXT),
    "open-room-switcher",
  );
  assert.equal(
    keymap.resolveShortcut({ key: "K", metaKey: true }, NO_CONTEXT),
    "open-room-switcher",
    "Cmd+K is the same chord on macOS",
  );
  assert.equal(keymap.resolveShortcut({ key: "/" }, NO_CONTEXT), "focus-composer");
  assert.equal(
    keymap.resolveShortcut({ key: "ArrowUp", altKey: true }, NO_CONTEXT),
    "previous-conversation",
  );
  assert.equal(
    keymap.resolveShortcut({ key: "ArrowDown", altKey: true }, NO_CONTEXT),
    "next-conversation",
  );
  assert.equal(keymap.resolveShortcut({ key: "?" }, NO_CONTEXT), "show-shortcut-help");
  assert.equal(keymap.resolveShortcut({ key: "x" }, NO_CONTEXT), null);
  assert.equal(
    keymap.resolveShortcut({ key: "ArrowUp" }, NO_CONTEXT),
    null,
    "a bare arrow belongs to the page, not the map",
  );
});

test("/ is ignored while typing in a field", () => {
  for (const focus of [
    { tagName: "INPUT" },
    { tagName: "textarea" },
    { tagName: "SELECT" },
    { tagName: "div", isContentEditable: true },
    {
      tagName: "div",
      getAttribute: (name) => (name === "contenteditable" ? "true" : null),
    },
  ]) {
    assert.equal(keymap.isEditableFocus(focus), true, JSON.stringify(focus));
    assert.equal(
      keymap.resolveShortcut({ key: "/" }, { ...NO_CONTEXT, inEditable: true }),
      null,
    );
    assert.equal(
      keymap.resolveShortcut(
        { key: "ArrowDown", altKey: true },
        { ...NO_CONTEXT, inEditable: true },
      ),
      null,
      "Alt+Arrow keeps its text-editing meaning inside a field",
    );
  }
  assert.equal(keymap.isEditableFocus({ tagName: "BUTTON" }), false);
  assert.equal(keymap.isEditableFocus(null), false);
  // Ctrl/Cmd+K is the one chord that still works from a field.
  assert.equal(
    keymap.resolveShortcut(
      { key: "k", ctrlKey: true },
      { ...NO_CONTEXT, inEditable: true },
    ),
    "open-room-switcher",
  );
});

test("Esc closes search, then the rail sheet, then the composer", () => {
  const esc = { key: "Escape" };
  assert.equal(
    keymap.resolveShortcut(esc, {
      inEditable: true,
      searchActive: true,
      railSheetOpen: true,
      composerHasText: true,
    }),
    "close-search",
    "search mode is the first thing Esc closes",
  );
  assert.equal(
    keymap.resolveShortcut(esc, {
      inEditable: false,
      searchActive: false,
      railSheetOpen: true,
      composerHasText: true,
    }),
    "close-context-rail",
  );
  assert.equal(
    keymap.resolveShortcut(esc, {
      inEditable: false,
      searchActive: false,
      railSheetOpen: false,
      composerHasText: true,
    }),
    "clear-composer",
  );
  assert.equal(keymap.resolveShortcut(esc, NO_CONTEXT), null);
});

test("Alt+Arrow steps through the list order and stops at the ends", () => {
  const ids = ["a", "b", "c"];
  assert.equal(keymap.stepConversation(ids, "b", 1), "c");
  assert.equal(keymap.stepConversation(ids, "b", -1), "a");
  assert.equal(keymap.stepConversation(ids, null, 1), "a");
  assert.equal(keymap.stepConversation(ids, null, -1), "c");
  assert.equal(keymap.stepConversation(ids, "a", -1), null, "no wrap past the start");
  assert.equal(keymap.stepConversation(ids, "c", 1), null, "no wrap past the end");
  assert.equal(keymap.stepConversation(ids, "gone", 1), "a");
  assert.equal(keymap.stepConversation([], "a", 1), null);
});

test("the shortcut map documents every chord once", () => {
  const chords = keymap.SHORTCUT_MAP.map((entry) => entry.keys).join(" | ");
  for (const chord of ["Ctrl/⌘ K", "/", "Alt ↑", "Alt ↓", "Esc", "?"]) {
    assert.ok(chords.includes(chord), `${chord} must be documented`);
  }
  for (const entry of keymap.SHORTCUT_MAP) {
    assert.ok(entry.label.trim().length > 0, "every chord has a label");
  }
});

test("the workspace installs the map once, as a dispatcher", () => {
  assert.match(HOOK, /resolveShortcut\(/);
  assert.match(HOOK, /const shortcutRef = useRef</);
  assert.match(HOOK, /case "open-room-switcher":/);
  assert.match(HOOK, /case "focus-composer":/);
  assert.match(HOOK, /case "previous-conversation":/);
  assert.match(HOOK, /case "next-conversation":/);
  assert.match(HOOK, /case "close-search":/);
  assert.match(HOOK, /case "close-context-rail":/);
  assert.match(HOOK, /case "clear-composer":/);
  assert.match(HOOK, /case "show-shortcut-help":/);
  // One window listener owns the map - no scattered per-chord handlers.
  assert.equal(
    (HOOK.match(/window\.addEventListener\("keydown"/g) ?? []).length,
    1,
  );
});

/* -- 2. the room switcher palette ----------------------------------------- */

const CONVS = [
  {
    id: "group:alpha",
    kind: "group",
    title: "# alpha",
    subtitle: "2 members",
    lastText: "deploy is green",
    lastAt: null,
    unread: 0,
    members: ["ada", "bob"],
  },
  {
    id: "dm:ada",
    kind: "dm",
    title: "ada",
    subtitle: "direct thread",
    lastText: "hello from the thread",
    lastAt: null,
    unread: 0,
    members: [],
  },
];

test("the palette lists rooms and threads, and narrows by query", () => {
  const all = palette.paletteGroups(CONVS, "");
  assert.deepEqual(all.rooms.map((entry) => entry.id), ["group:alpha"]);
  assert.deepEqual(all.threads.map((entry) => entry.id), ["dm:ada"]);
  assert.deepEqual(
    palette.flattenPalette(all).map((entry) => entry.id),
    ["group:alpha", "dm:ada"],
    "the flat order is rooms then threads, the order the listbox renders",
  );
  assert.deepEqual(
    palette.paletteGroups(CONVS, "deploy").rooms.map((entry) => entry.id),
    ["group:alpha"],
  );
  assert.equal(palette.paletteGroups(CONVS, "deploy").threads.length, 0);
  assert.equal(
    palette.paletteGroups(CONVS, "zzz").rooms.length,
    0,
    "no match is empty, never the whole list",
  );
});

test("the palette opens the selected conversation and closes", () => {
  assert.match(SWITCHER, /<dialog/);
  assert.match(SWITCHER, /aria-modal="true"/);
  assert.match(SWITCHER, /role="combobox"/);
  assert.match(SWITCHER, /role="listbox"/);
  assert.match(SWITCHER, /role="option"/);
  assert.match(SWITCHER, /paletteGroups\(allConvs, query\)/);
  assert.match(SWITCHER, /event\.key === "Enter"/);
  assert.match(SWITCHER, /openConversation\(/);
  assert.match(SWITCHER, /setSwitcherOpen\(false\)/);
  // Focus containment and scroll locking are owned by the shared palette shell.
  assert.match(SWITCHER, /usePaletteShell\(/);
  assert.match(PALETTE_SHELL, /useFocusTrap\(panelRef, open, onClose, false\)/);
  assert.match(PALETTE_SHELL, /useScrollLock\(open\)/);
});

test("one openConversation routes a room and a thread", () => {
  assert.match(HOOK, /const openConversation = \(conv: Conv\) => \{/);
  // External/link routing is gone from Messages: one opener, local rows only.
  assert.doesNotMatch(HOOK, /phoenix-link|PhoenixLink|openLink|conv\.origin/);
  assert.match(HOOK, /if \(conv\.kind === "group"\) \{/);
  assert.match(HOOK, /openDm\(conv\.title, dms\.find\(\(d\) => d\.id === conv\.id\)\?\.messages \?\? \[\]\)/);
  // The row, the palette and Alt+Arrow all go through it.
  assert.match(LIST, /openConversation\(c\)/);
  assert.match(SWITCHER, /openConversation\(/);
  assert.match(HOOK, /stepOpenConversation\(/);
});

/* -- 3. responsive at four widths ---------------------------------------- */

test("the responsive helper returns the right layout at every boundary", () => {
  assert.equal(layout.messagesLayout(1279), "rail-drawer");
  assert.equal(layout.messagesLayout(1280), "three-column");
  // Two-pane from 768px: the inbox stays beside the conversation instead
  // of hiding behind a sheet at ordinary window widths.
  assert.equal(layout.messagesLayout(1023), "rail-drawer");
  assert.equal(layout.messagesLayout(1024), "rail-drawer");
  assert.equal(layout.messagesLayout(767), "single");
  assert.equal(layout.messagesLayout(768), "rail-drawer");
  assert.equal(layout.messagesLayout(1920), "three-column");
});

test("the layout flags describe which panes are sheets", () => {
  const three = layout.layoutFlags("three-column");
  assert.equal(three.railIsColumn, true);
  assert.equal(three.railIsSheet, false);
  assert.equal(three.listIsSheet, false);
  assert.equal(three.needsBack, false);
  for (const name of ["rail-drawer", "list-sheet", "single"]) {
    assert.equal(layout.layoutFlags(name).railIsSheet, true, name);
  }
  assert.equal(layout.layoutFlags("list-sheet").listIsSheet, true);
  assert.equal(layout.layoutFlags("single").singleColumn, true);
  assert.equal(layout.layoutFlags("single").needsBack, true);
});

test("the workspace listens at 768/1024/1280 and the rail columns only at 1280", () => {
  assert.match(HOOK, /window\.matchMedia\("\(min-width: 768px\)"\)/);
  // M2 pinned this call; the layout listener keeps it as one of the three.
  assert.match(HOOK, /window\.matchMedia\("\(min-width: 1024px\)"\)/);
  assert.match(HOOK, /window\.matchMedia\("\(min-width: 1280px\)"\)/);
  assert.match(HOOK, /const railWide = layout === "three-column";/);
  assert.match(HOOK, /messagesLayout\(window\.innerWidth\)/);
});

test("the inbox is a left sheet and the rail a right drawer below 1280", () => {
  assert.match(RAIL, /if \(!railWide\) \{/);
  assert.match(RAIL, /<Sheet[\s\S]{0,120}?side="right"/);
  assert.match(SECTION, /<Sheet[\s\S]{0,160}?side="left"/);
  assert.match(SECTION, /title="Conversations"/);
  // Never trapped: the list sheet has a close control (Sheet's own) and the
  // header's back control opens it.
  assert.match(HEADER, /setListSheetOpen\(true\)/);
  assert.match(HEADER, /setSel\(null\)/);
});

/* -- 4. landmarks, tabs, announcements ------------------------------------ */

test("rooms and the rail are labelled landmarks", () => {
  assert.match(LIST, /<nav[\s\S]{0,160}?aria-label="Rooms and threads"/);
  assert.match(RAIL, /<aside[\s\S]{0,260}?aria-label="Conversation details"/);
  assert.match(RAIL, /<Sheet open onClose=\{onClose\} side="right" title="Conversation details">/);
});

test("the rail tabs keep the full ARIA wiring", () => {
  assert.match(RAIL, /role="tablist"/);
  assert.match(RAIL, /aria-label="Room context"/);
  assert.match(RAIL, /role="tab"/);
  assert.match(RAIL, /aria-selected=\{selected\}/);
  assert.match(RAIL, /aria-controls=\{contextPanelId\(tab\.id\)\}/);
  assert.match(RAIL, /id=\{contextTabId\(tab\.id\)\}/);
  assert.match(RAIL, /role="tabpanel"/);
  assert.match(RAIL, /id=\{contextPanelId\(props\.id\)\}/);
  assert.match(RAIL, /aria-labelledby=\{contextTabId\(props\.id\)\}/);
  assert.match(RAIL, /hidden=\{props\.activeTab !== props\.id\}/);
});

test("the group lenses are a wired tablist too", () => {
  assert.match(LIST, /role="tablist"/);
  assert.match(LIST, /aria-label="Group views"/);
  assert.match(LIST, /aria-controls=\{GROUP_VIEWS_PANEL_ID\}/);
  assert.match(LIST, /id=\{groupTabId\(t\.key\)\}/);
  assert.match(LIST, /role="tabpanel"/);
  assert.match(LIST, /labelledBy=\{groupTabId\(groupsTab\)\}/);
  assert.match(LIST, /aria-labelledby=\{props\.labelledBy\}/);
});

test("new messages and errors are announced", () => {
  assert.match(TRANSCRIPT, /aria-live="polite"/);
  assert.match(TRANSCRIPT, /aria-atomic="true"/);
  assert.match(SECTION, /role="alert"/);
  assert.match(SECTION, /aria-live="assertive"/);
  assert.match(SEARCH, /role="alert"/);
});

test("focus is visible on the touched controls", () => {
  assert.match(SHARED, /export const FOCUS_RING =/);
  for (const [label, source] of [
    ["ConversationList", LIST],
    ["ContextRail", RAIL],
    ["MessageComposer", COMPOSER],
    ["RoomHeader", HEADER],
    ["RoomSwitcher", SWITCHER],
    ["ShortcutHelp", HELP],
  ]) {
    assert.match(source, /FOCUS_RING|focus-visible:ring-2/, label);
  }
});

/* -- 5. 44px targets on coarse pointers ----------------------------------- */

const COARSE_HIT = /\[@media\(pointer:coarse\)\]:min-h-11/;

test("the named controls reach 44px on coarse pointers", () => {
  // Chips (the top filter bar), rows and the group tabs each carry the rule in
  // their shared class.
  assert.match(FILTER_BAR, /const CHIP_CLASS =[\s\S]{0,600}?\[@media\(pointer:coarse\)\]:min-h-11/);
  assert.match(LIST, /const ROW_CLASS =[\s\S]{0,600}?\[@media\(pointer:coarse\)\]:min-h-11/);
  assert.match(LIST, /const GROUP_TAB_CLASS =[\s\S]{0,600}?\[@media\(pointer:coarse\)\]:min-h-11/);
  // Rail tabs.
  assert.match(RAIL, COARSE_HIT);
  // Composer controls: mention, attach, send and the overflow.
  const composerHits = (COMPOSER.match(/\[@media\(pointer:coarse\)\]:min-(?:h|w)-11/g) ?? []).length;
  assert.ok(composerHits >= 4, `composer controls (found ${composerHits})`);
});

/* -- 6. reduced motion ---------------------------------------------------- */

/**
 * A transition utility written without its `motion-safe:` guard.
 *
 * `motion-reduce:transition-none` is the opt-out and is not flagged; a plain
 * `transition-colors` is.
 */
function unguardedTransitions(source) {
  return source.match(/(?<!motion-safe:)\btransition-(?:colors|opacity|transform|all)\b/g) ?? [];
}

test("every new transition is motion-safe with a reduce opt-out", () => {
  for (const [label, source] of [
    ["RoomSwitcher.tsx", SWITCHER],
    ["ShortcutHelp.tsx", HELP],
    ["ConversationList.tsx", LIST],
    ["ContextRail.tsx", RAIL],
    ["MessageComposer.tsx", COMPOSER],
    ["RoomHeader.tsx", HEADER],
    ["RoomTranscript.tsx", TRANSCRIPT],
    ["SearchResults.tsx", SEARCH],
    ["shared.tsx", SHARED],
    ["MessagesSection.tsx", SECTION],
  ]) {
    assert.deepEqual(unguardedTransitions(source), [], label);
  }
  assert.match(SWITCHER, /motion-reduce:animate-none/);
  assert.match(HELP, /motion-reduce:transition-none/);
});

/* -- fix round 1: the reviewed findings ----------------------------------- */

test("the inbox sheet renders its own copy of the list (Critical 1)", () => {
  // Both copies used to return null on the same model, so the sheet opened
  // empty. The master column yields; the sheet copy does not.
  assert.equal(
    layout.inboxCopyVisible({ inSheet: true, listIsSheet: true, listSheetOpen: true }),
    true,
    "the sheet's copy must render while the sheet is open",
  );
  assert.equal(
    layout.inboxCopyVisible({ inSheet: false, listIsSheet: true, listSheetOpen: true }),
    false,
    "the master column yields to the sheet",
  );
  assert.equal(
    layout.inboxCopyVisible({ inSheet: false, listIsSheet: true, listSheetOpen: false }),
    true,
  );
  assert.equal(
    layout.inboxCopyVisible({ inSheet: false, listIsSheet: false, listSheetOpen: true }),
    true,
    "the flag is meaningless outside the list-sheet layout",
  );
  // The wiring: the sheet passes the flag, and the pinned master call stays.
  assert.match(
    LIST,
    /inboxCopyVisible\(\{ inSheet, listIsSheet, listSheetOpen \}\)/,
  );
  assert.match(SECTION, /<ConversationList model=\{model\} inSheet \/>/);
  assert.match(SECTION, /list=\{<ConversationList model=\{model\} \/>\}/);
});

test("Escape in the mention palette keeps the draft (Important 2)", () => {
  assert.equal(
    keymap.resolveShortcut(
      { key: "Escape" },
      {
        ...NO_CONTEXT,
        inEditable: true,
        composerHasText: true,
        mentionPaletteOpen: true,
      },
    ),
    null,
    "the palette's own Escape handler owns the key, so nothing clears the draft",
  );
  // Without the palette the same key still clears the draft.
  assert.equal(
    keymap.resolveShortcut(
      { key: "Escape" },
      { ...NO_CONTEXT, inEditable: true, composerHasText: true },
    ),
    "clear-composer",
  );
  assert.match(HOOK, /mentionPaletteOpen: mentionRows\.length > 0/);
});

test("Alt+Arrow does not also move roving focus (Important 3)", () => {
  assert.equal(keymap.isPlainArrow({ altKey: true }), false);
  assert.equal(keymap.isPlainArrow({ ctrlKey: true }), false);
  assert.equal(keymap.isPlainArrow({ metaKey: true }), false);
  assert.equal(keymap.isPlainArrow({}), true);
  assert.equal(keymap.isPlainArrow({ altKey: false, ctrlKey: false }), true);
  assert.match(HOOK, /if \(!isPlainArrow\(e\)\) return;/);
});

test("the active palette option is scrolled into view (Important 4)", () => {
  assert.match(SWITCHER, /useActivePaletteOption\(/);
  assert.match(PALETTE_SHELL, /document\.getElementById\(activeId\)\?\.scrollIntoView\(\{ block: "nearest" \}\)/);
});

/* -- 7. house rules ------------------------------------------------------- */

/** Blank out comments before class-name and banned-construct scanning. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`, `value!()`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/;

function forbiddenFindings(source) {
  const body = stripComments(source);
  const findings = [
    ["raw palette class", RAW_PALETTE.test(body)],
    ["10px type", /text-\[10px\]/.test(body)],
    ["window.confirm", /window\.confirm/.test(body)],
    ["suppressed check", /@ts-ignore|@ts-expect-error|eslint-disable/.test(source)],
    ["any cast", /\bas\s+any\b|\bas\s+unknown\s+as\b/.test(body)],
    ["non-null assertion", NON_NULL_ASSERTION.test(body)],
  ];
  return findings.filter(([, hit]) => hit).map(([label]) => label);
}

test("the M7 files add no suppressed or unsafe construct", () => {
  for (const [label, source] of [
    ["sections/MessagesSection.tsx", SECTION],
    ["keymap.ts", KEYMAP],
    ["layout.ts", LAYOUT],
    ["palette.ts", PALETTE],
    ["RoomSwitcher.tsx", SWITCHER],
    ["ShortcutHelp.tsx", HELP],
    ["ConversationList.tsx", LIST],
    ["ContextRail.tsx", RAIL],
    ["RoomHeader.tsx", HEADER],
    ["MessageComposer.tsx", COMPOSER],
    ["RoomTranscript.tsx", TRANSCRIPT],
    ["SearchResults.tsx", SEARCH],
    ["shared.tsx", SHARED],
    ["useMessagesWorkspace.ts", HOOK],
  ]) {
    assert.deepEqual(forbiddenFindings(source), [], label);
  }
});

test("the forbidden-construct scan detects each construct it forbids", () => {
  const probes = {
    "raw palette class": '<div className="bg-rose-500" />',
    "10px type": '<span className="text-[10px]" />',
    "window.confirm": 'window.confirm("go?")',
    "suppressed check": "// @ts-ignore\nconst value = 1;",
    "any cast": "const value = payload as any;",
    "non-null assertion": "const name = bot!.name; const run = value!();",
  };
  for (const [label, probe] of Object.entries(probes)) {
    assert.ok(
      forbiddenFindings(probe).includes(label),
      `the scan must detect ${label}`,
    );
  }
  assert.deepEqual(forbiddenFindings("const value = 1;"), []);
});
