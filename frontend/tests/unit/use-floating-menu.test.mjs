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
import ts from "typescript";

// ---------------------------------------------------------------------------
// Loading the hook module without a DOM or a renderer: React is stubbed with
// inert hooks (the helpers under test never call them) and the geometry lib
// next door is loaded for real, so the module graph is the app's own.
// ---------------------------------------------------------------------------

function loadLib(file, requireStub) {
  const source = ts.transpileModule(readFileSync(new URL(`../../src/lib/${file}`, import.meta.url), "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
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

const hook = loadLib("use-floating-menu.ts", (d) => {
  if (d === "react") return reactStub;
  if (d === "./workspace-menu-geometry") return geometry;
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

  assert.equal(hook.isOutsideFloatingMenu(triggerLeaf, trigger, panel), false, "the trigger's own click toggles, it must not dismiss");
  assert.equal(hook.isOutsideFloatingMenu(panelLeaf, trigger, panel), false, "the panel was portalled out of the trigger's wrapper; its own clicks are inside");
  assert.equal(hook.isOutsideFloatingMenu(trigger, trigger, panel), false, "the trigger node itself is inside");
  assert.equal(hook.isOutsideFloatingMenu(panel, trigger, panel), false, "the panel node itself is inside");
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
  assert.equal(hook.isOutsideFloatingMenu(elsewhere, null, null), true, "the old checks closed when neither ref contained the target");
});

test("one root passed as both refs (the in-place chat-shell menus) behaves as one boundary", () => {
  const leaf = fakeNode();
  const root = fakeNode(leaf, fakeNode());

  assert.equal(hook.isOutsideFloatingMenu(leaf, root, root), false, "inside the root is inside");
  assert.equal(hook.isOutsideFloatingMenu(fakeNode(), root, root), true, "outside the root is outside");
});

// ---------------------------------------------------------------------------
// Escape: closes by default, but a menu may intercept the first press (the
// workspace nav clears its finder query and keeps the panel open). A
// non-Escape key must never reach the interceptor at all.
// ---------------------------------------------------------------------------

test("Escape closes when nothing intercepts it", () => {
  assert.equal(hook.decideFloatingMenuEscape("Escape"), "close");
  assert.equal(hook.decideFloatingMenuEscape("Escape", undefined), "close");
  assert.equal(hook.decideFloatingMenuEscape("Escape", () => false), "close", "an interceptor that declines hands the press back to close");
});

test("an interceptor that handles Escape suppresses the close", () => {
  assert.equal(hook.decideFloatingMenuEscape("Escape", () => true), "intercepted");
});

test("non-Escape keys are ignored and never reach the interceptor", () => {
  let calls = 0;
  const intercept = () => {
    calls += 1;
    return true;
  };
  for (const key of ["Enter", " ", "a", "ArrowDown", "Tab"]) {
    assert.equal(hook.decideFloatingMenuEscape(key, intercept), "ignore", `${JSON.stringify(key)} must not close or intercept`);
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
  assert.match(hookSource, /addEventListener\("mousedown", handleClickOutside\)/, "outside-click dismissal");
  assert.match(hookSource, /addEventListener\("keydown", handleKeyDown\)/, "Escape dismissal");
  assert.match(hookSource, /addEventListener\("resize", placePanel\)/, "resize repositions (it does not close)");
  assert.match(hookSource, /addEventListener\("scroll", placePanel, true\)/, "scroll repositions in capture phase, without closing");
  for (const listener of [
    /removeEventListener\("mousedown", handleClickOutside\)/,
    /removeEventListener\("keydown", handleKeyDown\)/,
    /removeEventListener\("resize", placePanel\)/,
    /removeEventListener\("scroll", placePanel, true\)/,
  ]) {
    assert.match(hookSource, listener, `cleanup must remove ${listener}`);
  }
});

test("placement (and only placement) is skipped when no panel width is given", () => {
  // The chat-shell dropdowns are in-place `absolute` panels: they share the
  // dismissal behaviour but have no portal geometry to maintain, and adding
  // resize/scroll listeners to them would be a behaviour change, not a share.
  assert.match(hookSource, /panelWidth !== undefined/, "the placement branch is gated on a width being supplied");
  assert.match(hookSource, /const placementEnabled = options\.panelWidth !== undefined;/);
});

test("close clears the placed panel as well as the open flag", () => {
  // Every portalled menu's own `close()` was `setOpen(false); setPanel(null)`.
  // The hook's close is that pair, so a reopen never paints at the stale box.
  assert.match(hookSource, /setPanel\(null\)/);
});

// ---------------------------------------------------------------------------
// Every menu delegates; none keeps a private copy of the wiring.
// ---------------------------------------------------------------------------

const PORTALLED = [
  ["components/ApexModePicker.tsx", "ApexModePicker"],
  ["components/FreeCatalogMenu.tsx", "FreeCatalogMenu"],
  ["components/InsertMenu.tsx", "InsertMenu"],
  ["components/ModelMenu.tsx", "ModelMenu"],
  ["components/NavTabs.tsx", "NavTabs"],
];

const IN_PLACE = [
  ["components/chat-shell/BotDropdownMenu.tsx", "BotDropdownMenu"],
  ["components/chat-shell/ProjectDropdownMenu.tsx", "ProjectDropdownMenu"],
  ["components/chat-shell/Menu.tsx", "Menu"],
];

test("all eight menus delegate dismissal to useFloatingMenu and keep no private wiring", () => {
  for (const [rel, name] of [...PORTALLED, ...IN_PLACE]) {
    const source = read(rel);
    assert.match(source, /from "@\/lib\/use-floating-menu"/, `${name} must import the shared hook`);
    assert.match(source, /useFloatingMenu\(/, `${name} must call the shared hook`);
    assert.doesNotMatch(source, /addEventListener\("mousedown"/, `${name} must not keep its own outside-click listener`);
    assert.doesNotMatch(source, /addEventListener\("keydown"/, `${name} must not keep its own Escape listener`);
    assert.doesNotMatch(source, /const useIsomorphicLayoutEffect =/, `${name} must not redefine the isomorphic-effect alias`);
  }
});

test("the portalled menus pass their width and keep no private placement", () => {
  for (const [rel, name] of PORTALLED) {
    const source = read(rel);
    assert.match(source, /panelWidth: PANEL_WIDTH/, `${name} must hand its pinned width to the hook`);
    assert.doesNotMatch(source, /addEventListener\("resize"/, `${name} must not re-place itself`);
    assert.doesNotMatch(source, /addEventListener\("scroll"/, `${name} must not re-place itself`);
  }
});

test("menus that returned focus to the trigger keep doing so, via the hook options", () => {
  // FreeCatalogMenu, InsertMenu and ModelMenu focus the trigger on open and
  // again on Escape. ApexModePicker and NavTabs never did (the nav focuses
  // its finder instead), so they must not opt in by accident.
  for (const rel of ["components/FreeCatalogMenu.tsx", "components/InsertMenu.tsx", "components/ModelMenu.tsx"]) {
    const source = read(rel);
    assert.match(source, /focusTriggerOnOpen: true/, `${rel} focuses the trigger on open`);
    assert.match(source, /focusTriggerOnEscape: true/, `${rel} returns focus on Escape`);
  }
  for (const rel of ["components/ApexModePicker.tsx", "components/NavTabs.tsx"]) {
    const source = read(rel);
    assert.doesNotMatch(source, /focusTriggerOnOpen: true/, `${rel} never focused the trigger on open`);
    assert.doesNotMatch(source, /focusTriggerOnEscape: true/, `${rel} never returned focus on Escape`);
  }
});

test("the per-menu variations are expressed as hook options, not copies", () => {
  const apex = read("components/ApexModePicker.tsx");
  assert.match(apex, /includeBorders: true/, "APEX alone measures its borders into the natural height");
  assert.match(
    apex,
    /remeasureDeps: \[mode, readError, writeError, pending\]/,
    "APEX re-measures when its own contents change height (a refusal appends a reason)",
  );

  const nav = read("components/NavTabs.tsx");
  assert.match(nav, /onEscape:/, "NavTabs intercepts the first Escape to clear its query");
  assert.match(nav, /remeasureDeps: \[query\]/, "NavTabs re-measures as the filtered list changes height");

  for (const [rel, name] of IN_PLACE) {
    const source = read(rel);
    assert.match(source, /useFloatingMenu\(rootRef, rootRef,/, `${name} passes its single root as both refs`);
    assert.doesNotMatch(source, /panelWidth:/, `${name} is in-place: dismissal only, no portal placement`);
  }
});
