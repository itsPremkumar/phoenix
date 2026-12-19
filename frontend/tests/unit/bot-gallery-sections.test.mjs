import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * Section filing in the bot gallery.
 *
 * The picker's "+ New section" used to be a plain option whose value was the
 * literal string "New section": choosing it filed the bot under that name and
 * there is no rename UI, so the junk section was permanent. These tests pin the
 * sentinel contract - the control value never becomes a stored name.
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

const { NEW_SECTION_OPTION, namedSection, filedSections } = instantiate(
  "../../src/components/bots/gallery-sections.ts",
);

test("a typed section name is trimmed", () => {
  assert.equal(namedSection("  ops  "), "ops");
});

test("a blank or sentinel draft is never a section name", () => {
  assert.equal(namedSection(""), null);
  assert.equal(namedSection("   "), null);
  assert.equal(namedSection(NEW_SECTION_OPTION), null);
});

test("filing a bot stores the name; choosing No section clears it", () => {
  const start = { ada: "ops", grey: "research" };
  assert.deepEqual(filedSections(start, "grey", "qa"), { ada: "ops", grey: "qa" });
  assert.deepEqual(filedSections(start, "ada", ""), { grey: "research" });
  assert.deepEqual(start, { ada: "ops", grey: "research" }, "the input map is not mutated");
});

test("the picker opens a naming input instead of filing the sentinel", () => {
  const gallery = read("../../src/components/bots/BotGallery.tsx");
  assert.match(gallery, /value=\{NEW_SECTION_OPTION\}/, "the option carries the sentinel");
  assert.match(gallery, /newSectionFor === bot\.name/, "the sentinel opens the naming input");
  assert.match(gallery, /Name the new section for/, "the input is labelled");
  assert.doesNotMatch(gallery, /value="New section"/, "the literal junk section option is gone");
});
