// use-floating-menu.test.mjs — the shared popover behaviour, consolidated.
//
// Eight menus used to re-implement the same wiring by hand: measure the
// trigger, place the portalled panel with `placeFloatingPanel`, re-place on
// resize/scroll, close on an outside `mousedown`, close on Escape. The
// geometry was already shared (`workspace-menu-geometry.ts`, pinned by
// `workspace-menu-geometry.test.mjs`); the *behaviour* was copied, and copies
// drift. `useFloatingMenu` in `lib/use-floating-menu.ts` is now the one owner.
//
// The hook needs a DOM and a React renderer, neither of which this suite has,
// so the decisions it makes are factored into pure helpers and driven here
// with fake nodes: "is this target outside?", "does this key close?", "what
// natural height do we hand the geometry?". The wiring itself (which
// listeners, which options each menu passes) is pinned on source, matching
// the convention the menu suites already use for their structure claims.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

// ---------------------------------------------------------------------------
// Loading the hook module without a DOM or a renderer: React is stubbed with
// inert hooks (the helpers under test never call them) and the geometry lib
// next door is loaded for real, so the module graph is the app's own.
// ---------------------------------------------------------------------------

function loadLib(file, requireStub) {
  const source = ts.transpileModule(
    readFileSync(new URL(`../../src/lib/${file}`, import.meta.url), "utf8"),
    {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    },
  ).outputText;
  const m = {};
  new Function("exports", "require", source)(m, requireStub);
  return m;
}

const reactStub = {
  useState: (init) => [typeof init === "function" ? init() : init, () => {}],
  useRef: (init) => ({ current: init }),
  useEffect: () => {},
  useLayoutEffect: () => {},
  useCallback: (fn) => fn,
};

const geometry = loadLib("workspace-menu-geometry.ts", (d) => {
  throw new Error(`workspace-menu-geometry must have no imports, found ${d}`);
});

// The real a11y module, with React stubbed: the roving guard reuses the
// app's one definition of "the user is typing in a field", not a copy.
const a11y = loadLib("a11y.ts", (d) => {
  if (d === "react") return reactStub;
  throw new Error(`a11y must import only react here, found ${d}`);
});

const hook = loadLib("use-floating-menu.ts", (d) => {
  if (d === "react") return reactStub;
  if (d === "./workspace-menu-geometry") return geometry;
  if (d === "./a11y") return a11y;
  throw new Error(`use-floating-menu must not import ${d}`);
});

const read = (rel) => readFileSync(new URL(`../../src/${rel}`, import.meta.url), "utf8");
const hookSource = read("lib/use-floating-menu.ts");

// ---------------------------------------------------------------------------
// Outside-click: both refs take part, because a portalled panel is not a
// descendant of its trigger — checking the trigger alone would close the
// menu on the panel's own first click. In-place menus pass one root as both.
// ---------------------------------------------------------------------------

/** A stand-in DOM node: `contains` walks its fake children. */
function fakeNode(...children) {
  const node = {
    children,
    contains(target) {
      return target === node || children.some((child) => child.contains(target));
    },
  };
  return node;
}

test("a click inside the trigger or inside the portalled panel is not outside", () => {
  const triggerLeaf = fakeNode();
  const panelLeaf = fakeNode();
  const trigger = fakeNode(triggerLeaf);
  const panel = fakeNode(panelLeaf);

  assert.equal(
    hook.isOutsideFloatingMenu(triggerLeaf, trigger, panel),
    false,
    "the trigger's own click toggles, it must not dismiss",
  );
  assert.equal(
    hook.isOutsideFloatingMenu(panelLeaf, trigger, panel),
    false,
    "the panel was portalled out of the trigger's wrapper; its own clicks are inside",
  );
  assert.equal(
    hook.isOutsideFloatingMenu(trigger, trigger, panel),
    false,
    "the trigger node itself is inside",
  );
  assert.equal(
    hook.isOutsideFloatingMenu(panel, trigger, panel),
    false,
    "the panel node itself is inside",
  );
});

