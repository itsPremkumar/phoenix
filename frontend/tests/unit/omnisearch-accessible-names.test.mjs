// omnisearch-accessible-names.test.mjs - every control in the omnisearch
// palette has an explicit accessible name.
//
// I-2: opening the palette (Ctrl+K / "Search agents, projects, conversations")
// and typing a query rendered a button whose entire content was an <svg>: the
// clear-search "X". Its accessible name was empty, so a screen reader
// announced just "button". The result rows had the same single point of
// failure - a bot with a blank display name and id, a project with no name, a
// thread without a title - because their names came only from whatever text
// happened to render.
//
// The pin is deliberately blunt: EVERY <button> in the file must carry an
// aria-label, so a new icon-only control cannot be added without one. Explicit
// names on the text-bearing buttons too, so the rule has no exceptions to
// remember.
//
// node --test tests/unit/omnisearch-accessible-names.test.mjs - no server, no
// browser, no DOM shim.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const OMNI = new URL("../../src/components/chat-shell/OmnisearchModal.tsx", import.meta.url);
const source = readFileSync(OMNI, "utf8");
const ast = ts.createSourceFile(
  "OmnisearchModal.tsx",
  source,
  ts.ScriptTarget.Latest,
  true,
  ts.ScriptKind.TSX,
);

/** Every JSX <button> element in the file, in source order. */
function buttonElements() {
  const found = [];
  const visit = (node) => {
    if (ts.isJsxElement(node) && node.openingElement.tagName.getText(ast) === "button") {
      found.push(node);
    }
    ts.forEachChild(node, visit);
  };
  visit(ast);
  return found;
}

const buttonOpenings = () => buttonElements().map((element) => element.openingElement);

const attr = (opening, name) =>
  opening.attributes.properties.find(
    (property) => ts.isJsxAttribute(property) && property.name.getText(ast) === name,
  );

/** Whether any JSX element inside `node` carries `aria-hidden`. */
function hasHiddenDescendant(node) {
  let hidden = false;
  const visit = (child) => {
    if (ts.isJsxElement(child) || ts.isJsxSelfClosingElement(child)) {
      const opening = ts.isJsxElement(child) ? child.openingElement : child;
      if (attr(opening, "aria-hidden")) hidden = true;
    }
    ts.forEachChild(child, visit);
  };
  ts.forEachChild(node, visit);
  return hidden;
}

test("every omnisearch button carries an explicit aria-label", () => {
  const buttons = buttonOpenings();
  assert.equal(
    buttons.length,
    4,
    "shared action and result rows keep their button markup in one place each",
  );
  assert.equal(
    (source.match(/<QuickAction\b/g) || []).length,
    3,
    "all three quick actions use the shared button owner",
  );
  assert.equal(
    (source.match(/<ResultRow\b/g) || []).length,
    3,
    "all three result kinds use the shared button owner",
  );
  assert.match(source, /function QuickAction[\s\S]*?aria-label=\{label\}/);
  assert.match(source, /function ResultRow[\s\S]*?aria-label=\{label\}/);
  for (const button of buttons) {
    const label = attr(button, "aria-label");
    assert.ok(
      label,
      `button at line ${ast.getLineAndCharacterOfPosition(button.getStart(ast)).line + 1} has no aria-label`,
    );
    const value = label.initializer?.getText(ast) ?? "";
    assert.notEqual(value, '""', "an empty aria-label is the same defect spelled differently");
    assert.match(value, /\S/, "an aria-label must contain a name");
  }
});

test("the icon-only clear control is named, and its icon is not exposed", () => {
  const clear = buttonElements().find((element) => {
    const label = attr(element.openingElement, "aria-label");
    return label && /Clear search/.test(label.initializer?.getText(ast) ?? "");
  });
  assert.ok(clear, 'the clear-search button is labelled "Clear search"');
  assert.ok(hasHiddenDescendant(clear), "the X icon is decorative: the button already has a name");
});

test("result buttons fall through to an identifier, never to an empty name", () => {
  // The three result kinds share one helper, so a blank display name cannot
  // produce a nameless row again.
  const resultRows = [];
  const visit = (node) => {
    if (ts.isJsxElement(node) && node.openingElement.tagName.getText(ast) === "ResultRow") {
      resultRows.push(node.openingElement);
    }
    ts.forEachChild(node, visit);
  };
  visit(ast);
  for (const phrase of ["Switch to agent", "Scope workspace to", "Open conversation"]) {
    const row = resultRows.find((opening) => {
      const label = attr(opening, "label");
      return label && (label.initializer?.getText(ast) ?? "").includes(phrase);
    });
    assert.ok(row, `a result row is named "${phrase} ..."`);
    const value = attr(row, "label").initializer?.getText(ast) ?? "";
    assert.match(value, /firstLabel\(/, `${phrase} falls back through firstLabel()`);
    assert.match(value, /\|\|\s*"/, `${phrase} ends in a stated placeholder`);
  }
});
