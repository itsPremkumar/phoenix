// fe-virtualize.test.mjs - FE-VIRTUALIZE: the four long lists render in windows.
//
// ThreadSidebar's grouped thread list, ConversationList's inbox sections,
// RoomTranscript's timeline and SubagentList's delegated-task rows are all
// virtualized with @tanstack/react-virtual:
//
// - the virtualizer is wired to the growing collection (count) and to an
//   existing scroll element - never a nested scroller;
// - rows are keyed by stable item identity, not by array position;
// - the transcript measures variable-height rows and keeps every row hook
//   (data-message-id, the live region, empty/loading/error states);
// - the inbox keeps its roving keyboard focus working past the mounted window;
// - every a11y role and data-test hook the lists had is still emitted.
//
// The components need a live workspace model and a laid-out browser to render,
// so this is the repo's source-pin style: the JSX wiring is read from the
// shipped modules.
//
// node --test tests/unit/fe-virtualize.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const SIDEBAR = read("../../src/components/ThreadSidebar.tsx");
const LIST = read("../../src/components/messages/ConversationList.tsx");
const TRANSCRIPT = read("../../src/components/messages/RoomTranscript.tsx");
const SUBAGENTS = read("../../src/components/SubagentList.tsx");
const VIRTUALIZED_ROWS = read("../../src/components/VirtualizedRows.tsx");
const SCROLL_PARENT = read("../../src/components/hooks/use-scroll-parent.ts");

const occurrences = (source, pattern) => source.split(pattern).length - 1;