test("a click outside both refs dismisses; a missing ref alone does not change that", () => {
  const trigger = fakeNode(fakeNode());
  const panel = fakeNode(fakeNode());
  const elsewhere = fakeNode();

  assert.equal(hook.isOutsideFloatingMenu(elsewhere, trigger, panel), true);
  // `?.contains` semantics from the old inline checks: an unmounted ref
  // simply contributes nothing, it does not veto dismissal.
  assert.equal(hook.isOutsideFloatingMenu(elsewhere, null, panel), true);
  assert.equal(hook.isOutsideFloatingMenu(elsewhere, trigger, null), true);
  assert.equal(hook.isOutsideFloatingMenu(elsewhere, trigger, undefined), true);
  assert.equal(
    hook.isOutsideFloatingMenu(elsewhere, null, null),
    true,
    "the old checks closed when neither ref contained the target",
  );
});

test("one root passed as both refs (the in-place chat-shell menus) behaves as one boundary", () => {
  const leaf = fakeNode();
  const root = fakeNode(leaf, fakeNode());

  assert.equal(hook.isOutsideFloatingMenu(leaf, root, root), false, "inside the root is inside");
  assert.equal(
    hook.isOutsideFloatingMenu(fakeNode(), root, root),
    true,
    "outside the root is outside",
  );
});

// ---------------------------------------------------------------------------
// Escape: closes by default, but a menu may intercept the first press (the
// workspace nav clears its finder query and keeps the panel open). A
// non-Escape key must never reach the interceptor at all.
// ---------------------------------------------------------------------------

test("Escape closes when nothing intercepts it", () => {
  assert.equal(hook.decideFloatingMenuEscape("Escape"), "close");
  assert.equal(hook.decideFloatingMenuEscape("Escape", undefined), "close");
  assert.equal(
    hook.decideFloatingMenuEscape("Escape", () => false),
    "close",
    "an interceptor that declines hands the press back to close",
  );
});

test("an interceptor that handles Escape suppresses the close", () => {
  assert.equal(
    hook.decideFloatingMenuEscape("Escape", () => true),
    "intercepted",
  );
});

test("non-Escape keys are ignored and never reach the interceptor", () => {
  let calls = 0;
  const intercept = () => {
    calls += 1;
    return true;
  };
  for (const key of ["Enter", " ", "a", "ArrowDown", "Tab"]) {
    assert.equal(
      hook.decideFloatingMenuEscape(key, intercept),
      "ignore",
      `${JSON.stringify(key)} must not close or intercept`,
    );
  }
  assert.equal(calls, 0, "the interceptor (NavTabs query-clear) runs on Escape only");
});

// ---------------------------------------------------------------------------
// Natural height handed to the geometry. Most menus feed `scrollHeight`
// straight in; the APEX picker adds its borders on top, ceiled, because the
// fractional border a straight feed omitted left the cap a fraction short
// and opened the menu with a scrollbar nobody asked for.
// ---------------------------------------------------------------------------

test("without borders, the natural height is the scroll height verbatim", () => {
  const content = { scrollHeight: 420, clientHeight: 418, rectHeight: 420 };
  assert.equal(hook.floatingPanelNaturalHeight(content, false), 420);
  assert.equal(hook.floatingPanelNaturalHeight(content, undefined), 420, "borders are opt-in");
});

test("with borders, the fractional border is added and the sum ceiled", () => {
  // Tailwind's border here is fractional (0.8px a side) and the geometry
  // floors its inputs, so an under-estimate by a fraction still counts.
  const content = { scrollHeight: 300, clientHeight: 298.4, rectHeight: 300.2 };
  assert.equal(hook.floatingPanelNaturalHeight(content, true), 302);
  const flush = { scrollHeight: 300, clientHeight: 300, rectHeight: 300 };
  assert.equal(hook.floatingPanelNaturalHeight(flush, true), 300, "no border, no inflation");
});

// ---------------------------------------------------------------------------
// The wiring the hook owns, pinned on source: the old suites pinned these
// lines inside each menu; they now live in exactly one place.
// ---------------------------------------------------------------------------

