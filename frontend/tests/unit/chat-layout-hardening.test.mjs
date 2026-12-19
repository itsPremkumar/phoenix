// chat-layout-hardening.test.mjs - Task C6: responsive, accessibility and motion.
//
// This is the hardening pass over the chat page C2/C3/C5 assembled. The
// contract is pinned three ways, because each claim needs a different kind of
// evidence:
//
//   - the responsive matrix is a PURE FUNCTION, so all four layouts are driven
//     at their exact boundaries (1440 / 1024 / 768 / 390) instead of being
//     inferred from class strings;
//   - the tab wiring is RENDERED through react-dom/server, so role/aria/
//     tabindex are read off the real markup rather than a copy;
//   - what cannot run without a browser (focus return, breakpoint classes,
//     motion gating, coarse-pointer sizing, retention) is pinned as a SOURCE
//     CONTRACT with the reason it is load-bearing.
//
// node --test tests/unit/chat-layout-hardening.test.mjs - no server, no browser.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const INSPECTOR = "../../src/components/chat/ChatInspector.tsx";
const HEADER = "../../src/components/chat/ChatHeader.tsx";
const ROSTER = "../../src/components/chat/ChatRoster.tsx";
const SIDEBAR = "../../src/components/ThreadSidebar.tsx";
const COMPOSER = "../../src/components/Composer.tsx";
const MODES = "../../src/components/chat/composer/ComposerModes.tsx";
const CHAT = "../../src/components/ChatView.tsx";
const COMPOSER_FOOTER = "../../src/components/chat/ComposerFooter.tsx";
const INSPECTOR_COLUMN = "../../src/components/chat/ChatInspectorColumn.tsx";
const SHEET = "../../src/components/primitives/overlays/Sheet.tsx";
const A11Y = "../../src/lib/a11y.ts";
const TOP_BAR = "../../src/components/chat-shell/WorkspaceTopBar.tsx";
const PALETTE_HOST = "../../src/components/shell/CommandPaletteHost.tsx";

