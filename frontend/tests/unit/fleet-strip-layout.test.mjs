// fleet-strip-layout.test.mjs - a label that cannot fit is worse than a tile
// that grows.
//
// The defect, seen live at a 940px window: the liveness strip forced seven
// columns and truncated every label ("He…", "St…", "No …"), while the fleet
// health bar forced five and let one long label wrap its tile taller than the
// rest of the row. Both hand-rolled the same tile.
//
// This pins the shape of the fix: one shared tile, no truncation, and a
// responsive grid that only reaches its widest form when the window can give
// every label its full width.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");

const TILE = read("../../src/components/bots/StatTile.tsx");
const FLEET = read("../../src/components/bots/FleetHealthBar.tsx");
const LIVENESS = read("../../src/components/bots/BotLivenessStrip.tsx");
const GALLERY = read("../../src/components/bots/BotGallery.tsx");

test("both strips render the one shared tile", () => {
  assert.match(FLEET, /import \{ StatTile \} from "\.\/StatTile"/);
  assert.match(LIVENESS, /import \{ StatTile \} from "\.\/StatTile"/);
  assert.match(FLEET, /<StatTile/);
  assert.match(LIVENESS, /<StatTile/);
  // Neither keeps a private copy of the tile markup.
  assert.doesNotMatch(
    FLEET,
    /rounded-xl border border-border\/60 bg-card px-3 py-2\.5 flex items-center gap-2\.5/,
  );
  assert.doesNotMatch(
    LIVENESS,
    /rounded-xl border border-border\/60 bg-card px-3 py-2\.5 flex items-center gap-2\.5/,
  );
});

test("the tile never truncates its label", () => {
  // Comments may name the old defect; the rule is about the code.
  const code = TILE.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
  assert.doesNotMatch(code, /\btruncate\b/, "a clipped label is not a label");
  assert.match(TILE, /min-w-0/, "the text column may shrink; the icon may not");
  assert.match(TILE, /shrink-0/, "the icon block keeps its size");
  // The long explanation is a title, not a second visible line that grows
  // only one tile in the row.
  assert.match(TILE, /title=\{props\.title\}/);
});

test("the grids are responsive instead of forcing 5 or 7 columns", () => {
  assert.match(FLEET, /grid-cols-2[^"]*sm:grid-cols-3[^"]*xl:grid-cols-5/);
  assert.match(LIVENESS, /grid-cols-2 sm:grid-cols-4 xl:grid-cols-7/, "the loaded strip");
  assert.equal(
    (LIVENESS.match(/grid-cols-2 sm:grid-cols-4 xl:grid-cols-7/g) ?? []).length,
    2,
    "the loading skeleton uses the same breakpoints, so the page does not jump",
  );
  assert.doesNotMatch(LIVENESS, /sm:grid-cols-7/, "the fixed seven is gone");
});

test("the fleet loading skeleton keeps the loaded bar's breakpoints", () => {
  // The skeleton is rendered by BotGallery while the roster is in flight. It
  // forced five columns at sm while the loaded bar now uses three, so the
  // strip reflowed the moment the data landed - the same jump the liveness
  // skeleton avoids.
  const start = GALLERY.indexOf("{isLoading ? (");
  const end = GALLERY.indexOf("<FleetHealthBar", start);
  assert.ok(start !== -1 && end > start, "expected the gated fleet strip");
  const skeleton = GALLERY.slice(start, end);
  assert.match(skeleton, /grid-cols-2 sm:grid-cols-3 xl:grid-cols-5/);
});

test("the long sentences moved into titles", () => {
  // The visible labels stay words; the sentence is the hover text.
  assert.match(FLEET, /label="Avg reputation"/);
  assert.match(FLEET, /label="Tasks done"/);
  assert.doesNotMatch(FLEET, /label="Avg reputation — none measured"/);
  assert.doesNotMatch(FLEET, /label="Tasks done — no counter reported"/);
});
