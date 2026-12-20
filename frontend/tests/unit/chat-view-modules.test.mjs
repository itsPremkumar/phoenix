// chat-view-modules.test.mjs - Phase 1 of the ChatView decomposition.
//
// ChatView was one ~5k-line component. Phase 1 moves the workspace section
// switch, the composer footer, the right-hand inspector column, the workspace
// nav header and the local-history archive helpers into focused modules under
// components/chat/, leaving ChatView as the state owner and composition shell.
//
// This suite pins the split from both sides: every module exports what it
// owns, ChatView no longer defines the moved code, ChatView imports and
// renders the pieces, and the shell's default export and prop shape survive.
// It also runs the house forbidden-construct scan over every module and over
// the blocks this split added to ChatView. ChatView's pre-existing debt
// outside those blocks predates the split and is not part of this change.
//
// node --test tests/unit/chat-view-modules.test.mjs
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

const CHAT_VIEW = read("../../src/components/ChatView.tsx");

/** [file, exact declaration prefixes it must export] */
const MODULES = [
  [
    "WorkspaceSections.tsx",
    [
      "export function WorkspaceSections(",
      "export function RegistrySection(",
      "export function SectionFallback(",
    ],
  ],
  ["ComposerFooter.tsx", ["export function ComposerFooter("]],
  ["ChatInspectorColumn.tsx", ["export function ChatInspectorColumn("]],
  ["WorkspaceNavHeader.tsx", ["export function WorkspaceNavHeader("]],
  [
    "history-archive.ts",
    [
      "export async function hideConfirmedEmptyDrafts(",
      "export function startHistoryArchive(",
    ],
  ],
];

const moduleSource = (name) =>
  read(`../../src/components/chat/${name}`);

/** The text of the import statement that pulls from `specifier`. */
function importStatement(source, specifier) {
  const index = source.indexOf(`from "${specifier}"`);
  if (index < 0) return null;
  const start = source.lastIndexOf("import", index);
  return source.slice(start, index);
}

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

/* -- 1. every module exists and exports what it owns ---------------------- */

test("each extracted module exists and exports the surface it owns", () => {
  for (const [file, declarations] of MODULES) {
    assert.ok(
      existsSync(new URL(`../../src/components/chat/${file}`, import.meta.url)),
      `${file} must exist`,
    );
    const source = moduleSource(file);
    for (const declaration of declarations) {
      assert.ok(
        source.includes(declaration),
        `${file} must declare ${JSON.stringify(declaration)}`,
      );
    }
  }
});

/* -- 2. ChatView no longer defines the moved code ------------------------- */

// Exact declaration prefixes, so a rename or a copy drifting back into the
// shell fails here rather than silently re-creating the monolith.
const MOVED_OUT = [
  "function looksLikeUnsentDraft(",
  "function threadLabel(",
  "async function hideConfirmedEmptyDrafts(",
  "async function archiveServerHistory(",
  "function startHistoryArchive(",
  "const SECTION_COMPONENTS",
  "function RegistrySection(",
  "function SectionFallback(",
  "const COMPANY_PANELS",
  "function isCompanyPanel(",
];

test("ChatView no longer defines the moved code", () => {
  for (const declaration of MOVED_OUT) {
    assert.ok(
      !CHAT_VIEW.includes(declaration),
      `ChatView must not still declare ${JSON.stringify(declaration)}`,
    );
  }
  // The moved JSX no longer lives in the shell either.
  assert.ok(!CHAT_VIEW.includes("<ChatInspector\n"), "ChatView must not render ChatInspector directly");
  assert.ok(!CHAT_VIEW.includes("<footer"), "ChatView must not inline the composer footer");
  assert.ok(!CHAT_VIEW.includes("<header"), "ChatView must not inline the workspace nav header");
});

/* -- 3. ChatView imports and renders the pieces --------------------------- */