/** Comments quote the anti-patterns they explain; scan only real code. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// ---------------------------------------------------------------------------
// 1. The responsive matrix: four layouts, each driven at its breakpoint
// ---------------------------------------------------------------------------

test("the chat layout matrix names every breakpoint the spec declares", async () => {
  const { chatLayoutForWidth } = await loadInspector();

  // The screenshot matrix widths, plus the exact boundary on both sides of
  // every breakpoint. Off-by-one here would put the wrong surface on screen.
  const cases = [
    [1440, "four-column"],
    [1280, "four-column"],
    [1279, "inspector-drawer"],
    [1024, "inspector-drawer"],
    [1023, "roster-sheet"],
    [768, "roster-sheet"],
    [767, "single-column"],
    [390, "single-column"],
  ];
  for (const [width, expected] of cases) {
    assert.equal(chatLayoutForWidth(width), expected, `${width}px must be the ${expected} layout`);
  }

  // The matrix is only honest if the shell's real gates agree with it.
  const inspector = stripComments(read(INSPECTOR));
  assert.match(
    inspector,
    /\(min-width: 1280px\)/,
    "the inspector column must start exactly where the matrix says four columns",
  );

  const sidebar = stripComments(read(SIDEBAR));
  assert.match(
    sidebar,
    /\(max-width: 1023px\)/,
    "the roster must fold below the 1024 drawer breakpoint, not at an unrelated width",
  );
  assert.match(sidebar, /max-lg:absolute/, "below 1024 the roster is an overlay sheet");
  assert.match(sidebar, /max-lg:block/, "the sheet's dismissal backdrop shares the same breakpoint");
  assert.match(
    sidebar,
    /max-md:fixed/,
    "below 768 the roster rail becomes the bottom navigation",
  );
  assert.match(
    stripComments(read(COMPOSER_FOOTER)),
    /max-md:pb-\[calc\(4rem\+env\(safe-area-inset-bottom\)\)\]/,
    "the composer must clear the bottom navigation",
  );
});

// ---------------------------------------------------------------------------
// 2. Tab ARIA wiring, read off the rendered inspector
// ---------------------------------------------------------------------------

test("the inspector tabs are a real tablist with one selected tabpanel", async () => {
  const { ChatInspector } = await loadInspector();
  const markup = renderInspector(ChatInspector, "files");

  assert.match(markup, /role="tablist"/, "the tab row must declare the tablist role");
  assert.match(markup, /aria-label="Chat inspector"/, "the tablist must be named");

  const tab = (id) => {
    const match = markup.match(new RegExp(`<button[^>]*id="chat-inspector-tab-${id}"[^>]*>`));
    assert.ok(match, `the ${id} tab must render`);
    return match[0];
  };

  // The selected tab is the one in the tab order and the one that controls
  // the rendered panel.
  const selected = tab("files");
  assert.match(selected, /role="tab"/);
  assert.match(selected, /aria-selected="true"/);
  assert.match(selected, /aria-controls="chat-inspector-panel-files"/);
  assert.match(selected, /tabindex="0"/);

  // Every other tab is still a tab, but out of the tab order and controlling
  // nothing - only the active panel is rendered, and a dangling aria-controls
  // would point AT a panel that does not exist.
  const unselected = tab("tasks");
  assert.match(unselected, /aria-selected="false"/);
  assert.match(unselected, /tabindex="-1"/);
  assert.doesNotMatch(unselected, /aria-controls/);

  // The panel is labelled by its own tab.
  const panel = markup.match(/<div[^>]*id="chat-inspector-panel-files"[^>]*>/);
  assert.ok(panel, "the active panel must render");
  assert.match(panel[0], /role="tabpanel"/);
  assert.match(panel[0], /aria-labelledby="chat-inspector-tab-files"/);
  assert.doesNotMatch(markup, /id="chat-inspector-panel-tasks"/, "inactive panels are not rendered");
});

// ---------------------------------------------------------------------------
// 3. Roving focus: arrows move with wrap, Home/End jump
// ---------------------------------------------------------------------------

test("arrow keys, Home and End move the tab selection with wrap", async () => {
  const { nextInspectorTabIndex } = await loadInspector();

  assert.equal(nextInspectorTabIndex(0, "ArrowRight", 5), 1);
  assert.equal(nextInspectorTabIndex(4, "ArrowRight", 5), 0, "ArrowRight wraps to the first tab");
  assert.equal(nextInspectorTabIndex(0, "ArrowLeft", 5), 4, "ArrowLeft wraps to the last tab");
  assert.equal(nextInspectorTabIndex(2, "Home", 5), 0);
  assert.equal(nextInspectorTabIndex(2, "End", 5), 4);
  assert.equal(nextInspectorTabIndex(2, "Enter", 5), null, "activation keys are the button's own");
  assert.equal(nextInspectorTabIndex(2, "Tab", 5), null, "Tab must leave the tablist");
  assert.equal(nextInspectorTabIndex(0, "ArrowRight", 0), null, "no tabs means no target");

  // The pure reducer is worthless if the tablist never calls it or never moves
  // focus: a roving tabindex without focus movement is just a hidden tab.
  const inspector = stripComments(read(INSPECTOR));
  assert.match(inspector, /nextInspectorTabIndex\(/, "the tablist must use the tested reducer");
  assert.match(inspector, /\.focus\(\)/, "the moved-to tab must receive focus");
  assert.match(inspector, /event\.preventDefault\(\)/, "arrow keys must not also scroll the panel");
});

// ---------------------------------------------------------------------------
// 4. Focus: nothing traps focus behind a closed surface; the sheet returns it
// ---------------------------------------------------------------------------

test("the closed inspector mounts no focus trap and the sheet returns focus", () => {
  const inspector = stripComments(read(INSPECTOR));
  const closed = inspector.indexOf("if (!open) return null;");
  const sheet = inspector.indexOf("<Sheet");
  assert.notEqual(closed, -1, "a closed inspector must short-circuit");
  assert.ok(
    closed < sheet,
    "the closed inspector must return before the sheet mounts its focus trap",
  );

  // The Sheet is the shared owner of trap, Escape and restore; this pins that
  // the inspector really uses it rather than a second hand-rolled overlay.
  const sheetSource = stripComments(read(SHEET));
  assert.match(sheetSource, /useFocusTrap\(/, "the sheet owns the focus trap");
  assert.match(sheetSource, /useScrollLock\(/, "the sheet owns the scroll lock");
  assert.match(
    stripComments(read(A11Y)),
    /previouslyFocused\.focus\(\)/,
    "closing the sheet must return focus to the control that opened it",
  );
});

// ---------------------------------------------------------------------------
// 4b. The first focus stop can skip the navigation layers
// ---------------------------------------------------------------------------

test("the shell's first focus stop skips to the main content", () => {
  const chat = stripComments(read(CHAT));
  const skip = chat.indexOf('className="skip-link"');
  const topBar = chat.indexOf("<WorkspaceTopBar");
  assert.notEqual(skip, -1, "the shell must render the shared skip link");
  assert.ok(skip < topBar, "the skip link must come before the top bar in focus order");
  assert.match(chat, /href="#chat-main-content"/);
  assert.match(
    chat,
    /id="chat-main-content"[\s\S]{0,120}tabIndex=\{-1\}/,
    "the skip target must be programmatically focusable",
  );
});

// ---------------------------------------------------------------------------
// 4c. The roster overlay is a focus-managed dialog
// ---------------------------------------------------------------------------

test("the roster overlay traps focus, closes on Escape and returns it", () => {
  const sidebar = stripComments(read(SIDEBAR));

  // The trap is breakpoint-aware: modal below lg, inert as a plain column.
  assert.match(
    sidebar,
    /useFocusTrap\(\s*asideRef,\s*isOpen && isOverlay,\s*closeOverlay,?\s*\)/,
    "the roster must be trapped only while it is the modal overlay",
  );
  assert.match(
    sidebar,
    /useScrollLock\(isOpen && isOverlay\)/,
    "the chat behind the backdrop must not scroll",
  );

  // Dialog semantics only at overlay widths - the same aside is a column at lg.
  assert.match(sidebar, /role=\{isOverlay \? "dialog" : undefined\}/);
  // No aria-modal claim: the backdrop and the focus trap manage interaction,
  // but the page behind is not inert to assistive technology, so the attribute
  // would promise modality the markup does not implement.
  assert.doesNotMatch(sidebar, /aria-modal/);
  assert.match(sidebar, /aria-labelledby=\{isOverlay \? "thread-sidebar-title" : undefined\}/);
  assert.match(sidebar, /id="thread-sidebar-title"/);

  // Every close path (backdrop, collapse, Escape through the trap) returns focus.
  const closePaths = sidebar.match(/onClick=\{closeOverlay\}/g) ?? [];
  assert.ok(closePaths.length >= 2, "the backdrop and the collapse control must both return focus");
  assert.match(sidebar, /ref=\{expandRef\}/, "the expand control must be reachable after close");
  assert.match(sidebar, /returnFocusRef\.current = true/);
  assert.match(
    sidebar,
    /expandRef\.current\?\.focus\(\)/,
    "focus must return to the re-rendered expand control",
  );

  // The shared hook is what makes Escape and the restore real.
  const a11y = stripComments(read(A11Y));
  assert.match(a11y, /e\.key === "Escape"/, "the trap owns Escape");
  assert.match(a11y, /escapeRef\.current\(\)/, "Escape runs the caller's close");
  assert.match(a11y, /previouslyFocused\.focus\(\)/, "the trap restores focus when it releases");
});

// ---------------------------------------------------------------------------
// 4d. Nested overlays: only the topmost traps, and the body lock is shared
// ---------------------------------------------------------------------------

test("nested overlays share one ownership stack: only the topmost traps", async () => {
  const { createOverlayOwnership } = await loadA11y();
  const stack = createOverlayOwnership();

  const sheet = stack.enter();
  assert.equal(stack.isTop(sheet), true, "the first overlay owns the keyboard");
  const palette = stack.enter();
  assert.equal(stack.isTop(sheet), false, "the sheet yields while the palette is on top");
  assert.equal(stack.isTop(palette), true, "the newest overlay owns the keyboard");
  stack.leave(palette);
  assert.equal(stack.isTop(sheet), true, "closing the top hands ownership back");
  stack.leave(sheet);
  assert.equal(stack.depth, 0, "releasing every overlay empties the stack");

  // A token released twice must not pop a different overlay.
  const first = stack.enter();
  const second = stack.enter();
  stack.leave(first);
  stack.leave(first);
  assert.equal(stack.isTop(second), true);
  assert.equal(stack.depth, 1);
});

test("the trap and the body lock are stack-aware, not per-overlay", () => {
  const a11y = stripComments(read(A11Y));
  assert.match(
    a11y,
    /if \(!trapOwnership\.isTop\(token\)\) return;/,
    "a lower overlay must not answer Tab or Escape",
  );
  assert.match(a11y, /scrollOwnership\.depth > 0/, "the lock is held until the last overlay closes");
  assert.match(a11y, /export function hasOpenOverlay/, "the shortcut guard reads the shared ownership");

  // Both global Ctrl+K listeners consult the shared guard and the top bar
  // yields to the palette host when the grouped shell mounts both.
  const topBar = stripComments(read(TOP_BAR));
  assert.match(topBar, /hasOpenOverlay\(\)/, "the top bar shortcut ignores an open overlay");
  assert.match(topBar, /searchShortcutEnabled/, "the top bar can yield the chord");
  const host = stripComments(read(PALETTE_HOST));
  assert.match(host, /hasOpenOverlay\(\)/, "the palette host ignores an open overlay");
  assert.match(
    stripComments(read(CHAT)),
    /searchShortcutEnabled=\{!shellV2\}/,
    "one shell owns Ctrl+K, never both listeners at once",
  );
});

// ---------------------------------------------------------------------------
// 5. Reduced motion: every transition is motion-safe with an opt-out
// ---------------------------------------------------------------------------

/**
 * The chat-page modules this pass hardened. Each is scanned below; a new bare
 * `transition-*` or `animate-*` in any of them fails the suite.
 */
