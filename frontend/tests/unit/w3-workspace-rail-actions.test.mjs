// W3 - the workspace rail's conversation rows, and the sidebar's destructive
// "Erase local history" affordance.
//
// The rail used to list conversations with a pin action only. Project-nested
// rows had no actions at all, and the erase control's scope ("this computer,
// not the server") was only implied by a tooltip. These pins hold the new
// contract:
//
//   - one row component for standalone and project-nested rows;
//   - Rename and Delete because the Gateway serves PATCH and DELETE on
//     /api/threads/{thread_id} - and NO Archive item, because there is no
//     thread archive route to back one;
//   - every control named, and delete behind a confirmation;
//   - an empty list explains how to start, a failed read says it failed and
//     offers Retry.
//
// node --test tests/unit/w3-workspace-rail-actions.test.mjs - no server.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");
const rail = read("../../src/components/chat-shell/BotWorkspaceRail.tsx");
const sidebar = read("../../src/components/ThreadSidebar.tsx");
const threadsExt = read("../../src/lib/threads-ext.ts");
const manifest = JSON.parse(read("../../../qa/endpoint-manifest.json"));

const flat = (text) => text.replace(/\s+/g, " ").trim();
const stripComments = (source) =>
  source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
const railCode = stripComments(rail);
const threadsExtCode = stripComments(threadsExt);

/** The shared row component, from its declaration to the next component. */
const rowComponent = rail.slice(
  rail.indexOf("function ThreadRow("),
  rail.indexOf("function ThreadListFailure("),
);

// --------------------------------------------------------- what the API serves

test("the row offers exactly the thread actions the Gateway serves", () => {
  const routes = manifest.endpoints
    .filter((endpoint) => endpoint.path.startsWith("/api/threads/"))
    .map((endpoint) => `${endpoint.method} ${endpoint.path}`);

  assert.ok(
    routes.includes("PATCH /api/threads/{thread_id}"),
    "rename needs the PATCH route",
  );
  assert.ok(
    routes.includes("DELETE /api/threads/{thread_id}"),
    "delete needs the DELETE route",
  );
  // Archive exists for bots, companies and projects - not for threads. The
  // manifest is the authority, so an Archive menu item would be a control with
  // no route behind it.
  const threadArchive = manifest.endpoints.filter(
    (endpoint) =>
      endpoint.path.startsWith("/api/threads/") &&
      /archive/.test(endpoint.path) &&
      !/artifacts/.test(endpoint.path),
  );
  assert.deepEqual(
    threadArchive,
    [],
    "a thread archive route appeared: the row may offer Archive again",
  );
  assert.doesNotMatch(
    railCode,
    /archiveThread|\/archive\b/i,
    "the row must not call an archive route that does not exist",
  );
});

test("both conversation lists share the one corrected thread rename client", () => {
  // `patch_thread` reads the top-level `title`; a `metadata.title` body is
  // ignored while the server still answers updated:true.
  assert.match(
    threadsExtCode,
    /await send\(`\/threads\/\$\{encodeURIComponent\(threadId\)\}`, "PATCH", \{ title \}\)/,
    "the shared thread client must PATCH the top-level title field",
  );
  assert.doesNotMatch(
    threadsExtCode,
    /metadata:\s*\{\s*title\s*\}/,
    "metadata.title is ignored by the current PATCH handler",
  );
  assert.match(rail, /import\s*\{[^}]*renameThread[^}]*\}\s*from "@\/lib\/threads-ext"/s);
  assert.match(railCode, /await renameThread\(thread\.thread_id, next\)/);
  assert.match(
    sidebar,
    /await renameThread\(renaming\.id, renaming\.title\.trim\(\)\)/,
  );
});

// ------------------------------------------------------------- row consistency

test("standalone and project-nested rows render the one row component", () => {
  const standaloneAt = rail.indexOf("visibleStandalone.map");
  const projectAt = rail.indexOf("projThreads.map");
  assert.notEqual(standaloneAt, -1, "the standalone rows must stay");
  assert.notEqual(projectAt, -1, "the project-nested rows must stay");

  assert.match(
    rail.slice(standaloneAt, standaloneAt + 3000),
    /<ThreadRow/,
    "the standalone list must use the shared row",
  );
  assert.match(
    rail.slice(projectAt, projectAt + 2000),
    /<ThreadRow/,
    "the project-nested list must use the shared row",
  );
  assert.equal(
    (rail.match(/<ThreadRow\b/g) ?? []).length,
    2,
    "exactly the two conversation lists, so a third copy cannot drift",
  );
});

