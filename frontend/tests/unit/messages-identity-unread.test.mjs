// messages-identity-unread.test.mjs - M6 of the Messages workspace redesign.
//
// One identity, one presence and one unread resolver for every surface. The
// inbox row, the room header and the members rail used to assemble an agent's
// name, avatar, tint and status from whichever read they happened to hold, so
// the same agent could render differently in each list. The three derivations
// are pure (components/messages/identity.ts, roster.ts, inbox.ts), so they are
// driven for real here by transpiling the shipped source; the JSX wiring is
// pinned from the modules, the same contract style the other Messages suites
// use.
//
// node --test tests/unit/messages-identity-unread.test.mjs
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
// The workspace hook and the hooks it composes: a source pin follows the code
// it pins when a block moves into one of the extracted hooks.
const WORKSPACE = [
  "useMessagesWorkspace.ts",
  "use-room-list.ts",
  "use-room-presence.ts",
  "use-room-activity.ts",
  "use-room-polls.ts",
  "use-room-sse.ts",
]
  .map(moduleSource)
  .join("\n");

/* -- load the shipped pure modules ---------------------------------------- */

/**
 * Transpile one TS/TSX module to CommonJS and evaluate it with a require that
 * only resolves the modules it is allowed to depend on. A dependency the module
 * should not have throws, so an accidental import is a test failure rather than
 * a second implementation drifting beside this one.
 */