const HARDENED = {
  "ChatInspector.tsx": read(INSPECTOR),
  "ChatHeader.tsx": read(HEADER),
  "ChatRoster.tsx": read(ROSTER),
  "ThreadSidebar.tsx": read(SIDEBAR),
  "Composer.tsx": read(COMPOSER),
  "ComposerModes.tsx": read(MODES),
};

/**
 * Motion is scanned in ChatView too: it is the shell that composes all of
 * this, so it cannot be exempt from the reduced-motion rule its children obey.
 */
const MOTION_SCANNED = { ...HARDENED, "ChatView.tsx": read(CHAT) };

test("every transition and animation in the hardened modules is motion-safe", () => {
  for (const [name, source] of Object.entries(MOTION_SCANNED)) {
    const body = stripComments(source);
    // Variant-aware: `motion-safe:transition-colors` is allowed,
    // `transition-colors` and `hover:transition-colors` are not - a hover-only
    // gate still animates for a user who asked for no motion.
    const bare = [...body.matchAll(/([a-z-]*:)?(transition-[a-z]+|animate-[a-z]+)/g)]
      .filter((match) => !["motion-safe:", "motion-reduce:"].includes(match[1] ?? ""))
      .map((match) => `${match[1] ?? ""}${match[2]}`);
    assert.deepEqual(bare, [], `${name} animates without motion-safe: ${bare.join(", ")}`);

    const usesTransition = /motion-safe:transition-/.test(body);
    const usesAnimation = /motion-safe:animate-/.test(body);
    if (usesTransition) {
      assert.match(body, /motion-reduce:transition-none/, `${name} needs a transition opt-out`);
    }
    if (usesAnimation) {
      assert.match(body, /motion-reduce:animate-none/, `${name} needs an animation opt-out`);
    }
  }
});

