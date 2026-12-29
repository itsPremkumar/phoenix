// app-shell-rail.test.mjs - Phase 2B: the grouped app rail and command palette.
//
// The grouped shell is default-on behind the `ui.shell_v2` server preference
// (an explicit `enabled: false` or a failed read keeps the classic UI). The
// rail metadata is the single
// registry in workspace-view.ts: this suite executes that module and pins the
// locked grouping from the design plan id-for-id. The components have no page
// of their own to drive yet, so their contracts are pinned as source facts:
// the ARIA wiring, the keyboard paths, and the house rules (semantic tokens
// only, no suppressed checks, no non-null assertions).
//
// node --test tests/unit/app-shell-rail.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const VIEW_SRC = read("../../src/lib/workspace-view.ts");
const APP_RAIL_SRC = read("../../src/components/shell/AppRail.tsx");
const COMMAND_PALETTE_SRC = read("../../src/components/shell/CommandPalette.tsx");
const COMMAND_PALETTE_HOST_SRC = read("../../src/components/shell/CommandPaletteHost.tsx");
const A11Y_SRC = read("../../src/lib/a11y.ts");
const SHELL_INDEX_SRC = read("../../src/components/shell/index.ts");
const CHAT_SRC = [
  read("../../src/components/ChatView.tsx"),
  read("../../src/components/chat/WorkspaceNavHeader.tsx"),
].join("\n");

function loadWorkspaceView() {
  const source = ts.transpileModule(VIEW_SRC, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", "module", "require", source)(exports, { exports }, () => ({}));
  return exports;
}

// The authoritative grouping from the design plan's "Locked grouping" table.
// Embedded on purpose: if the registry and the plan disagree, this fails even
// when every derived list agrees with itself.
const LOCKED_GROUPS = {
  home: ["overview"],
  agents: ["chat", "bots", "agents", "subagents", "workforce"],
  work: [
    "projects", "kanban", "workflows", "runs", "run-inspector", "files",
    "scheduled", "warroom", "deliberation",
  ],
  collaborate: ["messages", "team", "peers", "external-alpha", "channels"],
  knowledge: ["memory", "skills", "forge"],
  company: ["company", "apex"],
  platform: [
    "dashboard", "vitals", "system", "integration", "supervisor", "protocols",
    "intelligence", "execution-modes", "harness-lab", "proactive", "utilities",
    "runtime-config", "completion", "mods", "sentinel", "effects", "reliability",
  ],
  settings: ["settings"],
};

const RAIL_GROUP_LABELS = [
  { id: "home", label: "Home" },
  { id: "agents", label: "Agents" },
  { id: "work", label: "Work" },
  { id: "collaborate", label: "Collaborate" },
  { id: "knowledge", label: "Knowledge" },
  { id: "company", label: "Company" },
  { id: "platform", label: "Platform" },
  { id: "settings", label: "Settings" },
];

/**
 * Blank out comments before class-name and banned-construct scanning.
 *
 * A comment explaining a rule legitimately names the thing it forbids, and a
 * sweep that read comments would fail on its own documentation.
 */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)\s[])/;

test("every registry entry carries a valid rail group and a unique seat inside it", () => {
  const view = loadWorkspaceView();
  const known = new Set(view.RAIL_GROUPS.map((group) => group.id));
  const seats = new Set();
  for (const entry of view.VIEW_REGISTRY) {
    assert.ok(known.has(entry.group), `${entry.id} has unknown rail group "${entry.group}"`);
    assert.equal(typeof entry.railOrder, "number", `${entry.id} has no railOrder`);
    assert.ok(
      Number.isInteger(entry.railOrder) && entry.railOrder >= 0,
      `${entry.id} railOrder must be a non-negative integer`,
    );
    const seat = `${entry.group}:${entry.railOrder}`;
    assert.ok(!seats.has(seat), `rail seat ${seat} is claimed twice`);
    seats.add(seat);
  }
  for (const group of known) {
    assert.ok(
      view.VIEW_REGISTRY.some((entry) => entry.group === group),
      `rail group "${group}" has no views`,
    );
  }
});

test("the locked grouping matches the design table id-for-id", () => {
  const view = loadWorkspaceView();
  const actual = Object.fromEntries(
    view.railGroups().map((group) => [group.id, [...group.views]]),
  );
  assert.deepEqual(actual, LOCKED_GROUPS);
  const flat = Object.values(actual).flat();
  assert.equal(flat.length, 43, "all 43 views must be assigned");
  assert.equal(new Set(flat).size, 43, "a view must not appear in two rail groups");
});

