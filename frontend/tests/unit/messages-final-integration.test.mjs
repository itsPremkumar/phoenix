// messages-final-integration.test.mjs - the final whole-branch review wave.
//
// Four integration defects across the Messages workspace:
//
// 1. Escape ownership: a local widget (room search, inline editor) dismisses
//    itself without clearing the composer draft.
// 2. Rail tab targeting: every "Details"/"members" entry point opens the tab it
//    names, even when the rail is already open.
// 3. Tree-lens selection: the GROUPS tree closes the inbox sheet it was picked
//    from at 768-1023.
// 4. A2A is one set: the folded section files a thread with the same proof the
//    header badge uses and is named exactly ("Agent-only threads"), while the
//    A2A chip keeps its documented meaning (the whole direct mailbox).
//
// The pure rules are driven for real by transpiling the shipped source; the
// JSX wiring is pinned from the modules, the same contract style the other
// Messages suites use.
//
// node --test tests/unit/messages-final-integration.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("typescript");

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";

const SECTION = read("../../src/components/sections/MessagesSection.tsx");
const MESSAGES_VIEW = read("../../src/lib/messages-view.ts");
const KEYMAP = moduleSource("keymap.ts");
const HOOK = moduleSource("useMessagesWorkspace.ts");
const HEADER = moduleSource("RoomHeader.tsx");
const TRANSCRIPT = moduleSource("RoomTranscript.tsx");
const RAIL = moduleSource("ContextRail.tsx");
const COMPOSER = moduleSource("MessageComposer.tsx");
const LIST = moduleSource("ConversationList.tsx");
const INBOX = moduleSource("inbox.ts");
const ROOM_HEADER = moduleSource("room-header.ts");
const COMPOSER_RULES = moduleSource("composer.ts");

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

const keymap = compile(KEYMAP);
const view = compile(MESSAGES_VIEW);
const inbox = compile(INBOX, { "@/lib/messages-view": view });
const headerRules = compile(ROOM_HEADER, { "@/lib/messages-view": view });

/* -- 1. Escape ownership -------------------------------------------------- */