// ---------------------------------------------------------------------------
// 6. Coarse pointers: the 44px target rule exists on every interactive module
// ---------------------------------------------------------------------------

test("touch targets grow to 44px on coarse pointers", () => {
  for (const [name, source] of Object.entries(HARDENED)) {
    const body = stripComments(source);
    if (!/<(?:button|input|a)\b/.test(body)) continue;
    assert.match(
      body,
      /\[@media\(pointer:coarse\)\]:min-(?:h|w)-11/,
      `${name} has interactive controls but no coarse-pointer 44px rule`,
    );
  }
});

// ---------------------------------------------------------------------------
// 7. Retention: every panel and control from C2/C3/C5 is still reachable
// ---------------------------------------------------------------------------

test("every panel and control from C2, C3 and C5 is still reachable", () => {
  const chat = stripComments(read(CHAT)) + stripComments(read(COMPOSER_FOOTER)) + stripComments(read(INSPECTOR_COLUMN));
  for (const marker of [
    "<ChatHeader",
    "<ThreadSidebar",
    "<ChatInspector",
    "<Composer",
    "<SwarmPreflight",
    "<SwarmRunCard",
  ]) {
    assert.ok(chat.includes(marker), `${marker} was lost from the chat page`);
  }

  // C2: the five inspector tabs and their five panels.
  const inspector = stripComments(read(INSPECTOR));
  for (const id of ["conversation", "files", "tasks", "knowledge", "agent"]) {
    assert.match(inspector, new RegExp(`id: "${id}"`), `the ${id} inspector tab was lost`);
  }
  const block = chatInspectorBlock(read(CHAT)) + read(INSPECTOR_COLUMN);
  for (const marker of [
    "<ProjectDetailPanel",
    'id="files"',
    'id="kanban"',
    'id="memory"',
    "<WorkspaceSheet",
    'setView("agents")',
  ]) {
    assert.ok(block.includes(marker), `${marker} was lost from the inspector panels`);
  }

  // C3: the roster's search and both result lists, plus the sidebar footer.
  const roster = stripComments(read(ROSTER));
  for (const marker of ['aria-label="Search conversations"', "serverHits", "messageHits"]) {
    assert.ok(roster.includes(marker), `${marker} was lost from the roster`);
  }
  const sidebar = stripComments(read(SIDEBAR));
  for (const marker of ["/> Backup", "/> Restore", "Open Settings", "Erase local history", "packageJson.version"]) {
    assert.ok(sidebar.includes(marker), `${marker} was lost from the sidebar frame`);
  }

  // C5: the swarm preflight and the docked run card still mount in ChatView.
  assert.match(stripComments(read(COMPOSER_FOOTER)), /swarmPreflight|<SwarmPreflight/);
});