test("RAIL_GROUPS declares the eight rail groups in order", () => {
  const view = loadWorkspaceView();
  assert.deepEqual(view.RAIL_GROUPS, RAIL_GROUP_LABELS);
});

test("AppRail is a flat grouped list, keyboard-aware, every view visible", () => {
  // Flat beats popover: with all 43 views on screen in one scrollable column
  // there is no menu to open, hunt through, or lose under a clip boundary.
  assert.match(APP_RAIL_SRC, /aria-label="Workspace"/);
  assert.match(APP_RAIL_SRC, /data-rail-item=/);
  assert.match(APP_RAIL_SRC, /aria-current=/);
  assert.match(APP_RAIL_SRC, /"ArrowDown"/);
  assert.match(APP_RAIL_SRC, /"ArrowUp"/);
  assert.match(APP_RAIL_SRC, /aria-describedby=/);
  assert.match(APP_RAIL_SRC, /badge\?/, "measured counts ride on their rows");
  assert.match(APP_RAIL_SRC, /footer/, "the vitals footer slot exists");
  assert.doesNotMatch(APP_RAIL_SRC, /role="menu"/, "a flat list is not a menu");
  assert.doesNotMatch(APP_RAIL_SRC, /\btitle=/, "tooltips must never be a native title");
});

test("the rail list scrolls inside its column and pins the footer", () => {
  assert.match(APP_RAIL_SRC, /overflow-y-auto/);
  assert.match(APP_RAIL_SRC, /mt-auto/);
  assert.doesNotMatch(APP_RAIL_SRC, /createPortal/, "the flat list never escapes its column");
});

test("CommandPalette is a searchable listbox dialog with full key handling", () => {
  assert.match(COMMAND_PALETTE_SRC, /<dialog/);
  assert.match(COMMAND_PALETTE_SRC, /aria-modal/);
  assert.match(COMMAND_PALETTE_SRC, /Search views/);
  assert.match(COMMAND_PALETTE_SRC, /role="listbox"/);
  assert.match(COMMAND_PALETTE_SRC, /role="option"/);
  assert.match(COMMAND_PALETTE_SRC, /metaKey/);
  assert.match(COMMAND_PALETTE_SRC, /ctrlKey/);
  assert.match(COMMAND_PALETTE_SRC, /"k"/);
  for (const key of ["ArrowDown", "ArrowUp", "Enter", "Escape"]) {
    assert.match(COMMAND_PALETTE_SRC, new RegExp(`"${key}"`), `CommandPalette must handle ${key}`);
  }
});