test("the hook owns placement, re-placement and dismissal listeners", () => {
  assert.match(hookSource, /placeFloatingPanel\(/, "placement goes through the shared geometry");
  assert.match(
    hookSource,
    /addEventListener\("mousedown", handleClickOutside\)/,
    "outside-click dismissal",
  );
  assert.match(hookSource, /addEventListener\("keydown", handleKeyDown\)/, "Escape dismissal");
  assert.match(
    hookSource,
    /addEventListener\("resize", schedulePlacePanel, \{ passive: true \}\)/,
    "resize repositions (it does not close), coalesced to one frame and passive",
  );
  assert.match(
    hookSource,
    /addEventListener\("scroll", schedulePlacePanel, \{ passive: true, capture: true \}\)/,
    "scroll repositions in capture phase, without closing",
  );
  assert.match(
    hookSource,
    /requestAnimationFrame\(/,
    "re-placement is coalesced into one measurement per frame",
  );
  for (const listener of [
    /removeEventListener\("mousedown", handleClickOutside\)/,
    /removeEventListener\("keydown", handleKeyDown\)/,
    /removeEventListener\("resize", schedulePlacePanel\)/,
    /removeEventListener\("scroll", schedulePlacePanel, true\)/,
  ]) {
    assert.match(hookSource, listener, `cleanup must remove ${listener}`);
  }
});

test("placement (and only placement) is skipped when no panel width is given", () => {
  // The chat-shell dropdowns are in-place `absolute` panels: they share the
  // dismissal behaviour but have no portal geometry to maintain, and adding
  // resize/scroll listeners to them would be a behaviour change, not a share.
  assert.match(
    hookSource,
    /panelWidth !== undefined/,
    "the placement branch is gated on a width being supplied",
  );
  assert.match(hookSource, /const placementEnabled = options\.panelWidth !== undefined;/);
});

test("close clears the placed panel as well as the open flag", () => {
  // Every portalled menu's own `close()` was `setOpen(false); setPanel(null)`.
  // The hook's close is that pair, so a reopen never paints at the stale box.
  assert.match(hookSource, /setPanel\(null\)/);
});

// ---------------------------------------------------------------------------
// Focus: a portalled panel sits at the end of `body`, so leaving focus on the
// trigger makes everything in the menu mouse-only. Opening moves focus INTO
// the panel; arrows rove its stops; Escape hands focus back.
// ---------------------------------------------------------------------------

/** A stand-in for a focusable element that records focus() calls. */
function fakeFocusable(tabIndex = 0) {
  const node = {
    tabIndex,
    focused: 0,
    focus() {
      node.focused += 1;
    },
  };
  return node;
}

/** A stand-in panel with exactly the DOM surface the focus helpers read. */
function fakePanel({ autofocus = null, stops = [], hasTabIndex = false } = {}) {
  const attributes = new Map();
  const panel = {
    tabIndex: -1,
    focused: 0,
    attributes,
    hasAttribute(name) {
      return name === "tabindex" ? hasTabIndex : attributes.has(name);
    },
    setAttribute(name, value) {
      attributes.set(name, value);
    },
    focus() {
      panel.focused += 1;
    },
    querySelector(selector) {
      assert.equal(
        selector,
        "[data-autofocus]",
        "only the autofocus marker is queried by selector",
      );
      return autofocus;
    },
    querySelectorAll(selector) {
      assert.match(
        selector,
        /button:not\(\[disabled\]\)/,
        "the helpers ask for the focusable vocabulary",
      );
      return stops;
    },
  };
  return panel;
}

test("focus enters the panel on open, preferring data-autofocus", () => {
  const marked = fakeFocusable();
  const first = fakeFocusable();
  const panel = fakePanel({ autofocus: marked, stops: [first] });
  assert.equal(hook.focusPanelOnOpen(panel), true);
  assert.equal(marked.focused, 1, "the element marked data-autofocus wins over document order");
  assert.equal(first.focused, 0);
});

test("without an autofocus marker the first keyboard stop takes focus", () => {
  const first = fakeFocusable();
  const second = fakeFocusable();
  const panel = fakePanel({ stops: [first, second] });
  assert.equal(hook.focusPanelOnOpen(panel), true);
  assert.equal(first.focused, 1);
  assert.equal(second.focused, 0);
});

test("a stop with a negative tab index is skipped", () => {
  const skipped = fakeFocusable(-1);
  const next = fakeFocusable(0);
  hook.focusPanelOnOpen(fakePanel({ stops: [skipped, next] }));
  assert.equal(skipped.focused, 0, "tabindex=-1 is programmatic, not a Tab stop");
  assert.equal(next.focused, 1);
});

test("an empty panel is made focusable and takes focus itself", () => {
  const panel = fakePanel();
  assert.equal(hook.focusPanelOnOpen(panel), true);
  assert.equal(
    panel.attributes.get("tabindex"),
    "-1",
    "a plain div needs a tabindex before it can take focus",
  );
  assert.equal(panel.focused, 1);
});

test("a panel that already carries a tabindex is not rewritten", () => {
  const panel = fakePanel({ hasTabIndex: true });
  hook.focusPanelOnOpen(panel);
  assert.equal(panel.attributes.has("tabindex"), false);
  assert.equal(panel.focused, 1);
});

test("nothing to focus is reported, not silently pretended", () => {
  assert.equal(hook.focusPanelOnOpen(null), false);
});

test("arrow keys rove through the stops and wrap at both ends", () => {
  assert.equal(
    hook.rovingKeyIndex("ArrowDown", -1, 3),
    0,
    "from the panel itself, Down enters at the first stop",
  );
  assert.equal(
    hook.rovingKeyIndex("ArrowUp", -1, 3),
    2,
    "from the panel itself, Up enters at the last stop",
  );
  assert.equal(hook.rovingKeyIndex("ArrowDown", 0, 3), 1);
  assert.equal(hook.rovingKeyIndex("ArrowUp", 0, 3), 2, "Up wraps from first to last");
  assert.equal(hook.rovingKeyIndex("ArrowDown", 2, 3), 0, "Down wraps from last to first");
  assert.equal(hook.rovingKeyIndex("Home", 2, 3), 0);
  assert.equal(hook.rovingKeyIndex("End", 0, 3), 2);
});

test("non-roving keys are left to the page, and an empty panel has nowhere to go", () => {
  for (const key of ["Enter", "Tab", "a", " ", "ArrowLeft", "ArrowRight", "Escape"]) {
    assert.equal(
      hook.rovingKeyIndex(key, 0, 3),
      null,
      `${JSON.stringify(key)} is not a roving key`,
    );
  }
  assert.equal(hook.rovingKeyIndex("ArrowDown", -1, 0), null);
});

test("the hook moves focus into the panel and roves its stops", () => {
  assert.match(
    hookSource,
    /focusPanelOnOpen\(panelRef\.current\)/,
    "the panel receives focus on open",
  );
  assert.match(
    hookSource,
    /addEventListener\("keydown", handleRovingKeyDown\)/,
    "the panel owns the roving keys",
  );
  assert.match(
    hookSource,
    /removeEventListener\("keydown", handleRovingKeyDown\)/,
    "the roving listener is cleaned up",
  );
  assert.match(
    hookSource,
    /isEditableTarget\(event\.target\)/,
    "arrows in a text field stay with the caret",
  );
});

test("Escape hands focus back to the trigger", () => {
  assert.match(
    hookSource,
    /triggerRef\.current\?\.focus\(\)/,
    "a keyboard dismissal must not drop focus to body",
  );
});

// ---------------------------------------------------------------------------
// Every menu delegates; none keeps a private copy of the wiring.
// ---------------------------------------------------------------------------

const PORTALLED = [
  ["components/ApexModePicker.tsx", "ApexModePicker"],
  ["components/chat-shell/BotDropdownMenu.tsx", "BotDropdownMenu"],
  ["components/FreeCatalogMenu.tsx", "FreeCatalogMenu"],
  ["components/InsertMenu.tsx", "InsertMenu"],
  ["components/ModelMenu.tsx", "ModelMenu"],
  ["components/NavTabs.tsx", "NavTabs"],
  ["components/chat-shell/ProjectDropdownMenu.tsx", "ProjectDropdownMenu"],
];

const IN_PLACE = [["components/chat-shell/Menu.tsx", "Menu"]];

test("all eight menus delegate dismissal to useFloatingMenu and keep no private wiring", () => {
  const shellMenus = new Set([
    "components/FreeCatalogMenu.tsx",
    "components/InsertMenu.tsx",
    "components/ModelMenu.tsx",
  ]);
  for (const [rel, name] of [...PORTALLED, ...IN_PLACE]) {
    const source = read(rel);
    if (shellMenus.has(rel)) {
      assert.match(
        source,
        /from "@\/components\/floatingMenuShared"/,
        `${name} must import the shared shell`,
      );
      assert.match(source, /useFloatingMenuShell\(/, `${name} must call the shared shell`);
    } else {
      assert.match(
        source,
        /from "@\/lib\/use-floating-menu"/,
        `${name} must import the shared hook`,
      );
      assert.match(source, /useFloatingMenu\(/, `${name} must call the shared hook`);
    }
    assert.doesNotMatch(
      source,
      /addEventListener\("mousedown"/,
      `${name} must not keep its own outside-click listener`,
    );
    assert.doesNotMatch(
      source,
      /addEventListener\("keydown"/,
      `${name} must not keep its own Escape listener`,
    );
    assert.doesNotMatch(
      source,
      /const useIsomorphicLayoutEffect =/,
      `${name} must not redefine the isomorphic-effect alias`,
    );
  }
});

test("the portalled menus pass their width and keep no private placement", () => {
  const shell = read("components/floatingMenuShared.ts");
  for (const [rel, name] of PORTALLED) {
    const source = read(rel);
    if (
      [
        "components/FreeCatalogMenu.tsx",
        "components/InsertMenu.tsx",
        "components/ModelMenu.tsx",
      ].includes(rel)
    ) {
      assert.match(
        source,
        /useFloatingMenuShell\(PANEL_WIDTH\)/,
        `${name} passes its pinned width through the shared shell`,
      );
      assert.match(shell, /useFloatingMenu\(triggerRef, panelRef, \{/);
      assert.match(shell, /panelWidth,/);
    } else {
      assert.match(source, /panelWidth:/, `${name} must hand its pinned width to the hook`);
    }
    assert.doesNotMatch(source, /addEventListener\("resize"/, `${name} must not re-place itself`);
    assert.doesNotMatch(source, /addEventListener\("scroll"/, `${name} must not re-place itself`);
  }
});

test("chat pickers use an opaque viewport-bounded dialog surface", () => {
  for (const [rel, name] of [
    ["components/chat-shell/BotDropdownMenu.tsx", "BotDropdownMenu"],
    ["components/chat-shell/ProjectDropdownMenu.tsx", "ProjectDropdownMenu"],
  ]) {
    const source = read(rel);
    assert.match(source, /FloatingMenuDialog/, `${name} renders the shared dialog`);
    assert.match(source, /panelWidth:/, `${name} asks the shared hook for viewport placement`);
  }
  const dialog = read("components/chat-shell/FloatingMenuDialog.tsx");
  assert.match(dialog, /createPortal\(/, "the shared dialog leaves clipped layout ancestors");
  assert.match(dialog, /document\.body/, "the dialog is attached at the viewport root");
  assert.match(
    dialog,
    /maxHeight: panel\?\.maxHeight/,
    "the dialog is bounded to the available viewport height",
  );
  assert.match(dialog, /overflow-y-auto/, "long menus scroll inside their own panel");
  assert.match(dialog, /bg-card/, "the dialog background is opaque over the transcript");
});

test("menus that returned focus to the trigger keep doing so, via the hook options", () => {
  // FreeCatalogMenu, InsertMenu and ModelMenu focus the trigger on open and
  // again on Escape. ApexModePicker and NavTabs never did (the nav focuses
  // its finder instead), so they must not opt in by accident.
  const shell = read("components/floatingMenuShared.ts");
  assert.match(shell, /focusTriggerOnOpen: true/);
  assert.match(shell, /focusTriggerOnEscape: true/);
  for (const rel of ["components/ApexModePicker.tsx", "components/NavTabs.tsx"]) {
    const source = read(rel);
    assert.doesNotMatch(
      source,
      /focusTriggerOnOpen: true/,
      `${rel} never focused the trigger on open`,
    );
    assert.doesNotMatch(
      source,
      /focusTriggerOnEscape: true/,
      `${rel} never returned focus on Escape`,
    );
  }
});

test("the per-menu variations are expressed as hook options, not copies", () => {
  const apex = read("components/ApexModePicker.tsx");
  assert.match(
    apex,
    /includeBorders: true/,
    "APEX alone measures its borders into the natural height",
  );
  assert.match(
    apex,
    /remeasureDeps: \[mode, readError, writeError, pending\]/,
    "APEX re-measures when its own contents change height (a refusal appends a reason)",
  );

  const nav = read("components/NavTabs.tsx");
  assert.match(nav, /onEscape:/, "NavTabs intercepts the first Escape to clear its query");
  assert.match(
    nav,
    /remeasureDeps: \[query\]/,
    "NavTabs re-measures as the filtered list changes height",
  );

  for (const [rel, name] of IN_PLACE) {
    const source = read(rel);
    assert.match(
      source,
      /useFloatingMenu\(rootRef, rootRef,/,
      `${name} passes its single root as both refs`,
    );
    assert.doesNotMatch(
      source,
      /panelWidth:/,
      `${name} is in-place: dismissal only, no portal placement`,
    );
  }
});