test("Escape in a local widget dismisses it and keeps the composer draft", () => {
  // The dispatcher yields Escape to a focused field unless that field is the
  // composer - the one field whose Escape the workspace owns.
  assert.equal(
    keymap.fieldOwnsEscape(true, false),
    true,
    "room search and the inline editor own Escape",
  );
  assert.equal(
    keymap.fieldOwnsEscape(true, true),
    false,
    "the composer's Escape still reaches the workspace map",
  );
  assert.equal(keymap.fieldOwnsEscape(false, false), false);

  // Both widgets handle Escape themselves and stop it before the window map.
  assert.match(
    HEADER,
    /onKeyDown=\{\(e\) => \{[\s\S]{0,400}?e\.stopPropagation\(\);[\s\S]{0,200}?setRoomSearch\(""\);/,
    "room search stops Escape before clearing itself",
  );
  assert.match(
    TRANSCRIPT,
    /e\.key === "Escape"[\s\S]{0,400}?e\.stopPropagation\(\);[\s\S]{0,120}?setEditing\(null\);/,
    "the inline editor stops Escape before cancelling",
  );
  assert.match(
    HOOK,
    /fieldOwnsEscape\(inEditable, focus === composerRef\.current\)/,
    "the dispatcher asks the pure rule with the composer as the owned field",
  );
});

/* -- 2. rail tab targeting ------------------------------------------------ */

test("Details opens Details and the member pill opens Members, even when open", () => {
  // The tab lives in the workspace model, so a request can change it while the
  // rail is already open; the rail renders it instead of a private default.
  assert.match(
    HOOK,
    /const \[railTab, setRailTab\] = useState<ContextTabId>\("members"\);/,
  );
  assert.match(HOOK, /if \(tab\) setRailTab\(tab\);/);
  assert.match(
    RAIL,
    /const selectedIndex = CONTEXT_RAIL_TABS\.findIndex\(\(tab\) => tab\.id === railTab\);/,
  );
  assert.match(RAIL, /onClick=\{\(\) => setRailTab\(tab\.id\)\}/);
  assert.doesNotMatch(RAIL, /useState<ContextTabId>/);

  // Every entry point names the tab it wants.
  assert.match(HEADER, /setShowDetails\(true, "members"\)/);
  assert.match(HEADER, /setShowDetails\(true, "details"\)/);
  assert.match(COMPOSER, /setShowDetails\(true, "details"\)/);
});

/* -- 3. tree-lens selection closes the inbox sheet ------------------------ */

test("a GROUPS tree selection at sheet width closes the inbox sheet", () => {
  assert.match(LIST, /^\s*setListSheetOpen,$/m, "the list can close its sheet");
  assert.match(
    LIST,
    /onOpen=\{\(name\) => \{[\s\S]{0,600}?setListSheetOpen\(false\);[\s\S]{0,120}?openRoom\(name\);/,
    "the tree closes the sheet on the same path that opens the room",
  );
});

/* -- 4. A2A is one set ----------------------------------------------------- */

const ME = "operator";

const inboxItem = (messages, over = {}) => ({
  id: "dm:thread",
  kind: "dm",
  origin: "local",
  messages,
  unread: 0,
  projectId: null,
  companyId: null,
  scopeState: null,
  activity: null,
  presence: null,
  ...over,
});

/** The one section an item was filed under. */
const sectionFor = (item) => {
  const sections = inbox.inboxSections([item], ME);
  return sections.find((section) => section.rows.includes(item)) ?? null;
};

const sectionKeyFor = (item) => sectionFor(item)?.key ?? null;

const headerBadgeFor = (messages, over = {}) =>
  headerRules.roomHeaderContract({
    kind: "dm",
    peer: "ada",
    messages,
    me: ME,
    ...over,
  }).badge;

test("the A2A section files by the same proof as the header badge", () => {
  const cases = [
    ["proven agent-only", [{ sender: "ada", to: "bob" }]],
    ["unreported recipient", [{ sender: "ada", to: undefined }]],
    ["empty recipient", [{ sender: "ada", to: "" }]],
    ["addressed to you", [{ sender: "ada", to: ME }]],
    ["written by you", [{ sender: ME, to: "bob" }]],
    ["no loaded messages", []],
    [
      "mixed proof",
      [
        { sender: "ada", to: "bob" },
        { sender: "bob", to: undefined },
      ],
    ],
  ];
  for (const [label, messages] of cases) {
    const section = sectionKeyFor(inboxItem(messages));
    const badge = headerBadgeFor(messages);
    assert.equal(
      section === "agent-conversations",
      badge === "A2A",
      `${label}: section ${section} must agree with header ${badge}`,
    );
  }

  // The exact answers for the two rows that used to disagree.
  assert.equal(
    sectionKeyFor(inboxItem([{ sender: "ada", to: "bob" }])),
    "agent-conversations",
  );
  assert.equal(
    sectionKeyFor(inboxItem([{ sender: "ada", to: undefined }])),
    "direct",
    "an unreported recipient never proves agent-only",
  );
  assert.equal(headerBadgeFor([{ sender: "ada", to: undefined }]), "direct");

  // The section is named for exactly what it proves. "A2A" belongs to the
  // chip (the whole direct mailbox); a strict subset must not borrow it.
  const proven = sectionFor(inboxItem([{ sender: "ada", to: "bob" }]));
  assert.equal(proven?.label, "Agent-only threads");
  assert.doesNotMatch(proven?.label ?? "", /A2A/);

  // A Phoenix Link thread is external, not A2A, in both places.
  const link = inboxItem([{ sender: "remote", to: "bob" }], {
    id: "link:remote",
    origin: "phoenix-link",
  });
  assert.equal(sectionKeyFor(link), "direct");
  assert.equal(
    headerRules.roomHeaderContract({ kind: "link", peer: "remote", me: ME })
      .badge,
    "external",
  );
});

test("the folded section holds only the proven agent-only subset", () => {
  const rows =
    inbox
      .inboxSections(
        [
          inboxItem([{ sender: "ada", to: "bob" }], { id: "dm:proven" }),
          inboxItem([{ sender: "ada", to: undefined }], {
            id: "dm:unreported",
          }),
          inboxItem([{ sender: "ada", to: ME }], { id: "dm:to-me" }),
          inboxItem([{ sender: ME, to: "bob" }], { id: "dm:from-me" }),
          inboxItem([], { id: "dm:empty" }),
        ],
        ME,
      )
      .find((section) => section.key === "agent-conversations")
      ?.rows.map((row) => row.id) ?? [];
  assert.deepEqual(rows, ["dm:proven"]);
});

test("the A2A chip still means the whole direct mailbox", () => {
  const rows = [
    inboxItem([{ sender: "ada", to: "bob" }], { id: "dm:agent-agent" }),
    inboxItem([{ sender: "ada", to: ME }], { id: "dm:to-me" }),
    inboxItem([{ sender: ME, to: "ada" }], { id: "dm:from-me" }),
    inboxItem([{ sender: "ada", to: undefined }], { id: "dm:unreported" }),
    inboxItem([], { id: "link:remote", origin: "phoenix-link" }),
  ];
  for (const row of rows) {
    assert.equal(
      inbox.matchesInboxFilter(row, "a2a", ME),
      true,
      `${row.id} is a direct thread`,
    );
  }
  assert.equal(
    inbox.matchesInboxFilter(inboxItem([]), "a2a", ME),
    true,
    "even a thread with no loaded messages is in the direct mailbox",
  );

  // The chip's breadth and the section's proof are different sets, on purpose:
  // an unreported recipient is under A2A but not in "Agent-only threads".
  const unreported = inboxItem([{ sender: "ada", to: undefined }]);
  assert.equal(inbox.matchesInboxFilter(unreported, "a2a", ME), true);
  assert.equal(sectionKeyFor(unreported), "direct");
});

/* -- 5. house rules ------------------------------------------------------- */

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
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s\[]|$)/;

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

const TOUCHED = [
  ["sections/MessagesSection.tsx", SECTION],
  ["keymap.ts", KEYMAP],
  ["useMessagesWorkspace.ts", HOOK],
  ["RoomHeader.tsx", HEADER],
  ["RoomTranscript.tsx", TRANSCRIPT],
  ["ContextRail.tsx", RAIL],
  ["MessageComposer.tsx", COMPOSER],
  ["ConversationList.tsx", LIST],
  ["inbox.ts", INBOX],
  ["room-header.ts", ROOM_HEADER],
  ["composer.ts", COMPOSER_RULES],
];

test("the fix wave adds no suppressed or unsafe construct", () => {
  for (const [label, source] of TOUCHED) {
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