test("long lists use direct or shared virtualizer wiring", () => {
  for (const [name, source] of [
    ["ConversationList.tsx", LIST],
    ["RoomTranscript.tsx", TRANSCRIPT],
  ]) {
    assert.match(
      source,
      /import \{ useVirtualizer \} from "@tanstack\/react-virtual";/,
      `${name} must use the shared virtualizer`,
    );
    assert.match(
      source,
      /getScrollElement: \(\) =>/,
      `${name} must read an existing scroll element`,
    );
    assert.match(
      source,
      /estimateSize: \(\) => [A-Z_]+/,
      `${name} must estimate a row height from a named constant`,
    );
    assert.match(source, /overscan: [A-Z_]+/, `${name} must keep rows mounted around the viewport`);
  }
  assert.match(VIRTUALIZED_ROWS, /import \{ useVirtualizer \} from "@tanstack\/react-virtual";/);
  assert.match(VIRTUALIZED_ROWS, /useVirtualizer\(\{/);
  assert.match(VIRTUALIZED_ROWS, /getScrollElement: \(\) => scrollElement \?\? null/);
  assert.match(VIRTUALIZED_ROWS, /estimateSize,/);
  assert.match(VIRTUALIZED_ROWS, /overscan,/);
  for (const [name, source] of [
    ["ThreadSidebar.tsx", SIDEBAR],
    ["SubagentList.tsx", SUBAGENTS],
  ]) {
    assert.match(
      source,
      /import \{ VirtualizedRows \} from "@\/components\/VirtualizedRows";/,
      `${name} imports the shared row window`,
    );
    assert.match(source, /<VirtualizedRows\b/, `${name} uses the shared row window`);
  }
});

test("each virtualizer counts the collection that actually grows", () => {
  // The count is the full collection - never a slice, a page or a filtered
  // copy - so scrolling can reach every row.
  assert.match(LIST, /count: rows\.length/);
  assert.match(TRANSCRIPT, /count: timeline\.length/);
  assert.match(VIRTUALIZED_ROWS, /count: rows\.length/);
  assert.match(SIDEBAR, /rows=\{rows\}/);
  assert.match(SUBAGENTS, /rows=\{tasks\}/);
});

test("rows are keyed by stable item identity, not array position", () => {
  assert.match(
    SIDEBAR,
    /getItemKey=\{\(index\) => rows\[index\]\?\.thread_id \?\? String\(index\)\}/,
    "a thread keeps its key across reorders",
  );
  assert.match(
    LIST,
    /getItemKey: \(index\) => rows\[index\]\?\.id \?\? String\(index\)/,
    "a conversation keeps its key across reorders",
  );
  assert.match(
    TRANSCRIPT,
    /item\.kind === "poll"\s*\?\s*item\.key\s*:\s*`run-\$\{item\.run\.items\[0\]\?\.id \?\? String\(index\)\}`/,
    "a run is keyed by its first message, so an appended message never renames rows above it",
  );
  assert.match(
    SUBAGENTS,
    /getItemKey=\{\(index\) => tasks\[index\]\?\.id \?\? String\(index\)\}/,
    "a task keeps its key while its status changes",
  );
});

test("no component opens a second scroll region", () => {
  // Each list scrolls the container its parent already owns. The four counts
  // are the pre-virtualization ones: ThreadSidebar's one sidebar scroller,
  // ConversationList's and RoomTranscript's one inbox/transcript scroller, and
  // none in SubagentList (it rides the transcript).
  assert.equal(occurrences(SIDEBAR, "overflow-y-auto"), 1);
  assert.equal(occurrences(LIST, "overflow-y-auto"), 1);
  assert.equal(occurrences(TRANSCRIPT, "overflow-y-auto"), 1);
  assert.equal(occurrences(SUBAGENTS, "overflow-y-auto"), 0);
  // The two lists mounted inside someone else's scroller find it by walking
  // up, rather than assuming it is their immediate parent.
  assert.match(
    VIRTUALIZED_ROWS,
    /import \{ useScrollParent \} from "@\/components\/hooks\/use-scroll-parent"/,
  );
  assert.match(VIRTUALIZED_ROWS, /useScrollParent\(/);
  assert.match(SCROLL_PARENT, /window\.getComputedStyle\(node\)\.overflowY/);
  assert.match(SCROLL_PARENT, /overflowY === "auto"/);
  assert.match(SCROLL_PARENT, /overflowY === "scroll"/);
});

test("the transcript measures variable-height rows and keeps every row hook", () => {
  assert.match(
    TRANSCRIPT,
    /ref=\{rowVirtualizer\.measureElement\}/,
    "a run is one line or a dozen bubbles: mounted rows are measured",
  );
  assert.match(TRANSCRIPT, /data-index=\{virtualRow\.index\}/);
  assert.match(TRANSCRIPT, /data-message-id=\{m\.id\}/);
  assert.match(TRANSCRIPT, /data-message-live/);
  assert.match(TRANSCRIPT, /<output/);
  assert.match(TRANSCRIPT, /title="No messages yet"/);
  assert.match(TRANSCRIPT, /data-message-jump-miss/);
  // The day separator is decided over the whole timeline, not by a running
  // variable that only works while rows render in order.
  assert.match(TRANSCRIPT, /daySeparatorAt\[index\]/);
  assert.doesNotMatch(TRANSCRIPT, /let lastDay/);
});

test("the inbox keeps roving focus working past the mounted window", () => {
  assert.match(
    LIST,
    /data-conv-index=\{virtualRow\.index\}/,
    "each mounted row knows its position in the full list",
  );
  assert.match(
    LIST,
    /\[data-conv-index="\$\{index\}"\] \[data-conv-row\]/,
    "focus is moved by index, not by a DOM position that unmounts",
  );
  assert.match(LIST, /event\.key === "ArrowDown" && index >= last && last < rows\.length - 1/);
  assert.match(LIST, /event\.key === "ArrowUp" && index <= first && first > 0/);
  assert.match(
    LIST,
    /if \(event\.altKey \|\| event\.ctrlKey \|\| event\.metaKey\) return;/,
    "the workspace's Alt+Arrow and the platform's Ctrl+Arrow are left alone",
  );
  // The row button and the section's group semantics are unchanged.
  assert.match(LIST, /data-conv-row/);
  assert.match(LIST, /aria-current=\{isActive \? "true" : undefined\}/);
  assert.match(LIST, /<fieldset/);
  assert.match(LIST, /aria-labelledby=\{sectionHeadingId\(section\.key\)\}/);
});

test("the subagent list keeps its hooks and never renders rows twice", () => {
  assert.match(SUBAGENTS, /data-subagent-count=\{tasks\.length\}/);
  assert.match(SUBAGENTS, /data-subagent-status=\{task\.status\}/);
  // Without a scroll parent every row renders plainly, so the list is never
  // blank just because virtualization could not measure a viewport.
  assert.match(
    VIRTUALIZED_ROWS,
    /if \(scrollElement === null\) \{\s*return <div ref=\{listRef\}>\{rows\.map\(renderRow\)\}<\/div>/,
  );
  assert.match(SUBAGENTS, /rows=\{tasks\}/);
  // The header line is outside the windowed body: it always says how many.
  assert.ok(
    SUBAGENTS.indexOf("data-subagent-count") < SUBAGENTS.indexOf("<VirtualizedRows"),
    "the count header must not be virtualized away",
  );
  assert.match(VIRTUALIZED_ROWS, /virtualizer\.getVirtualItems\(\)\.map/);
});