/** The `const chatInspector = ( ... );` element in ChatView. */
function chatInspectorBlock(chat) {
  const start = chat.indexOf("const chatInspector = (");
  assert.notEqual(start, -1, "ChatView must declare the inspector element");
  const end = chat.indexOf("\n  );", start);
  assert.notEqual(end, -1, "the inspector element must be terminated");
  return chat.slice(start, end);
}

// ---------------------------------------------------------------------------
// 8. No forbidden construct in any hardened module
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
    ["raw palette class", [...body.matchAll(RAW_PALETTE)].map((match) => match[0])],
    ["10px type", body.match(/text-\[10px\]/g) ?? []],
    ["window.confirm", body.match(/window\.confirm/g) ?? []],
    ["suppressed check", source.match(/@ts-ignore|@ts-expect-error|eslint-disable/g) ?? []],
    ["any cast", body.match(/\bas\s+any\b|\bas\s+unknown\s+as\b/g) ?? []],
    [
      "non-null assertion",
      [...body.matchAll(/[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/g)].map((match) => match[0]),
    ],
  ];
  return findings
    .filter(([, hits]) => hits.length > 0)
    .map(([label, hits]) => `${label}: ${hits.join(", ")}`);
}

test("no forbidden construct in the hardened modules", () => {
  const entries = [
    ...Object.entries(HARDENED).filter(([name]) => name !== "ThreadSidebar.tsx"),
    // ThreadSidebar predates this pass and still carries unrelated legacy
    // casts further down; the house rule is about what this change touches, so
    // the scan is the collapsed navigation, the backdrop and the aside frame.
    ["ThreadSidebar.tsx touched blocks", touchedSidebarBlocks(read(SIDEBAR))],
  ];
  for (const [name, source] of entries) {
    assert.deepEqual(forbiddenFindings(source), [], `${name} introduces a forbidden construct`);
  }
});

/**
 * The ThreadSidebar blocks this pass owns: the collapsed rail (now the phone
 * bottom navigation), the sheet backdrop and the aside opening tag. Sliced by
 * hand rather than by regex so a new line above them cannot silently widen the
 * scan to the legacy menu code below.
 */
function touchedSidebarBlocks(source) {
  const start = source.indexOf("if (!isOpen)");
  assert.notEqual(start, -1, "ThreadSidebar must keep its collapsed rail");
  const header = source.indexOf("{/* Top Header */}", start);
  assert.notEqual(header, -1, "the aside header must follow the rail");
  const aside = source.indexOf("<aside", header);
  const asideEnd = source.indexOf(">", aside) + 1;
  return source.slice(start, header) + source.slice(aside, asideEnd);
}

// ---------------------------------------------------------------------------
// Helpers: render the real inspector, with the real module graph
// ---------------------------------------------------------------------------

function renderInspector(ChatInspector, activeTab) {
  const React = require("react");
  const { renderToStaticMarkup } = require("react-dom/server");
  const panel = (name) => React.createElement("div", { "data-panel": name }, `${name} panel`);
  return renderToStaticMarkup(
    React.createElement(ChatInspector, {
      open: true,
      activeTab,
      onTabChange() {},
      onClose() {},
      panels: {
        conversation: panel("conversation"),
        files: panel("files"),
        tasks: panel("tasks"),
        knowledge: panel("knowledge"),
        agent: panel("agent"),
      },
    }),
  );
}

const require = createRequire(import.meta.url);

/**
 * The real lucide-react bundle is a large ESM module that takes many seconds to
 * evaluate here. The icons are decorative in these assertions, so every name
 * the loaded graph imports resolves to the same null-rendering component. A new
 * icon import fails loudly at module load instead of silently rendering
 * nothing.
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
  name === "lucide-react" ? lucideStub : pathToFileURL(require.resolve(name)).href;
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
  return import(moduleUrl(new URL(INSPECTOR, import.meta.url)));
}

async function loadA11y() {
  return import(moduleUrl(new URL(A11Y, import.meta.url)));
}