function compile(source, dependencies) {
  const compiled = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      jsx: ts.JsxEmit.React,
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

// The real sender hash lives in @/lib/comm, which owns the network imports
// this suite must not load; the resolver is handed the same function shape.
const senderColor = (name) => `accent:${name}`;
const shared = compile(moduleSource("shared.tsx"), {});
const identity = compile(moduleSource("identity.ts"), {
  "@/lib/comm": { senderColor },
  "./shared": shared,
});
const presence = compile(moduleSource("roster.ts"), {});
const view = compile(read("../../src/lib/messages-view.ts"), {});
const inbox = compile(moduleSource("inbox.ts"), {
  "@/lib/messages-view": view,
});

/* -- 1. one identity, whichever surface asks ------------------------------ */

test("one agent resolves to one identity, whichever surface asks", () => {
  const signals = {
    name: "ada",
    displayName: "Ada Lovelace",
    avatar: "https://example.test/ada.png",
  };
  const inboxRow = identity.resolveIdentity(signals);
  const roomHeader = identity.resolveIdentity(signals);
  const railMember = identity.resolveIdentity(signals);
  assert.deepEqual(inboxRow, roomHeader);
  assert.deepEqual(roomHeader, railMember);
  assert.equal(inboxRow.displayName, "Ada Lovelace");
  assert.equal(inboxRow.handle, "@ada");
  assert.equal(inboxRow.initials, "AD");
  assert.equal(inboxRow.accent, senderColor("ada"));
  assert.equal(inboxRow.avatar, "https://example.test/ada.png");
});

test("partial signals fill the same gaps the same way", () => {
  const bare = identity.resolveIdentity({ name: "ada" });
  assert.equal(bare.displayName, "ada");
  assert.equal(bare.handle, "@ada");
  assert.equal(bare.initials, "AD");
  assert.equal(bare.avatar, null);
  assert.equal(bare.accent, senderColor("ada"));
  // An absent signal is the same as one that was read and came back empty.
  assert.deepEqual(
    identity.resolveIdentity({ name: "ada", displayName: null, avatar: null }),
    bare,
  );
  // A picture changes only the picture: name, handle, initials and tint stay.
  const withFace = identity.resolveIdentity({
    name: "ada",
    avatar: "https://example.test/ada.png",
  });
  assert.equal(withFace.avatar, "https://example.test/ada.png");
  assert.equal(withFace.displayName, bare.displayName);
  assert.equal(withFace.handle, bare.handle);
  assert.equal(withFace.initials, bare.initials);
  assert.equal(withFace.accent, bare.accent);
});

test("a room keeps one group identity and never borrows a sender hash", () => {
  const titled = identity.resolveIdentity({ name: "# project-atlas", group: true });
  const bare = identity.resolveIdentity({ name: "project-atlas", group: true });
  assert.deepEqual(titled, bare);
  assert.equal(titled.displayName, "# project-atlas");
  assert.equal(titled.handle, "#project-atlas");
  assert.equal(titled.accent, identity.GROUP_ACCENT);
  assert.equal(titled.group, true);
});

/* -- 2. one presence vocabulary ------------------------------------------ */

test("unknown is its own presence, never offline", () => {
  const unknown = presence.resolvePresence(null);
  const offline = presence.resolvePresence("offline");
  assert.equal(unknown.kind, "unknown");
  assert.equal(offline.kind, "offline");
  assert.notEqual(unknown.kind, offline.kind);
  assert.notEqual(unknown.dotClass, offline.dotClass);
  assert.equal(unknown.working, false);
  assert.equal(offline.working, false);
  // A word nobody taught the resolver is unknown, not quietly offline.
  assert.equal(presence.resolvePresence("something-new").kind, "unknown");
});

test("every existing status maps to the one presence vocabulary", () => {
  const cases = [
    ["online", "online", true],
    ["busy", "busy", true],
    ["idle", "paused", false],
    ["paused", "paused", false],
    ["offline", "offline", false],
    ["unknown", "unknown", false],
    [null, "unknown", false],
  ];
  for (const [reported, kind, working] of cases) {
    const fact = presence.resolvePresence(reported);
    assert.equal(fact.kind, kind, String(reported));
    assert.equal(fact.working, working, String(reported));
    assert.ok(fact.label.length > 0, String(reported));
    assert.equal(presence.presenceDotClass(reported), fact.dotClass);
  }
});

test("the roster headline counts only working presence", () => {
  assert.equal(
    presence.busySummary([
      { state: "online" },
      { state: "busy" },
      { state: "idle" },
    ]),
    "2 of 3 working now",
  );
  assert.equal(presence.busySummary([{ state: null }]), "no member state reported");
  assert.equal(presence.busySummary([{ state: "offline" }]), "none working now");
});

/* -- 3. one unread fact --------------------------------------------------- */

test("an unreported unread count stays null, never 0", () => {
  const unreported = inbox.resolveUnread({ count: 3, reported: false });
  assert.equal(unreported.count, null);
  assert.equal(unreported.hasUnread, false);
  assert.equal(unreported.attention, null);
  assert.equal(unreported.pillLabel, "–");
  assert.equal(unreported.label, "Unread count not reported");
  assert.equal(inbox.resolveUnread({ count: null }).count, null);
  assert.equal(inbox.resolveUnread({ count: undefined }).count, null);
});

test("a measured zero stays zero and asks for nothing", () => {
  const zero = inbox.resolveUnread({ count: 0 });
  assert.equal(zero.count, 0);
  assert.equal(zero.hasUnread, false);
  assert.equal(zero.attention, null);
  assert.equal(zero.attentionLabel, null);
  assert.equal(zero.pillLabel, null);
  assert.equal(zero.label, "No unread messages");
});

test("a positive count derives its attention kind and label once", () => {
  const one = inbox.resolveUnread({ count: 1 });
  const many = inbox.resolveUnread({ count: 120 });
  assert.equal(one.count, 1);
  assert.equal(one.hasUnread, true);
  assert.equal(one.attention, "unread");
  assert.equal(one.attentionLabel, inbox.ATTENTION_LABELS.unread);
  assert.equal(one.label, "1 unread message");
  assert.equal(many.pillLabel, "99+");
  assert.equal(many.label, "120 unread messages");
});

/* -- 4. the surfaces consume the resolvers -------------------------------- */

test("the inbox row, the room header and the rail use one identity resolver", () => {
  for (const surface of [
    "ConversationList.tsx",
    "RoomHeader.tsx",
    "MemberRow.tsx",
  ]) {
    assert.match(
      moduleSource(surface),
      /resolveIdentity\(/,
      `${surface} must ask the identity resolver`,
    );
  }
});

test("presence is rendered from the one vocabulary", () => {
  assert.match(moduleSource("ConversationList.tsx"), /presenceDotClass\(/);
  assert.match(moduleSource("MembersPanel.tsx"), /const dot = presenceDotClass;/);
  assert.match(moduleSource("RoomHeader.tsx"), /busySummary\(/);
  assert.match(WORKSPACE, /resolvePresence\(/);
});

test("unread is rendered from the one fact", () => {
  assert.match(moduleSource("ConversationList.tsx"), /resolveUnread\(/);
  assert.match(WORKSPACE, /resolveUnread\(/);
  assert.match(moduleSource("inbox.ts"), /export function resolveUnread\(/);
});

test("the duplicates the resolvers replace are gone", () => {
  const stripComments = (source) =>
    source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
  // The avatar mark no longer hashes its own tint or cuts its own initials.
  assert.doesNotMatch(stripComments(moduleSource("Avatar.tsx")), /senderColor|initials\(/);
  // The member row and the excluded list read the identity's accent.
  assert.doesNotMatch(stripComments(moduleSource("MemberRow.tsx")), /senderColor/);
  assert.doesNotMatch(stripComments(moduleSource("MembersPanel.tsx")), /senderColor/);
  // The busy predicates are the resolver's, not a second `busy || online`.
  assert.doesNotMatch(
    stripComments(moduleSource("roster.ts")),
    /e\.state === "busy" \|\| e\.state === "online"/,
  );
  assert.doesNotMatch(
    stripComments(WORKSPACE),
    /m\.state === "busy" \|\| m\.state === "online"/,
  );
  // The unread claim is the resolver's, not an inline `> 0`.
  assert.doesNotMatch(
    stripComments(moduleSource("inbox.ts")),
    /item\.unread !== null && item\.unread > 0/,
  );
});

test("the existing fallbacks are retained", () => {
  const hook = WORKSPACE;
  // The thread roster still fills gaps the bot profile read left.
  assert.match(hook, /roster\.forEach\(\(r\) => \{/);
  assert.match(hook, /if \(a && !map\[r\.name\]\) map\[r\.name\] = a;/);
  // A failed avatar read still falls back to initials, never a placeholder.
  assert.match(hook, /return \{\};/);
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
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/;

/**
 * Every banned construct in `source`, by label.
 *
 * Suppressions only take effect inside comments, so that probe reads the RAW
 * source; the class-name and cast checks read the comment-stripped body
 * because a comment may legitimately name the thing it forbids.
 */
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

const NEW_OR_MODIFIED = [
  "identity.ts",
  "roster.ts",
  "inbox.ts",
  "Avatar.tsx",
  "MemberRow.tsx",
  "MembersPanel.tsx",
  "ConversationList.tsx",
  "RoomHeader.tsx",
  "useMessagesWorkspace.ts",
].map((name) => [name, moduleSource(name)]);

test("the new modules use semantic tokens and no suppressed or unsafe construct", () => {
  for (const [label, source] of NEW_OR_MODIFIED) {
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
