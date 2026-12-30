// menu-disclosure-semantics.test.mjs - a menu role is a keyboard contract.
//
// WHY THIS EXISTS. `role="menu"` tells assistive tech the panel is an APG menu:
// arrow keys move between items, Home/End jump, and only menu items live
// inside. These panels instead hold headings, a summary card, disclosures and
// plain buttons, and implement none of that keyboard model - so AT announced a
// menu the user could not operate as one. The fix is the smaller, honest
// option: the panel is a labelled (non-modal) dialog, its rows are ordinary
// buttons, and Tab keeps its normal order. `aria-haspopup` follows the popup's
// real role.
//
// Also here: NavTabs' Escape dismissal. The focus restore lives in the shared
// floating-menu hook, so the pin is that the nav gives the hook its trigger
// ref and that the Escape path hands focus back to it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const stripComments = (source) =>
  source
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\{\/\*[\s\S]*?\*\/\}/g, "")
    .replace(/^\s*\/\/.*$/gm, "");

const MENU_PANELS = [
  "../../src/components/chat-shell/BotDropdownMenu.tsx",
  "../../src/components/chat-shell/ProjectDropdownMenu.tsx",
  "../../src/components/chat-shell/BotWorkspaceRail.tsx",
];
const FLOATING_MENU_DIALOG = stripComments(
  read("../../src/components/chat-shell/FloatingMenuDialog.tsx"),
);

test("mixed-content popovers are labelled dialogs, not menus", () => {
  for (const relative of MENU_PANELS) {
    const source = stripComments(read(relative));
    assert.doesNotMatch(source, /role="menu"/, `${relative}: the panel holds non-menuitem rows`);
    assert.doesNotMatch(
      source,
      /role="menuitem"/,
      `${relative}: a plain button is not a menu item`,
    );
    const usesSharedDialog = /<FloatingMenuDialog\b/.test(source);
    if (usesSharedDialog) {
      assert.match(
        source,
        /<FloatingMenuDialog\b/,
        `${relative}: the picker uses the shared panel`,
      );
      assert.match(
        FLOATING_MENU_DIALOG,
        /createPortal\(/,
        "the shared panel is portalled out of clipped ancestors",
      );
    }
    const dialogSource = usesSharedDialog ? FLOATING_MENU_DIALOG : source;
    assert.match(
      dialogSource,
      /<dialog/,
      `${relative}: the popover needs an honest dialog element`,
    );
    assert.match(
      dialogSource,
      /<dialog[\s\S]{0,120}?aria-label=/,
      `${relative}: a dialog must be named`,
    );
  }
});

test("triggers advertise the dialog they open, not a menu", () => {
  for (const relative of MENU_PANELS) {
    const source = stripComments(read(relative));
    assert.doesNotMatch(
      source,
      /aria-haspopup="(true|menu)"/,
      `${relative}: haspopup must match the popup role`,
    );
    assert.match(
      source,
      /aria-haspopup="dialog"/,
      `${relative}: the trigger must declare its dialog`,
    );
  }
});

test("NavTabs Escape returns focus to its trigger through the shared hook", () => {
  const nav = read("../../src/components/NavTabs.tsx");
  // The hook restores focus to the ref it is given; the nav must give it the
  // trigger, not the panel or a detached node.
  assert.match(nav, /useFloatingMenu\(triggerRef, panelRef, \{/);

  const floating = read("../../src/lib/use-floating-menu.ts");
  const escapeHandler = floating.slice(floating.indexOf("function handleKeyDown"));
  assert.match(
    escapeHandler,
    /triggerRef\.current\?\.focus\(\)/,
    "a keyboard dismissal must hand focus back to the trigger, not body",
  );
  // The nav's first Escape clears a half-typed query; only the second closes.
  assert.match(
    nav,
    /if \(query\.trim\(\)\) \{\s*setQuery\(""\);\s*searchRef\.current\?\.focus\(\);/,
  );
});
