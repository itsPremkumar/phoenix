// chat-shell-controls-a11y.test.mjs - accessible names and tab semantics for
// the chat-shell controls.
//
// WHY SOURCE PINS. These are markup properties of components that need a
// browser (or at least effects) to render: the refresh buttons live on tabs
// that a static render cannot reach, and the top bar reads a browser-session
// context. The repo's house style for that is a structural pin that names the
// exact string a refactor would drop (chat-shell-breadcrumb.test.mjs says the
// same). Each assertion is the invariant, not a snapshot of the fix.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const stripComments = (source) =>
  source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

const PANEL = stripComments(read("../../src/components/chat-shell/ProjectDetailPanel.tsx"));
const TOP_BAR = stripComments(read("../../src/components/chat-shell/WorkspaceTopBar.tsx"));

test("icon-only controls in the project panel carry an accessible name", () => {
  // An icon-only <button> has no text content, so without an explicit label it
  // is announced as just "button". The file's own Close button already sets the
  // standard; this checks every icon-only control, so a new one cannot slip in
  // unnamed. The opening tag is matched lazily up to the real `>` - an attribute
  // may itself contain one (`() => void load()`), and a naive `[^>]*` stopped
  // there and classified the refresh controls as text buttons.
  const iconOnly = [
    ...PANEL.matchAll(
      /<button\b(?:(?!<\/button>)[\s\S])*?>\s*<([A-Z][A-Za-z0-9]*)\b[^>]*\/>\s*<\/button>/g,
    ),
  ].map((match) => match[0]);
  assert.ok(iconOnly.length >= 2, `expected the two refresh controls, found ${iconOnly.length}`);
  for (const block of iconOnly) {
    assert.match(
      block,
      /aria-label=/,
      `an icon-only button needs an accessible name: ${block.slice(0, 90)}`,
    );
    assert.match(
      block,
      /title=/,
      `an icon-only button also needs a tooltip for sighted users: ${block.slice(0, 90)}`,
    );
  }
});

test("the project detail tabs are a keyboard tablist with one tabpanel", () => {
  // role="tab" without the pattern's keyboard behaviour is worse than a plain
  // button: AT announces "tab" and the user expects arrows that do nothing.
  assert.match(PANEL, /role="tablist"/, "the row must declare its role");
  assert.match(PANEL, /aria-label="Project inspector"/, "and must be named");
  assert.match(
    PANEL,
    /nextInspectorTabIndex\(index, event\.key, tabs\.length\)/,
    "arrow/Home/End must go through the same tested reducer as the chat inspector",
  );
  assert.match(
    PANEL,
    /tabIndex=\{isSelected \? 0 : -1\}/,
    "roving tabindex: one tab in the tab order",
  );
  assert.match(
    PANEL,
    /aria-controls=\{isSelected \?/,
    "only the selected tab may point at the rendered panel",
  );
  assert.match(PANEL, /role="tabpanel"/, "the content must be the tab's panel");
  assert.match(
    PANEL,
    /aria-labelledby=\{`\$\{tabIdBase\}-tab-\$\{tab\}`\}/,
    "the panel must be named by the selected tab",
  );
});

test("the operator menu reports its state and is dismissible from the keyboard", () => {
  const marker = TOP_BAR.indexOf("Operator profile");
  assert.notEqual(marker, -1, "the trigger must keep its accessible name");
  const start = TOP_BAR.lastIndexOf("<button", marker);
  const end = TOP_BAR.indexOf("</button>", marker);
  const trigger = TOP_BAR.slice(start, end);

  assert.match(trigger, /aria-expanded=\{profileOpen\}/, "a disclosure reports whether it is open");
  assert.match(
    trigger,
    /aria-controls=\{profileOpen \? "operator-profile-menu" : undefined\}/,
    "the trigger points at its panel only while the panel exists",
  );
  assert.match(trigger, /focus-visible:ring-2/, "the focus ring must not be suppressed");

  assert.notEqual(
    TOP_BAR.indexOf('id="operator-profile-menu"'),
    -1,
    "the panel carries the id the trigger names",
  );
  assert.match(
    TOP_BAR,
    /useFloatingMenu\(profileRef, profileRef, \{/,
    "dismissal is the shared floating-menu behaviour, not a private copy",
  );
  assert.match(TOP_BAR, /focusTriggerOnEscape: true/, "Escape returns focus to the trigger");
  assert.doesNotMatch(
    TOP_BAR,
    /document\.addEventListener\("mousedown"/,
    "the hand-rolled listener that never handled Escape must stay gone",
  );
});
