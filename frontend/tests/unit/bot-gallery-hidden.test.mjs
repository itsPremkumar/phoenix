import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * Hiding a bot is a view preference, not an empty roster. When every matching
 * bot is hidden the gallery must say exactly that and offer the way back -
 * before this fix it rendered "Showing 0 of N bots" over no cards at all, and
 * the only control was a toggle labelled "Hiding off" while it was showing them.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

function instantiate(relative) {
  const source = ts.transpileModule(read(relative), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", "require", source)(exports, (dependency) => {
    if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
    throw new Error(`Unexpected dependency: ${dependency}`);
  });
  return exports;
}

const { hiddenOnlyMessage } = instantiate("../../src/components/bots/gallery-hidden.ts");

test("one hidden bot is named in the singular", () => {
  assert.equal(hiddenOnlyMessage(1, ""), "All 1 bot in this view is hidden.");
});

test("many hidden bots carry the filter summary so the count is traceable", () => {
  assert.equal(
    hiddenOnlyMessage(4, "department: engineering"),
    "All 4 bots matching department: engineering are hidden.",
  );
});

test("nothing hidden makes no claim about hidden bots", () => {
  assert.equal(hiddenOnlyMessage(0, ""), "No bots are hidden.");
});

const gallery = read("../../src/components/bots/BotGallery.tsx");

test("the gallery keeps hidden-only apart from a filtered-empty roster", () => {
  assert.match(gallery, /visible\.length === 0 \?/);
  // The count is the section-scoped match set, and the summary names the
  // section too: a hidden-only view under "section: ops" must say so rather
  // than blaming a department filter that is not active.
  assert.match(gallery, /hiddenOnlyMessage\(sectionScoped\.length, viewSummary\)/);
  assert.match(gallery, /Show hidden bots/);
});

test("the shown line discloses the bots the hidden toggle is holding back", () => {
  // "Showing 10 of 13 bots" with three hidden and no mention of them was the
  // silent case; the count now names the remainder and the toggle brings it
  // back.
  assert.match(gallery, /const hiddenInView = sectionScoped\.length - visible\.length/);
  assert.match(gallery, /data-hidden-in-view=\{hiddenInView\}/);
  assert.match(gallery, /hiddenInView > 0 \? ` · \$\{hiddenInView\} hidden` : ""/);
});

test("the section filter narrows the same pipeline the disclosures count", () => {
  // It used to be applied only while grouping the cards, so the "Showing N of
  // M" line and the hidden-only message still described the unfiltered view.
  assert.match(gallery, /const sectionScoped = useMemo\(/);
  assert.match(
    gallery,
    /sectionFilter === "all"\s*\?\s*filtered\s*:\s*filtered\.filter\(\(bot\) => sections\[bot\.name\] === sectionFilter\)/,
  );
  assert.match(gallery, /const viewSummary = useMemo\(/);
  assert.match(gallery, /sectionFilter !== "all" \? `section: \$\{sectionFilter\}` : ""/);
  assert.match(
    gallery,
    /const anyFilter = !isDefaultFilters\(filters\) \|\| sectionFilter !== "all"/,
    "the section filter is a filter, so it earns the clear control too",
  );
  assert.match(gallery, /const clearView = useCallback\(\(\) => \{[\s\S]{0,120}setFilters\(DEFAULT_BOT_FILTERS\);[\s\S]{0,80}setSectionFilter\("all"\);/, "clearing resets the section filter as well");
});

test("the hidden toggle states its state instead of the old 'Hiding off' label", () => {
  assert.doesNotMatch(gallery, /Hiding off/);
  assert.match(gallery, /aria-pressed=\{showHidden\}/);
  assert.match(gallery, /Showing hidden \(/);
});
