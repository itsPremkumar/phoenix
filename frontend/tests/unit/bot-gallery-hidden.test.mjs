import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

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
  assert.match(gallery, /hiddenOnlyMessage\(filtered\.length, filterSummary\)/);
  assert.match(gallery, /Show hidden bots/);
});

test("the hidden toggle states its state instead of the old 'Hiding off' label", () => {
  assert.doesNotMatch(gallery, /Hiding off/);
  assert.match(gallery, /aria-pressed=\{showHidden\}/);
  assert.match(gallery, /Showing hidden \(/);
});
