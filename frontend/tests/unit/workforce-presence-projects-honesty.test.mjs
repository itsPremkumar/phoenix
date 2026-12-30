// The Presence tab's project picker used to do `.catch(() => setProjects([]))`.
// A failed /projects read therefore rendered an empty <select> with no
// explanation — "nobody listed any projects" presented as "there are none".
// It now keeps the reason in its own state and discloses it beside the picker.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const src = readFileSync(
  new URL("../../src/components/sections/WorkforceSection.tsx", import.meta.url),
  "utf8",
);

test("a failed project read is disclosed rather than rendered as an empty picker", () => {
  const body = src.slice(src.indexOf("function PresenceTab"), src.indexOf("function CuratorTab"));
  const sharedRead = src.slice(
    src.indexOf("function useWorkforceProjectOptions"),
    src.indexOf("/** One workspace queue"),
  );
  assert.match(
    sharedRead,
    /const \[projectsError, setProjectsError\] = useState<string \| null>\(null\)/,
  );
  assert.doesNotMatch(sharedRead, /\.catch\(\(\) => setProjects\(\[\]\)\)/);
  assert.match(sharedRead, /setProjectsError\(errMsg\(cause\)\)/);
  assert.match(body, /useWorkforceProjectOptions\(/);
  assert.match(
    body,
    /Projects could not be listed — the empty picker below is not a claim that none exist/,
  );
});

test("a stale focus change cannot publish the previous project list", () => {
  const sharedRead = src.slice(
    src.indexOf("function useWorkforceProjectOptions"),
    src.indexOf("/** One workspace queue"),
  );
  assert.match(sharedRead, /let live = true/);
  assert.match(sharedRead, /projectsReadKey\.current !== key/);
  assert.match(sharedRead, /return \(\) => \{\s*live = false;\s*\}/);
  assert.match(sharedRead, /focusedProjectId, projectsNonce, refreshToken/);
});
