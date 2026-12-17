// kanban-bulk-move.test.mjs — a bulk move must not hide what failed.
//
// KAN-4 / UX-3: the bulk handler wrapped `await move(card, to)` in a
// try/catch, but move() catches its own server failures and resolves, so the
// catch never ran: every card's failure was invisible, and the final
// `setError(failed.length ? … : null)` then cleared the error a failed move had
// just raised. move() now reports each failure through a callback and the
// bulk summary is built from those reports.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const component = readFileSync(
  new URL("../../src/components/sections/KanbanSection.tsx", import.meta.url),
  "utf8",
);
const move = component.slice(component.indexOf("const move = async"), component.indexOf("const loadRecurring"));
const bulkMove = component.slice(
  component.indexOf('aria-label="Bulk move selection"'),
  component.indexOf('aria-label="Bulk set company"'),
);

test("move reports its failures to the caller instead of only painting a banner", () => {
  assert.match(
    move,
    /onFailure\?: \(reason: string\) => void/,
    "a batched caller needs the outcome; the promise resolves either way",
  );
  assert.match(
    move,
    /onFailure\?\.\(reason\)/,
    "the server rejection that sets the banner is also reported",
  );
  assert.match(
    move,
    /if \(reasonFailure\) onFailure\?\.\(reasonFailure\)/,
    "a stage that saved but lost its blocked reason is reported too",
  );
});

test("the bulk move collects every reported failure into its summary", () => {
  assert.match(
    bulkMove,
    /move\(card, to, \(reason\) =>\s*failed\.push\(/,
    "each card's move reports into the bulk summary",
  );
  assert.match(
    bulkMove,
    /failed\.slice\(0, 3\)/,
    "the summary names the cards that failed",
  );
});
