// protocols-view.test.mjs — source pins for the Protocols page's read/write split.
//
// Two defects lived here and both were the same shape: a keystroke or a failed
// write was allowed to disturb state that belonged to a read.
//
//  - The thread-id field fired a roster read on every keystroke with no stale
//    guard, so a slow answer for an old id could overwrite a newer one.
//  - A failed card registration wrote into the registry read's `error`, which
//    replaced a successfully-read card list with the write's failure.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/ProtocolsSection.tsx", import.meta.url),
  "utf8",
);

test("typing a thread id debounces the roster read and drops stale answers", () => {
  // One generation counter per read: only the newest answer may paint.
  assert.match(section, /const rosterReadRef = useRef\(0\);/);
  assert.match(section, /const read = \+\+rosterReadRef\.current;/);
  assert.match(section, /if \(read !== rosterReadRef\.current\) return;/);
  // A pause, not every keystroke, is what triggers the read.
  assert.match(
    section,
    /const timer = window\.setTimeout\(\(\) => \{\s*void loadRoster\(\);\s*\}, 350\);/,
  );
  assert.match(section, /return \(\) => window\.clearTimeout\(timer\);/);
});

test("a failed card registration does not replace the registry list", () => {
  assert.match(
    section,
    /const \[registerError, setRegisterError\] = useState<string \| null>\(null\);/,
  );
  const registerBody = section.slice(
    section.indexOf("const registerCard = async"),
    section.indexOf("const delegate = async"),
  );
  assert.ok(registerBody.length > 0, "the register handler is present");
  assert.match(registerBody, /setRegisterError\(errMsg\(e\)\)/);
  // The registry read's `error` belongs to the read, not to this write.
  assert.doesNotMatch(registerBody, /setError\(/);
  assert.match(
    section,
    /<ErrorBox message=\{`Registration failed: \$\{registerError\}`\}/,
  );
});

test("the task id field debounces both task-scoped reads and drops stale pairs", () => {
  // Deliveries and incidents answer for the same id, so they share one
  // generation: a late pair from an older id must not repaint the ledger.
  assert.match(section, /const taskReadRef = useRef\(0\);/);
  assert.match(section, /const read = \+\+taskReadRef\.current;/);
  assert.match(section, /if \(read !== taskReadRef\.current\) return;/);
  assert.match(section, /const \[nextDeliveries, nextIncidents\] = await Promise\.allSettled\(\[/);
  assert.match(
    section,
    /const timer = window\.setTimeout\(\(\) => \{\s*void readTask\(\);\s*\}, 350\);/,
  );
  // The explicit Load button and the error retries still read immediately.
  assert.match(section, /onRetry=\{\(\) => void readTask\(\)\}/);
});
