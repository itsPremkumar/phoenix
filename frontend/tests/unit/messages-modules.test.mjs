// messages-modules.test.mjs - M0/M0b of the Messages workspace redesign.
//
// The Messages section was one monolith: a 5k-line component file that also
// carried its own shared vocabulary. It is now a shell plus the panel modules
// under components/messages/, and this suite pins the split from both sides:
// the shell no longer defines what moved, the modules export what they own,
// the workspace imports and renders the pieces, and no module imports the shell
// back. It also re-runs the house forbidden-construct scan over every file the
// split touched.
//
// node --test tests/unit/messages-modules.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

const SECTION = read("../../src/components/sections/MessagesSection.tsx");
const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";
const SHARED = moduleSource("shared.tsx");
const TYPES = moduleSource("types.ts");
// The workspace as one text: what the shell used to be, now spread over its
// modules. A pin that used to read the section reads this instead.
const WORKSPACE = [SECTION, ...MODULES.map(([, source]) => source)].join("\n");

const TOUCHED = [
  ["sections/MessagesSection.tsx", SECTION],
  ...MODULES,
];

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

/** Every name imported from `moduleName` anywhere in `source`. */
function importedNames(source, moduleName) {
  const pattern = new RegExp(
    `import\\s+(?:type\\s+)?\\{([^}]*)\\}\\s*from\\s*"(?:@\\/components\\/messages\\/|\\.\\/)${moduleName}"`,
    "g",
  );
  const names = [];
  for (const match of source.matchAll(pattern)) {
    for (const part of match[1].split(",")) names.push(part.trim());
  }
  return names;
}

/* -- the shell no longer owns the extracted definitions -------------------- */

// Exact declaration prefixes, so a rename or a copy drifting back into the
// shell fails here rather than silently re-creating the monolith.
const MOVED_OUT = [
  "function BubbleAction(",
  "function initials(",
  "type Filter =",
  "type GroupsTab =",
  "type Selection =",
  "interface Conv {",
  "function Avatar(",
  "function presenceDotClass(",
  "function busySummary(",
  "function linkToChatMsg(",
  "function linkCounterparty(",
  "function MemberRow(",
  "function SubgroupList(",
  "function DetailsPane(",
];

test("the shell no longer defines what moved out", () => {
  for (const declaration of MOVED_OUT) {
    assert.ok(
      !SECTION.includes(declaration),
      `"${declaration}" must live in components/messages/, not MessagesSection.tsx`,
    );
  }
});

/* -- every module exports the piece it owns -------------------------------- */

test("the shared module exports the UI and text vocabulary", () => {
  assert.match(SHARED, /export function BubbleAction\(/);
  assert.match(SHARED, /export function initials\(/);
});

test("the types module exports the workspace vocabulary", () => {
  for (const name of ["Filter", "GroupsTab", "Selection", "Conv"]) {
    assert.match(
      TYPES,
      new RegExp(`export (?:type|interface) ${name}\\b`),
      `${name} must be exported from components/messages/types.ts`,
    );
  }
});

/* -- the workspace imports and renders them ------------------------------- */

test("the workspace imports the extracted pieces", () => {
  // The shell is the composer now; the pieces are consumed by the modules that
  // render them. What matters is that each moved piece has a real importer.
  const sharedImport = importedNames(WORKSPACE, "shared").join(" ");
  for (const name of ["BubbleAction", "initials"]) {
    assert.match(
      sharedImport,
      new RegExp(`\\b${name}\\b`),
      `${name} must be imported from @/components/messages/shared`,
    );
  }
  const typeImport = importedNames(WORKSPACE, "types").join(" ");
  for (const name of ["Conv", "Filter", "GroupsTab", "Selection"]) {
    assert.match(
      typeImport,
      new RegExp(`\\b${name}\\b`),
      `${name} must be imported from @/components/messages/types`,
    );
  }
});

test("the workspace still renders the extracted pieces", () => {
  // Imported-but-unused would keep the retention scan green while the control
  // vanished from the screen, so the call sites are pinned too.
  assert.match(WORKSPACE, /<BubbleAction\b/);
  assert.match(WORKSPACE, /initials\(row\.title\)/);
});

test("the extracted modules never import the shell back", () => {
  // A panel that imports the section it is rendered by is a cycle.
  for (const [label, source] of MODULES) {
    assert.doesNotMatch(
      source,
      /from\s+"@\/components\/sections\/MessagesSection"/,
      `${label} must not import the shell`,
    );
  }
});

/* -- the public surface and house rules ----------------------------------- */

test("the public export MessagesSection remains", () => {
  assert.match(SECTION, /export function MessagesSection\(props: \{/);
});

test("the split adds no suppressed or unsafe construct", () => {
  for (const [label, source] of TOUCHED) {
    assert.deepEqual(forbiddenFindings(source), [], label);
  }
});

test("the forbidden-construct scan detects each construct it forbids", () => {
  // Proves the scan bites instead of matching nothing.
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
