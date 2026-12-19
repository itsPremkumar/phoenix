// focus-trap-autofocus.test.mjs - where focus lands when an overlay opens.
//
// WHY THIS EXISTS. The trap focused the first keyboard stop. In a modal that
// stop is the header Close (✕): the dialog opened with focus on a dismiss
// control, so the operator's first keystrokes did nothing and Enter closed the
// thing they had just opened. The priority - explicit marker, then the first
// form field, then the panel - is a pure decision (`pickAutofocusTarget`), so
// it is tested as one instead of through a browser the unit suite does not
// have. The DOM plumbing around it (visibility filtering, tabindex fallback)
// stays pinned in design-overlays.test.mjs.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

// a11y.ts imports the three hooks at module scope; the real React package
// resolves them, and nothing in this test renders a component.
const a11yCode = ts
  .transpileModule(read("../../src/lib/a11y.ts"), {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
    },
  })
  .outputText.replace(/from\s+"react"/, `from "${resolveUrl("react")}"`);

const { pickAutofocusTarget } = await import(dataUrl(a11yCode));

const CLOSE = { tagName: "BUTTON" };
const TEXT_INPUT = { tagName: "INPUT" };
const NOTES = { tagName: "TEXTAREA" };
const PICKER = { tagName: "SELECT" };
const PANEL = { tagName: "DIV" };

test("an explicit data-autofocus marker wins over every other stop", () => {
  // The marker is the escape hatch for a dialog whose first field is not the
  // one the operator came for (a destructive confirm, a search palette).
  assert.equal(pickAutofocusTarget(CLOSE, [CLOSE, TEXT_INPUT], PANEL), CLOSE);
});

test("without a marker, the first form field is chosen, not the header Close", () => {
  // This is the regression: stops[0] is the ✕ button.
  assert.equal(pickAutofocusTarget(null, [CLOSE, TEXT_INPUT, NOTES], PANEL), TEXT_INPUT);
  assert.equal(pickAutofocusTarget(null, [CLOSE, NOTES, TEXT_INPUT], PANEL), NOTES);
  assert.equal(pickAutofocusTarget(null, [CLOSE, PICKER], PANEL), PICKER);
});

test("a panel with no form field gets focus itself, so Tab still enters the content", () => {
  // A dialog made only of buttons (a confirm, an action sheet) must not strand
  // focus on the Close control; the panel is the neutral landing spot.
  assert.equal(pickAutofocusTarget(null, [CLOSE], PANEL), PANEL);
  assert.equal(pickAutofocusTarget(null, [], PANEL), PANEL);
});

test("the trap makes the panel focusable before falling back to it", () => {
  // `panel.focus()` on a plain div is a no-op without a tabindex; the hook has
  // to set one first, and it must not overwrite a caller's own value.
  const source = read("../../src/lib/a11y.ts");
  assert.match(
    source,
    /if \(target === panel && !panel\.hasAttribute\("tabindex"\)\) \{\s*panel\.setAttribute\("tabindex", "-1"\);/,
    "the panel fallback must set tabindex=-1 when the panel has none",
  );
});
