// composer-runnable-filter.test.mjs - the "runnable only" toggle cannot
// strand the operator.
//
// The checkbox lives in the slash palette's header. When the filter hid every
// matching row, the palette itself used to unmount - removing the only control
// that could turn the filter back off, so the list stayed empty until the
// draft changed. A source pin is what this can be: the state is the interaction
// of a live registry read with a toggle, and this suite has no browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const composer = readFileSync(
  new URL("../../src/components/Composer.tsx", import.meta.url),
  "utf8",
);

test("the runnable-only filter can never hide its own undo", () => {
  // The checkbox lives inside the palette. Once the filter hides the last row
  // the palette unmounts - so the notice must live OUTSIDE that conditional.
  assert.match(
    composer,
    /\{runnableOnly && suggestions\.length > 0 && visibleSuggestions\.length === 0 && \(/,
    "the notice renders exactly when the filter alone hides every match",
  );
  assert.match(
    composer,
    /hidden\s+by\s+“runnable only”/,
    "the notice must say why nothing is listed",
  );
  assert.match(
    composer,
    /onClick=\{\(\) => setRunnableOnly\(false\)\}/,
    "and it must offer the undo itself, since the checkbox is gone",
  );
  assert.match(composer, /Show them/, "the undo is a named control, not a hint");
});
