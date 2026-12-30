// composer-palette-a11y.test.mjs - the `/` and `@` palettes are announced.
//
// WHY SOURCE PINS. Both palettes are keyboard-driven from the textarea, with
// the highlight moving while focus stays in the input - the only way that can
// reach a screen reader is aria-activedescendant. That is DOM state produced by
// a live caret, which this suite (no jsdom, no browser) cannot drive; what a
// refactor would silently drop is the wiring, so each assertion names it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const composer = readFileSync(
  new URL("../../src/components/Composer.tsx", import.meta.url),
  "utf8",
);

test("the palettes are listboxes with option rows", () => {
  assert.match(composer, /role="listbox" aria-label="Tag a bot"/);
  assert.match(composer, /role="listbox"\s+aria-label="Slash commands"/);
  assert.match(composer, /role="option"/, "rows are options, not plain buttons");
  assert.match(
    composer,
    /aria-selected=\{idx === selectedIndex\}/,
    "the slash highlight is a selection state",
  );
  assert.match(
    composer,
    /aria-selected=\{index === mentionIndex\}/,
    "the mention highlight is a selection state",
  );
});

test("the textarea announces the highlighted row", () => {
  // Focus never leaves the textarea, so this attribute is the only channel.
  assert.match(composer, /aria-activedescendant=\{activeDescendant\}/);
  assert.match(
    composer,
    /aria-controls=\{activeListboxId\}/,
    "the option must live in a listbox the textbox owns",
  );
  assert.match(
    composer,
    /const activeDescendant = activeMentionRow\s*\?/,
    "the mention palette wins, matching the key handler's order",
  );
});

test("option ids are derived from one per-instance base", () => {
  assert.match(
    composer,
    /const paletteIdBase = useId\(\)/,
    "two composers on a page must not collide",
  );
  assert.match(composer, /id=\{`\$\{mentionListboxId\}-\$\{row\.id\}`\}/);
  assert.match(composer, /id=\{`\$\{slashListboxId\}-\$\{idx\}`\}/);
});

test("a refused mention row is exposed as disabled, not as a usable option", () => {
  assert.match(composer, /aria-disabled=\{disabled \|\| undefined\}/);
  assert.match(composer, /disabled=\{disabled\}/, "the native state stays too");
});
