import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const helper = await import(moduleUrl("kanban-card-keyboard"));
const component = readFileSync(
  new URL("../../src/components/sections/KanbanSection.tsx", import.meta.url),
  "utf8",
);

function keyEvent(key, { repeat = false } = {}) {
  return {
    key,
    repeat,
    prevented: false,
    preventDefault() {
      this.prevented = true;
    },
  };
}

test("Kanban cards activate on Enter once and leave other keys inert", () => {
  const spacePress = { current: null };
  let activations = 0;

  const enter = keyEvent("Enter");
  helper.handleKanbanCardKeyDown(enter, "card-1", spacePress, () => activations++);
  assert.equal(activations, 1);
  assert.equal(enter.prevented, false);

  helper.handleKanbanCardKeyDown(
    keyEvent("Enter", { repeat: true }),
    "card-1",
    spacePress,
    () => activations++,
  );
  helper.handleKanbanCardKeyDown(keyEvent("ArrowDown"), "card-1", spacePress, () => activations++);
  helper.handleKanbanCardKeyUp(keyEvent("ArrowDown"), "card-1", spacePress, () => activations++);
  assert.equal(activations, 1);
});

test("Space prevents scrolling and activates once on keyup for the pressed card", () => {
  const spacePress = { current: null };
  let activations = 0;

  const down = keyEvent(" ");
  helper.handleKanbanCardKeyDown(down, "card-1", spacePress, () => activations++);
  assert.equal(down.prevented, true);
  assert.equal(activations, 0, "Space does not activate before keyup");

  const repeatedDown = keyEvent(" ", { repeat: true });
  helper.handleKanbanCardKeyDown(repeatedDown, "card-1", spacePress, () => activations++);
  assert.equal(repeatedDown.prevented, true);

  const wrongCardUp = keyEvent(" ");
  helper.handleKanbanCardKeyUp(wrongCardUp, "card-2", spacePress, () => activations++);
  assert.equal(wrongCardUp.prevented, true);
  assert.equal(activations, 0);

  const up = keyEvent(" ");
  helper.handleKanbanCardKeyUp(up, "card-1", spacePress, () => activations++);
  helper.handleKanbanCardKeyUp(keyEvent(" "), "card-1", spacePress, () => activations++);
  assert.equal(up.prevented, true);
  assert.equal(activations, 1);
  assert.equal(spacePress.current, null);
});

// UX-25: the card was a `role="button"` article containing real buttons (the
// select toggle, the company/project filters, the arrows) - nested interactive
// controls inside a button role are invalid ARIA and confusing for assistive
// tech. The card body is now inert and the card's title is the real button that
// opens the editor, so the helper above is no longer glued to a fake button.
test("KanbanSection opens the card from a real button, not a role=button container", () => {
  assert.doesNotMatch(component, /role="button"/);
  assert.doesNotMatch(component, /tabIndex=\{0\}/);
  assert.doesNotMatch(component, /handleKanbanCardKeyDown/);
  assert.doesNotMatch(component, /handleKanbanCardKeyUp/);
  assert.match(
    component,
    /<button\s+type="button"\s+onClick=\{\(event\) => \{\s*event\.stopPropagation\(\);\s*setEditing\(\{ \.\.\.c \}\);/,
    "the title is the keyboard-operable control that opens the card",
  );
});