test("the shared row names every icon-only control", () => {
  assert.match(
    rowComponent,
    /aria-haspopup="dialog"/,
    "the actions trigger must announce that it opens a dialog",
  );
  assert.match(rowComponent, /aria-expanded=\{menuOpen\}/);
  assert.match(
    rowComponent,
    /aria-label=\{`Conversation actions for \$\{displayTitle\}`\}/,
    "the overflow trigger must name the conversation it acts on",
  );
  assert.match(
    rowComponent,
    /aria-pressed=\{pinned\}/,
    "the pin control must expose its state",
  );
  assert.match(
    rowComponent,
    /aria-label=\{`\$\{pinned \? "Unpin" : "Pin"\} \$\{displayTitle\}`\}/,
    "the pin control must name the conversation and the action",
  );
});

test("the row actions are a labelled dialog with a labelled rename field", () => {
  // The panel holds ordinary buttons, so it must not claim role="menu": that
  // role promises an APG arrow-key model nothing here implements.
  assert.match(rowComponent, /<dialog/);
  assert.doesNotMatch(rowComponent, /role="menu"/);
  assert.doesNotMatch(rowComponent, /role="menuitem"/);
  assert.match(rowComponent, /aria-label=\{`Actions for \$\{displayTitle\}`\}/);
  assert.match(rowComponent, /htmlFor=\{renameInputId\}/);
  assert.match(rowComponent, /id=\{renameInputId\}/);
  assert.match(
    rowComponent,
    /event\.key === "Escape"/,
    "Escape must leave the rename field",
  );
});

test("delete is confirmed before it removes history", () => {
  assert.match(rowComponent, /<ConfirmDialog/);
  assert.match(rowComponent, /title="Delete conversation\?"/);
  assert.match(rowComponent, /destructive/);
  assert.match(
    rowComponent,
    /await deleteThread\(thread\.thread_id\)/,
    "the confirmation must call the served DELETE",
  );
});

// ------------------------------------------- empty is not the same as unreadable

test("an empty conversation list explains how to start one", () => {
  assert.match(
    flat(rail),
    /No standalone chats with \{currentBotDisplayName\} yet\. Use the \+ above or New Conversation to start one\./,
  );
});

test("an unreadable list says it failed and offers Retry, never 'empty'", () => {
  assert.match(
    rail,
    /const \{ threadsError, threadsLoading, onRetryThreads \} = useContext\(/,
    "the rail cannot tell a failed read from an empty one by itself",
  );
  assert.match(flat(rail), /Conversations could not be read\. \{props\.message\}/);
  assert.match(flat(rail), /onRetry=\{onRetryThreads\}/);
  // The owner supplies the failure state and the retry.
  assert.match(sidebar, /<ThreadRowActionsContext\.Provider/);
  assert.match(sidebar, /threadsError,/);
  assert.match(sidebar, /threadsLoading,/);
  assert.match(sidebar, /onRetryThreads: onThreadsChanged/);
  // The legacy list keeps the same distinction.
  assert.match(sidebar, /Conversations could not be read\. \{threadsError\}/);
});

// --------------------------------------------------- destructive affordance

test("erase local history names its scope and still confirms", () => {
  assert.match(sidebar, /Erase local history/, "the control keeps its name");
  assert.match(
    sidebar,
    /this computer only/,
    "the visible label must scope the control to this machine",
  );
  assert.match(
    sidebar,
    /This removes the chat archive saved in this browser on this computer only\./,
  );
  assert.match(
    sidebar,
    /server copies of your conversations are kept/i,
    "the confirmation must say the server copy survives",
  );
  assert.match(sidebar, /onClick=\{\(\) => setEraseOpen\(true\)\}/);
  assert.match(sidebar, /\{eraseOpen && \(/);
  assert.match(sidebar, /<ConfirmDialog/);
});