test("ChatView imports the modules and renders their components", () => {
  const expectedImports = [
    ["@/components/chat/WorkspaceSections", ["WorkspaceSections", "RegistrySection", "SectionFallback"]],
    ["@/components/chat/ComposerFooter", ["ComposerFooter"]],
    ["@/components/chat/ChatInspectorColumn", ["ChatInspectorColumn"]],
    ["@/components/chat/WorkspaceNavHeader", ["WorkspaceNavHeader"]],
    ["@/components/chat/history-archive", ["hideConfirmedEmptyDrafts", "startHistoryArchive"]],
  ];
  for (const [specifier, names] of expectedImports) {
    const statement = importStatement(CHAT_VIEW, specifier);
    assert.ok(statement, `ChatView must import from ${specifier}`);
    for (const name of names) {
      assert.match(
        statement,
        new RegExp(`\\b${name}\\b`),
        `ChatView must import ${name} from ${specifier}`,
      );
    }
  }
  // `isCompanyPanel` is read by the URL resolver, which lives in its own
  // module now; the same import is pinned at its new path.
  const panelImport = importStatement(
    moduleSource("use-navigation-wiring.ts"),
    "@/components/chat/WorkspaceSections",
  );
  assert.ok(panelImport, "the navigation wiring must import from WorkspaceSections");
  assert.match(
    panelImport,
    /\bisCompanyPanel\b/,
    "the navigation wiring must import isCompanyPanel from WorkspaceSections",
  );
  for (const element of [
    "WorkspaceSections",
    "ComposerFooter",
    "ChatInspectorColumn",
    "WorkspaceNavHeader",
  ]) {
    assert.match(
      CHAT_VIEW,
      new RegExp(`<${element}\\b`),
      `ChatView must render <${element}>`,
    );
  }
  assert.match(CHAT_VIEW, /\bhideConfirmedEmptyDrafts\(/, "ChatView must call the history filter");
  assert.match(CHAT_VIEW, /\bstartHistoryArchive\(/, "ChatView must call the background archiver");
});

test("no module imports the shell back", () => {
  for (const [file] of MODULES) {
    const source = moduleSource(file);
    assert.doesNotMatch(
      source,
      /from\s+"(?:\.\.\/ChatView|@\/components\/ChatView)"/,
      `${file} must not import ChatView back`,
    );
  }
});

test("the moved on-demand surfaces stay lazy", () => {
  // A move must not turn a code-split point into a first-paint import: the
  // workspace sheet and the bots/agents surfaces only mount on demand.
  const inspectorColumn = moduleSource("ChatInspectorColumn.tsx");
  assert.match(
    inspectorColumn,
    /const WorkspaceSheet = dynamic\(\s*\(\) => import\("@\/components\/WorkspaceSheet"\)/,
    "WorkspaceSheet must stay a dynamic import in the inspector column",
  );
  assert.doesNotMatch(
    inspectorColumn,
    /import \{ WorkspaceSheet \} from/,
    "WorkspaceSheet must not be statically imported",
  );
  const workspace = moduleSource("WorkspaceSections.tsx");
  for (const name of ["BotGallery", "AgentsWorkspace"]) {
    assert.match(
      workspace,
      new RegExp(`const ${name} = dynamic\\(`),
      `${name} must stay a dynamic import in the workspace switch`,
    );
  }
});

/* -- 4. the default export and its prop shape remain ---------------------- */

test("ChatView keeps its default export and prop shape", () => {
  assert.match(
    CHAT_VIEW,
    /export default function ChatView\(\{[\s\S]*?\}: \{[\s\S]*?\} = \{\}\) \{/,
    "ChatView must keep the default export with an optional props object",
  );
  const signature = CHAT_VIEW.slice(
    CHAT_VIEW.indexOf("export default function ChatView("),
    CHAT_VIEW.indexOf("} = {}) {", CHAT_VIEW.indexOf("export default function ChatView(")),
  );
  for (const prop of [
    "initialView?: WorkspaceView;",
    "initialRunId?: string | null;",
    "initialThreadId?: string | null;",
  ]) {
    assert.ok(signature.includes(prop), `ChatView props must keep ${prop}`);
  }
});

/* -- 5. no forbidden construct in the new code ---------------------------- */

/** The blocks this split added to ChatView (imports + call sites). */
function addedChatViewBlocks(source) {
  const blocks = [];
  const importsStart = source.indexOf("import { ChatInspectorColumn }");
  const importsEnd = source.indexOf('from "@/components/chat/history-archive"');
  assert.ok(importsStart >= 0 && importsEnd > importsStart, "new imports must exist");
  blocks.push(["ChatView imports", source.slice(importsStart, importsEnd)]);
  for (const tag of ["ComposerFooter", "ChatInspectorColumn", "WorkspaceNavHeader"]) {
    const start = source.indexOf(`<${tag}`);
    assert.ok(start >= 0, `<${tag}> must exist`);
    const end = source.indexOf("/>", start);
    blocks.push([`<${tag}>`, source.slice(start, end + 2)]);
  }
  const workspace = source.indexOf("<WorkspaceSections");
  assert.ok(workspace >= 0, "<WorkspaceSections> must exist");
  blocks.push(["<WorkspaceSections>", source.slice(workspace, source.indexOf(">", workspace) + 1)]);
  return blocks;
}

test("no forbidden construct in the new modules or the added ChatView blocks", () => {
  const scanned = [
    ...MODULES.map(([file]) => [`chat/${file}`, moduleSource(file)]),
    ...addedChatViewBlocks(CHAT_VIEW).map(([label, block]) => [
      `ChatView.tsx ${label}`,
      block,
    ]),
  ];
  for (const [label, source] of scanned) {
    assert.deepEqual(forbiddenFindings(source), [], `${label} carries a forbidden construct`);
  }
});
