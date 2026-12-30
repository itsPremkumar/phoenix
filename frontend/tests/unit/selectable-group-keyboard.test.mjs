// selectable-group-keyboard.test.mjs — UX3-23: a radiogroup is one tab stop
// with arrow-key navigation, not a pile of radio buttons that are all tabbable
// and answer no keys.
//
// The real `ui.tsx` is transpiled and imported, the group is rendered through
// `react-dom/server`'s element model (no DOM is needed: the group is a function
// of its children), and the key handler is invoked with a fabricated event.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const OUT_DIR = join(tmpdir(), `selectable-group-${process.pid}`);
mkdirSync(OUT_DIR, { recursive: true });

const a11yUrl = `data:text/javascript;charset=utf-8,${encodeURIComponent(
  "export function useFocusTrap() {} export function useScrollLock() {}",
)}`;
// ui.tsx renders the shared tab pill from primitives/Tabs; this suite only
// drives SelectableGroup, so the import only has to resolve.
const tabsUrl = `data:text/javascript;charset=utf-8,${encodeURIComponent(
  "export const TAB_FOCUS = ''; export const TAB_DISABLED = ''; export function TabCount(props) { return props.count; }",
)}`;
const specifiers = {
  react: resolveUrl("react"),
  "react/jsx-runtime": resolveUrl("react/jsx-runtime"),
  "@/lib/a11y": a11yUrl,
  "./primitives/Tabs": tabsUrl,
};

let code = ts.transpileModule(read("../../src/components/ui.tsx"), {
  compilerOptions: {
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.ESNext,
    jsx: ts.JsxEmit.ReactJSX,
  },
}).outputText;
for (const [from, to] of Object.entries(specifiers)) {
  code = code.replace(
    new RegExp(`(from\\s+)"${from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}"`, "g"),
    `$1"${to}"`,
  );
}
const outPath = join(OUT_DIR, "ui.mjs");
writeFileSync(outPath, code, "utf8");
const ui = await import(pathToFileURL(outPath).href);
const { createElement } = await import(resolveUrl("react"));

const card = (label, selected = false) =>
  createElement(ui.SelectableCard, { key: label, selected, onSelect() {}, children: label });

test("the group has exactly one tab stop: the checked card", () => {
  const render = (children) => ui.SelectableGroup({ label: "choices", children });
  const none = render([card("A"), card("B"), card("C")]);
  assert.deepEqual(
    none.props.children.map((child) => child.props.tabIndex),
    [0, -1, -1],
    "with nothing checked the first card is the stop",
  );
  const checked = render([card("A"), card("B", true), card("C")]);
  assert.deepEqual(
    checked.props.children.map((child) => child.props.tabIndex),
    [-1, 0, -1],
    "the checked card is the group's stop",
  );
  // The role is still the radiogroup the cards are announced in.
  assert.equal(none.props.role, "radiogroup");
  assert.equal(none.props["aria-label"], "choices");
});

test("arrow keys move focus and activate through the card's own handler", () => {
  const group = ui.SelectableGroup({
    label: "choices",
    children: [card("A"), card("B"), card("C")],
  });
  const calls = [];
  const radios = ["A", "B", "C"].map((label) => ({
    label,
    focused: false,
    focus() {
      this.focused = true;
    },
    click() {
      calls.push(`click:${label}`);
    },
  }));
  let prevented = 0;
  const press = (key, target = radios[0]) =>
    group.props.onKeyDown({
      key,
      target,
      currentTarget: { querySelectorAll: () => radios },
      preventDefault: () => {
        prevented += 1;
      },
    });

  press("ArrowRight");
  assert.equal(prevented, 1);
  assert.equal(radios[1].focused, true);
  assert.deepEqual(calls, ["click:B"], "moving selects the next radio, as a native group does");

  press("ArrowLeft", radios[1]);
  assert.equal(radios[0].focused, true);
  assert.deepEqual(calls, ["click:B", "click:A"]);

  press("End");
  assert.equal(radios[2].focused, true);
  press("Home", radios[2]);
  assert.equal(radios[0].focused, true);

  // A key the group does not answer is left to the page.
  prevented = 0;
  press("Tab");
  assert.equal(prevented, 0);
});

test("nextRadioIndex wraps, handles the ends, and invents nothing", () => {
  assert.equal(ui.nextRadioIndex("ArrowRight", 2, 3), 0, "right wraps");
  assert.equal(ui.nextRadioIndex("ArrowLeft", 0, 3), 2, "left wraps");
  assert.equal(ui.nextRadioIndex("ArrowDown", -1, 3), 0, "no current radio goes to the first");
  assert.equal(ui.nextRadioIndex("Home", 2, 3), 0);
  assert.equal(ui.nextRadioIndex("End", 0, 3), 2);
  assert.equal(ui.nextRadioIndex("Enter", 1, 3), null);
  assert.equal(ui.nextRadioIndex("ArrowRight", 0, 0), null, "an empty group has nowhere to go");
});
