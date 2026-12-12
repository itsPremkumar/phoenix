// shell-responsive.test.mjs - Phase 5A: responsive, motion and focus polish.
//
// The shell and pattern layer have no page of their own to drive, so - like
// app-shell-rail.test.mjs - the contract is pinned as source facts: coarse
// pointer sizing, motion-safe transitions, the compact palette, the narrow
// width focus handoff, and the house rules.
//
// node --test tests/unit/shell-responsive.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const FILES = {
  "shell/AppRail.tsx": read("../../src/components/shell/AppRail.tsx"),
  "shell/CommandPalette.tsx": read("../../src/components/shell/CommandPalette.tsx"),
  "shell/CommandPaletteHost.tsx": read("../../src/components/shell/CommandPaletteHost.tsx"),
  "patterns/MasterDetail.tsx": read("../../src/components/patterns/MasterDetail.tsx"),
};

const APP_RAIL_SRC = FILES["shell/AppRail.tsx"];
const COMMAND_PALETTE_SRC = FILES["shell/CommandPalette.tsx"];
const COMMAND_PALETTE_HOST_SRC = FILES["shell/CommandPaletteHost.tsx"];
const MASTER_DETAIL_SRC = FILES["patterns/MasterDetail.tsx"];

/**
 * Blank out comments before class-name and banned-construct scanning.
 *
 * A comment explaining a rule legitimately names the thing it forbids, and a
 * sweep that read comments would fail on its own documentation.
 */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

/**
 * The body of the `useEffect` whose dependency array is exactly `[deps]`.
 *
 * Source-contract tests cannot run the effect, so this pins the wiring: the
 * closing `}, [deps]);` is located first, then the nearest preceding effect
 * opener, so an earlier effect with different dependencies cannot satisfy it.
 */
function effectKeyedOn(source, deps) {
  const end = source.indexOf(`, [${deps}]);`);
  if (end === -1) return null;
  const start = source.lastIndexOf("useEffect(", end);
  if (start === -1) return null;
  return source.slice(start, end);
}

test("AppRail sizes for coarse pointers, guards motion, and keeps the active row visible", () => {
  assert.match(
    APP_RAIL_SRC,
    /\[@media\(pointer:coarse\)\]:min-h-11/,
    "rail targets must be at least 44px tall on touch pointers",
  );
  assert.match(
    APP_RAIL_SRC,
    /\[@media\(pointer:coarse\)\]:min-w-11/,
    "the icon-only rail target must be at least 44px wide on touch pointers",
  );
  assert.match(APP_RAIL_SRC, /motion-safe:/, "transitions must be gated on motion-safe");
  assert.match(APP_RAIL_SRC, /motion-reduce:/, "transitions must be neutralised on motion-reduce");

  const activeEffect = effectKeyedOn(APP_RAIL_SRC, "activeView");
  assert.ok(activeEffect, "AppRail must key an effect on activeView");
  assert.match(
    activeEffect,
    /scrollIntoView/,
    "the activeView effect must keep the active row visible in the flat list",
  );
});

test("CommandPalette is a compact, focus-visible sheet with the exact chord", () => {
  for (const utility of ["max-sm:inset-0", "max-sm:rounded-none", "max-sm:h-full"]) {
    assert.ok(
      COMMAND_PALETTE_SRC.includes(utility),
      `the compact palette must carry ${utility}`,
    );
  }
  assert.match(COMMAND_PALETTE_SRC, /focus-visible:ring-2/, "the input needs a visible focus ring");
  assert.match(
    COMMAND_PALETTE_SRC,
    /focus-visible:ring-agent-line-focus/,
    "the input's ring must use the focus token",
  );
  // The in-palette toggle must be the same exact chord as the host: no Shift/Alt.
  assert.match(COMMAND_PALETTE_SRC, /!event\.shiftKey/, "the chord must reject Shift");
  assert.match(COMMAND_PALETTE_SRC, /!event\.altKey/, "the chord must reject Alt");
  assert.match(COMMAND_PALETTE_SRC, /motion-safe:/, "the sheet must be gated on motion-safe");
  assert.match(COMMAND_PALETTE_SRC, /motion-reduce:/, "the sheet must be neutralised on motion-reduce");
});

test("CommandPaletteHost ignores auto-repeat before toggling", () => {
  assert.match(COMMAND_PALETTE_HOST_SRC, /event\.repeat/, "holding the chord must not flicker");
  const guard = COMMAND_PALETTE_HOST_SRC.indexOf("event.repeat");
  const toggle = COMMAND_PALETTE_HOST_SRC.indexOf("setOpen((current) => !current)");
  assert.ok(guard !== -1 && toggle !== -1 && guard < toggle, "the repeat guard must run before the toggle");
});

test("MasterDetail hands focus to the detail on narrow widths", () => {
  assert.match(MASTER_DETAIL_SRC, /matchMedia/, "the focus move must be breakpoint-guarded");
  assert.match(
    MASTER_DETAIL_SRC,
    /max-width:\s*1023px/,
    "the guard must be the below-lg breakpoint where the list is hidden",
  );
  assert.match(MASTER_DETAIL_SRC, /\.focus\(\)/, "the detail container must receive focus");
  assert.match(MASTER_DETAIL_SRC, /tabIndex=\{-1\}/, "the detail container must be focusable");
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

test("the polished files keep the house rules", () => {
  for (const [file, source] of Object.entries(FILES)) {
    const body = stripComments(source);
    assert.doesNotMatch(body, RAW_PALETTE, `${file}: no raw palette class`);
    assert.doesNotMatch(body, /text-\[10px\]/, `${file}: no 10px type`);
    assert.doesNotMatch(body, /window\.confirm/, `${file}: no window.confirm`);
    assert.doesNotMatch(
      body,
      /@ts-ignore|@ts-expect-error|eslint-disable/,
      `${file}: no suppressed check`,
    );
    assert.doesNotMatch(body, /\bas\s+any\b|\bas\s+unknown\s+as\b/, `${file}: no any cast`);
    assert.doesNotMatch(body, NON_NULL_ASSERTION, `${file}: no non-null assertion`);
  }
});
