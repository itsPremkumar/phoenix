// ui-cleanup-batch.test.mjs - closes the parked shell and accessible-name findings.
//
// Four source contracts and a house-rule sweep:
//   1. AppRail reflows to the icon-only column below `md` so the chat keeps
//      the width, with every group still rendered.
//   2. CommandPalette ignores auto-repeat before its chord toggles.
//   3. MasterDetail moves focus to the visible pane on both sides of the
//      narrow detail transition, and names/rings the detail container.
//   4. The two sections pass accessible names through Btn's `ariaLabel` prop
//      (Btn does not forward a plain `aria-label`).
//
// node --test tests/unit/ui-cleanup-batch.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const FILES = {
  "shell/AppRail.tsx": read("../../src/components/shell/AppRail.tsx"),
  "shell/CommandPalette.tsx": read("../../src/components/shell/CommandPalette.tsx"),
  "shell/CommandPaletteHost.tsx": read("../../src/components/shell/CommandPaletteHost.tsx"),
  "patterns/MasterDetail.tsx": read("../../src/components/patterns/MasterDetail.tsx"),
  "sections/ExecutionModesSection.tsx": read("../../src/components/sections/ExecutionModesSection.tsx"),
  "sections/UtilitiesSection.tsx": read("../../src/components/sections/UtilitiesSection.tsx"),
};

const APP_RAIL_SRC = FILES["shell/AppRail.tsx"];
const COMMAND_PALETTE_SRC = FILES["shell/CommandPalette.tsx"];
const MASTER_DETAIL_SRC = FILES["patterns/MasterDetail.tsx"];
const EXECUTION_MODES_SRC = FILES["sections/ExecutionModesSection.tsx"];
const UTILITIES_SRC = FILES["sections/UtilitiesSection.tsx"];

/**
 * Blank out comments before class-name and banned-construct scanning.
 *
 * A comment explaining a rule legitimately names the thing it forbids, and a
 * sweep that read comments would fail on its own documentation.
 */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

test("AppRail reflows to the icon-only rail below md and keeps every group", () => {
  assert.match(
    APP_RAIL_SRC,
    /const NARROW_RAIL = "\(max-width: 767px\)"/,
    "the rail breakpoint must be below Tailwind's md (768px)",
  );
  assert.match(
    APP_RAIL_SRC,
    /const iconOnly = collapsed \|\| narrow;/,
    "the explicit collapse and the narrow viewport must share one icon-only state",
  );
  assert.match(
    APP_RAIL_SRC,
    /iconOnly \? "w-12" : "w-12 md:w-44"/,
    "narrow rail must be 48px, the labelled rail 176px only from md up",
  );
  assert.match(
    APP_RAIL_SRC,
    /aria-label=\{iconOnly \? entry\.label : undefined\}/,
    "the icon-only rail must keep each view's label as its accessible name",
  );
  assert.match(
    APP_RAIL_SRC,
    /iconOnly \? null : <span className="truncate">/,
    "the visible label must only render when the rail has room for it",
  );
  assert.match(APP_RAIL_SRC, /\{iconOnly && \(/, "the described tooltip must render when icon-only");
  assert.match(APP_RAIL_SRC, /groups\.map\(\(group\) => \(/, "every group must still render");
});

test("CommandPalette ignores auto-repeat before the chord toggles", () => {
  assert.match(
    COMMAND_PALETTE_SRC,
    /event\.repeat/,
    "holding the chord must not flicker the palette",
  );
  assert.match(
    COMMAND_PALETTE_SRC,
    /if \(event\.repeat\) return;\s*onOpenChange\(false\);/,
    "the repeat guard must run immediately before the chord closes the palette",
  );
});

test("MasterDetail moves focus to the visible pane when a detail closes below lg", () => {
  assert.match(
    MASTER_DETAIL_SRC,
    /if \(wasShowing === hasDetail\) return;/,
    "focus must move only on a real detail transition",
  );
  assert.match(
    MASTER_DETAIL_SRC,
    /window\.matchMedia\(NARROW_VIEWPORTS\[breakpoint\]\)\.matches/,
    "the focus move must be guarded by the breakpoint where one pane is hidden",
  );
  assert.match(
    MASTER_DETAIL_SRC,
    /if \(hasDetail\) \{\s*detailRef\.current\?\.focus\(\);\s*\} else \{\s*listRef\.current\?\.focus\(\);/s,
    "the appearing detail and the returning list must both receive focus",
  );
  assert.match(
    MASTER_DETAIL_SRC,
    /ref=\{listRef\}\s*tabIndex=\{-1\}/,
    "the list container must be a programmatic focus target",
  );
  assert.match(
    MASTER_DETAIL_SRC,
    /aria-label=\{`\$\{listLabel\} detail`\}/,
    "the detail container must carry an accessible name",
  );
  assert.match(
    MASTER_DETAIL_SRC,
    /focus-visible:outline-none focus-visible:ring-2/,
    "the detail container must show where focus went",
  );
});

test("the sections pass accessible names through Btn's ariaLabel prop", () => {
  for (const [file, source] of [
    ["ExecutionModesSection.tsx", EXECUTION_MODES_SRC],
    ["UtilitiesSection.tsx", UTILITIES_SRC],
  ]) {
    const buttons = [...source.matchAll(/<Btn\b[\s\S]*?<\/Btn>/g)].map((match) => match[0]);
    assert.ok(buttons.length > 0, `${file} must still render Btn`);
    for (const button of buttons) {
      assert.doesNotMatch(
        button,
        /\baria-label=/,
        `${file}: Btn drops a plain aria-label; use ariaLabel: ${button.replace(/\s+/g, " ")}`,
      );
    }
  }
  assert.match(
    EXECUTION_MODES_SRC,
    /ariaLabel=\{family\.action\}/,
    "the execution-mode action keeps its name through ariaLabel",
  );
  assert.match(
    UTILITIES_SRC,
    /ariaLabel="Expire: /,
    "the expire action keeps its name through ariaLabel",
  );
  assert.match(
    UTILITIES_SRC,
    /<PageTabs[\s\S]*?aria-label="Utility panels"/,
    "the utility tab strip keeps its accessible name through PageTabs",
  );
  assert.match(
    UTILITIES_SRC,
    /role="tabpanel"[\s\S]*?aria-label=\{panelLabel\(id\)\}/,
    "each utility panel keeps the name of its tab",
  );
});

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

test("the batch's files keep the house rules", () => {
  for (const [file, source] of Object.entries(FILES)) {
    const body = stripComments(source);
    assert.doesNotMatch(body, RAW_PALETTE, `${file}: no raw palette class`);
    assert.doesNotMatch(body, /text-\[10px\]/, `${file}: no 10px type`);
    assert.doesNotMatch(body, /window\.confirm/, `${file}: no window.confirm`);
    assert.doesNotMatch(body, /@ts-ignore|@ts-expect-error|eslint-disable/, `${file}: no suppressed check`);
    assert.doesNotMatch(body, /\bas\s+any\b|\bas\s+unknown\s+as\b/, `${file}: no any cast`);
    assert.doesNotMatch(body, NON_NULL_ASSERTION, `${file}: no non-null assertion`);
  }
});