test("CommandPaletteHost registers the exact chord and spares editable targets", () => {
  assert.match(COMMAND_PALETTE_HOST_SRC, /window\.addEventListener\("keydown"/);
  assert.match(COMMAND_PALETTE_HOST_SRC, /window\.removeEventListener\("keydown"/);
  assert.match(COMMAND_PALETTE_HOST_SRC, /metaKey/);
  assert.match(COMMAND_PALETTE_HOST_SRC, /ctrlKey/);
  assert.match(COMMAND_PALETTE_HOST_SRC, /isEditableTarget\(event\.target\)/);
  const editableTargetStart = A11Y_SRC.indexOf("export function isEditableTarget");
  assert.notEqual(editableTargetStart, -1, "the shared editable-target owner must exist");
  const editableTarget = A11Y_SRC.slice(editableTargetStart);
  for (const tag of ["INPUT", "TEXTAREA", "SELECT"]) {
    assert.match(editableTarget, new RegExp(`target\\.tagName === "${tag}"`));
  }
  assert.match(editableTarget, /target\.isContentEditable/);
  assert.match(COMMAND_PALETTE_HOST_SRC, /preventDefault/);
});

test("ChatView defaults the grouped shell on and keeps the classic fallback", () => {
  assert.match(CHAT_SRC, /ui\.shell_v2/);
  assert.match(CHAT_SRC, /readServerPreference/);
  // Default-on: an unset preference turns the rail on; only an explicit
  // `enabled: false` (or a failed read) keeps the classic shell.
  assert.match(CHAT_SRC, /result\.value\?\.enabled !== false/);
  assert.match(CHAT_SRC, /<NavTabs\b/);
  assert.match(CHAT_SRC, /<AppRail\b/);
  assert.match(CHAT_SRC, /<CommandPaletteHost\b/);
  assert.match(CHAT_SRC, /shellV2 && \(\s*<AppRail/);
  assert.match(CHAT_SRC, /shellV2 && <CommandPaletteHost/);
  assert.match(CHAT_SRC, /railMode=\{shellV2\}/, "the rail replaces the header's tab/vitals rows");
  // The rail can be collapsed and expanded, and the choice is a server
  // preference that survives a reload (rolled back if the write fails).
  assert.match(APP_RAIL_SRC, /onToggleCollapse/, "the rail renders a collapse control");
  assert.match(APP_RAIL_SRC, /aria-expanded=\{!collapsed\}/);
  assert.match(CHAT_SRC, /readServerPreference<\{ collapsed\?: boolean \}>\("ui\.app_rail"\)/);
  assert.match(CHAT_SRC, /writeServerPreference\("ui\.app_rail", \{ collapsed: next \}\)/);
  assert.match(CHAT_SRC, /collapsed=\{railCollapsed\}/);
  assert.match(CHAT_SRC, /if \(railMode\) return null;/, "rail mode renders no header row at all — no Free/Settings at the page top");
  assert.match(CHAT_SRC, /<WorkspaceVitals compact/, "compact vitals ride in the rail footer");
});

test("the shell barrel exports the rail and the palette", () => {
  for (const name of ["AppRail", "CommandPalette", "CommandPaletteHost"]) {
    assert.match(SHELL_INDEX_SRC, new RegExp(`\\b${name}\\b`), `index.ts must export ${name}`);
  }
});

test("the new shell files use semantic tokens and no suppressed checks", () => {
  const files = [
    ["shell/AppRail.tsx", APP_RAIL_SRC],
    ["shell/CommandPalette.tsx", COMMAND_PALETTE_SRC],
    ["shell/CommandPaletteHost.tsx", COMMAND_PALETTE_HOST_SRC],
    ["shell/index.ts", SHELL_INDEX_SRC],
    ["lib/workspace-view.ts", VIEW_SRC],
  ];
  for (const [file, source] of files) {
    const body = stripComments(source);
    assert.doesNotMatch(body, RAW_PALETTE, `${file}: no raw palette class`);
    assert.doesNotMatch(body, /text-\[10px\]/, `${file}: no 10px type`);
    assert.doesNotMatch(body, /window\.confirm/, `${file}: no window.confirm`);
    assert.doesNotMatch(body, /@ts-ignore|@ts-expect-error|eslint-disable/, `${file}: no suppressed check`);
    assert.doesNotMatch(body, /\bas\s+any\b|\bas\s+unknown\s+as\b/, `${file}: no any cast`);
    assert.doesNotMatch(body, NON_NULL_ASSERTION, `${file}: no non-null assertion`);
  }
});

test("the ChatView gate lines add no forbidden construct", () => {
  // ChatView's classic body carries pre-existing debt that predates this batch
  // and is explicitly out of scope (the brief allows a gate-only edit), so the
  // sweep is scoped to the lines this batch adds.
  const gateLines = CHAT_SRC.split("\n").filter((line) =>
    /shellV2|ui\.shell_v2|AppRail|CommandPaletteHost/.test(line),
  );
  assert.ok(gateLines.length >= 3, "expected the gate's state, import and render lines");
  for (const line of gateLines) {
    assert.doesNotMatch(line, RAW_PALETTE, `gate line uses raw palette: ${line.trim()}`);
    assert.doesNotMatch(line, /text-\[10px\]/, `gate line uses 10px type: ${line.trim()}`);
    assert.doesNotMatch(line, /window\.confirm/, `gate line uses window.confirm: ${line.trim()}`);
    assert.doesNotMatch(line, /@ts-ignore|@ts-expect-error|eslint-disable/, `gate line suppresses a check: ${line.trim()}`);
    assert.doesNotMatch(line, /\bas\s+any\b|\bas\s+unknown\s+as\b/, `gate line casts to any: ${line.trim()}`);
    assert.doesNotMatch(line, NON_NULL_ASSERTION, `gate line uses a non-null assertion: ${line.trim()}`);
  }
});
