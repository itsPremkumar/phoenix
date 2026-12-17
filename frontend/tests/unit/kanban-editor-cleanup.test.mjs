// kanban-editor-cleanup.test.mjs — the card editor shows each fact once.
//
// UX-14: the deadline was printed twice on one card (meta row and footer).
// UX-15: the same history was rendered twice under different headings and
// fallbacks ("Card timeline" and "History").
// UX-16: two "Depends on" controls with two save models (an immediate
// "Save dependencies" button and the editor field saved by Save task).
//
// The editor is JSX inside KanbanSection, so this pins the shipped source the
// way the other component suites do; the slice is the live modal only (the
// unused legacy CardEditor below it is not rendered).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const component = readFileSync(
  new URL("../../src/components/sections/KanbanSection.tsx", import.meta.url),
  "utf8",
);
const editor = component.slice(
  component.indexOf("{editing && ("),
  component.indexOf("{recurringOpen && ("),
);

test("the deadline is rendered once per card", () => {
  // The card row lives outside the editor modal, so this counts the whole file.
  // The `overdue` helper reads the same field; only the printed date counts.
  const renders = component.match(/new Date\(c\.deadline\)\.toLocaleDateString\(\)/g) ?? [];
  assert.equal(renders.length, 1, `the card printed its deadline ${renders.length} times`);
});

test("the card history is rendered once", () => {
  const renders = editor.match(/\[\.\.\.editing\.history\]/g) ?? [];
  assert.equal(renders.length, 1, `the editor rendered the history ${renders.length} times`);
});

test("there is one Depends-on control, saved by Save task", () => {
  const controls = editor.match(/Depends on/g) ?? [];
  assert.equal(controls.length, 1, `the editor offered ${controls.length} Depends-on controls`);
  assert.doesNotMatch(editor, /Save dependencies/, "a second save model for one field is gone");
});
