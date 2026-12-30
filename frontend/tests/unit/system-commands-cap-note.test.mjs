// system-commands-cap-note.test.mjs — UX3-18: the commands card headed its
// list with the TOTAL count while rendering at most 40 rows, with no note.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/SystemSection.tsx", import.meta.url),
  "utf8",
);

test("the rendered cap is disclosed beside the full count", () => {
  assert.match(section, /commands\.slice\(0, 40\)/);
  assert.match(section, /commands\.length > 40 && \(/);
  assert.match(
    section,
    /Showing the first 40 of \{commands\.length\} shortcuts\. Search above to narrow the\s+list\./,
  );
  // The heading still reports the real total, not the capped page.
  assert.match(
    section,
    /Shortcut commands \(\$\{commandsLoading \|\| commandsError \? NOT_REPORTED : commands\.length\}\)/,
  );
});
