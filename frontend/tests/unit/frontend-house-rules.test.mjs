// frontend-house-rules.test.mjs - the whole frontend, not one touched batch.
//
// The other suites scan the files their feature touches. That leaves the rest
// of the tree free to drift: a banned construct could be reintroduced in a
// file no suite reads and nothing would fail. This one sweeps every component
// file for the rules that are already at zero (or fixable to zero) so the
// count can only ratchet down:
//
//   - no `text-[10px]` type (the smallest step is the 11px token scale),
//   - no `window.confirm` (the app uses its own ConfirmDialog),
//   - no suppressed checks (`@ts-ignore`, `@ts-expect-error`, `eslint-disable`).
//
// Raw palette classes, `any` casts and non-null assertions are NOT swept here
// yet - they still have known offenders, and a test that fails on day one for
// pre-existing debt is one people learn to skip. Each gets added here when its
// count reaches zero, which is the ratchet policy this file exists to enforce.
//
// node --test tests/unit/frontend-house-rules.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../src/components/", import.meta.url));
const files = readdirSync(root, { recursive: true })
  .map(String)
  .filter((file) => file.endsWith(".tsx") || file.endsWith(".ts"))
  .map((file) => [file.replace(/\\/g, "/"), readFileSync(join(root, file), "utf8")]);

function assertNoRatchetProblems(problems, rule) {
  assert.deepEqual(problems, [], `${rule}: ${problems.join(", ")}`);
}

test("the sweep reads the whole component tree", () => {
  assert.ok(files.length > 150, `expected the full tree, read ${files.length} files`);
});

test("no 10px type anywhere in the component tree", () => {
  const offenders = files
    .filter(([, source]) => source.includes("text-[10px]"))
    .map(([file]) => file);
  assert.deepEqual(
    offenders,
    [],
    `text-[10px] is banned; use the 11px token scale: ${offenders.join(", ")}`,
  );
});

// Ratchet baseline (2026-12-12): the native confirms still in the tree. Each
// one is a blocking browser dialog that should become ConfirmDialog, but that
// is a per-site UX change with its own review - this test only guarantees the
// count never grows. Remove an entry when its site is converted.
const WINDOW_CONFIRM_BASELINE = {
  "ChatView.tsx": 1,
  "ThreadSidebar.tsx": 1,
  "UpdateControl.tsx": 2,
  "sections/RunsSection.tsx": 1,
  "sections/WarRoomRunsSection.tsx": 1,
};

test("window.confirm never increases beyond the ratchet baseline", () => {
  const problems = [];
  for (const [file, source] of files) {
    const count = (source.match(/window\.confirm/g) ?? []).length;
    if (count === 0) continue;
    const allowed = WINDOW_CONFIRM_BASELINE[file];
    if (allowed === undefined) problems.push(`${file}: ${count} (new file)`);
    else if (count > allowed) problems.push(`${file}: ${count} > baseline ${allowed}`);
  }
  assertNoRatchetProblems(problems, "use ConfirmDialog instead of window.confirm");
});

// Ratchet baseline (2026-12-12): the suppressed checks that already existed,
// all but one `react-hooks/exhaustive-deps` (restructuring those effects is its
// own reviewed change, not a mechanical edit). The count per file may only go
// DOWN: a new suppression, or one more in an existing file, fails here. Remove
// an entry when its last suppression is gone.
const SUPPRESSION_BASELINE = {
  "ChatView.tsx": 5,
  "ConversationGoalPanel.tsx": 1,
  "ErrorBoundary.tsx": 1,
  "sections/DashboardSection.tsx": 2,
  "common/FolderPicker.tsx": 1,
  "sections/KanbanSection.tsx": 6,
  "shell/NotificationsBell.tsx": 1,
  "sections/RunInspectorSection.tsx": 2,
  "sections/RunsSection.tsx": 1,
  "sections/TeamOpsSection.tsx": 6,
  "sections/WorkflowsSection.tsx": 3,
};

test("suppressed checks never increase beyond the ratchet baseline", () => {
  const counts = {};
  for (const [file, source] of files) {
    const count = (source.match(/@ts-ignore|@ts-expect-error|eslint-disable/g) ?? []).length;
    if (count > 0) counts[file] = count;
  }
  const problems = [];
  for (const [file, count] of Object.entries(counts)) {
    const allowed = SUPPRESSION_BASELINE[file];
    if (allowed === undefined) problems.push(`${file}: ${count} (new file)`);
    else if (count > allowed) problems.push(`${file}: ${count} > baseline ${allowed}`);
  }
  assertNoRatchetProblems(problems, "fix the cause instead of suppressing it");
});
