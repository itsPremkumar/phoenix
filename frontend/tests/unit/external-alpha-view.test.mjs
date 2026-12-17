// external-alpha-view.test.mjs — the five places a workspace view must appear.
//
// A view that is not reachable from the view registry is dead code, so this
// pins every registration point. It also pins the two rules that make a new tab
// render correctly: exactly one WORKSPACE_TABS entry (the primary row and the
// More Views dropdown both derive from that array, so a duplicate renders the
// tab twice), and a category that has a dropdown heading.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

const nav = read("../../src/components/NavTabs.tsx");
const views = read("../../src/lib/workspace-view.ts");
const chatView = read("../../src/components/chat/WorkspaceSections.tsx");
const section = read("../../src/components/sections/ExternalAlphaSection.tsx");

/** Wave 7.1: registry entries in lib/workspace-view.ts (see
 *  workspace-view-registry.test.mjs) replace the NavTabs hand lists. */
const registryBlock = views.slice(
  views.indexOf("export const VIEW_REGISTRY"),
  views.indexOf("] as const"),
);
const entryChunk = (id) => {
  const m = registryBlock.match(new RegExp(`\\bid: "${id}",([\\s\\S]*?)(?=\\bid: "[a-z][a-z-]*",|\\s*$)`));
  return m?.[1] ?? "";
};

test("external-alpha is in the workspace-view union", () => {
  // The union is the registry now; NavTabs re-exports the type from it.
  assert.match(views, /\bid: "external-alpha",/);
  assert.doesNotMatch(nav, /export type WorkspaceView =/);
});

test("external-alpha is in WORKSPACE_VIEW_IDS", () => {
  // WORKSPACE_VIEW_IDS derives from the registry ids.
  assert.match(views, /"external-alpha"/);
});

test("the tab is registered exactly once in WORKSPACE_TABS", () => {
  // Both the primary row and the "More Views" dropdown derive from the one
  // registry, so a second entry would render the tab twice.
  const entries = registryBlock.match(/\bid: "external-alpha",/g) ?? [];
  assert.equal(
    entries.length,
    1,
    `expected exactly one registry entry, found ${entries.length}`,
  );
});

test("the tab declares a collaboration category that has a dropdown heading", () => {
  // The historical `deliberation` bug: a tab whose category had no heading in
  // SECONDARY_GROUPS was unreachable from the dropdown.
  assert.match(entryChunk("external-alpha"), /category: "collaboration"/);
  assert.match(
    nav,
    /\{ category: "collaboration", heading: "Collaboration & Team" \}/,
  );
});

test("the section is loaded on demand", () => {
  // `next/dynamic`, not `React.lazy`: a lazy section cannot be server-rendered,
  // so the server shipped the Suspense fallback and React discarded the whole
  // server tree on hydration. Both forms are on-demand loads. ChatView wraps
  // every registry loader in `dynamic(...)`; the loader path itself now
  // lives on the registry entry.
  assert.match(
    views,
    /import\("@\/components\/sections\/ExternalAlphaSection"\)\.then\(\(m\) => \(\{ default: m\.ExternalAlphaSection \}\)\)/,
  );
  assert.match(chatView, /dynamic\(entry\.load/);
});

test("the view has a render branch", () => {
  // No-prop views render through ChatView's generic registry branch.
  assert.match(chatView, /VIEW_REGISTRY/);
  assert.match(chatView, /SECTION_COMPONENTS\[view\]/);
  assert.match(chatView, /<RegistrySection id=\{view\} \/>/);
});

test("the tab is labelled for the cross-installation surface", () => {
  assert.match(entryChunk("external-alpha"), /label: "External Phoenix"/);
});

test("the section is exported both ways ChatView consumes it", () => {
  assert.match(section, /export function ExternalAlphaSection\(\{\s*chatOnly = false\s*}/);
  assert.match(section, /export default ExternalAlphaSection/);
});

test("the section has every sub-tab", () => {
  for (const tab of [
    "overview",
    "conversations",
    "search",
    "timeline",
    "forensics",
  ]) {
    assert.match(section, new RegExp(`id: "${tab}"`));
  }
});

// ── the page structure: one header, explicit tabs, labelled panels ─────────

test("the page opens with the shared PageHeader and PageTabs patterns", () => {
  assert.match(
    section,
    /import\s*\{[^}]*PageHeader[^}]*\}\s*from\s*"@\/components\/patterns"/,
  );
  assert.match(
    section,
    /import\s*\{[^}]*PageTabs[^}]*\}\s*from\s*"@\/components\/patterns"/,
  );
  assert.match(section, /<PageHeader\b/);
  assert.match(section, /title="External Phoenix"/);
  assert.match(section, /<PageTabs\b/);
  assert.match(section, /aria-label="External Phoenix domains"/);
  // The existing refresh/export controls live in the header actions.
  assert.match(section, /title="Re-read from the Gateway"/);
  assert.match(section, /title="Download the full transcript as JSON"/);
});

test("every domain renders a tabpanel labelled by the same tab table", () => {
  // PageTabs emits no DOM ids, so the panel is named by its tab's label and
  // both sides read the one SUB_TABS table.
  assert.match(section, /role="tabpanel"/);
  assert.match(section, /aria-label=\{tabLabel\(id\)\}/);
  for (const tab of [
    "overview",
    "conversations",
    "search",
    "timeline",
    "forensics",
  ]) {
    assert.match(section, new RegExp(`<TabPanel id="${tab}"`));
  }
});

test("Phoenix Link stays mounted on the page, not buried in a tab", () => {
  // It is the single home for external messaging, so it must remain prominent.
  assert.match(section, /<PhoenixLinkPanel \/>/);
});

// ── the advanced surface ───────────────────────────────────────────────────

test("search and analytics are wired to the Gateway, not faked locally", () => {
  assert.match(section, /searchTranscripts/);
  assert.match(section, /getTranscriptAnalytics/);
});

test("a search miss is not presented as proof nothing was sent", () => {
  // Retention prunes history, so "no results" has at least two causes and the UI
  // must not pick the reassuring one.
  assert.match(section, /not proof the message was never sent/);
});

test("search quality is named rather than implied", () => {
  // Ranked FTS and a substring scan are different; calling both "search" would
  // overstate the fallback.
  assert.match(section, /ranked full-text/);
  assert.match(section, /substring scan/);
});

test("the behaviour-trace empty state keeps the Gateway's caveat", () => {
  // An empty trace list means "the writer emitted none", not "nothing happened".
  assert.match(section, /hint=\{data\.note\}/);
  assert.match(section, /No behaviour traces recorded/);
});

test("an unavailable full-text index is stated, not silently degraded", () => {
  // The notice used to call this a "Python build" with "no FTS5": the runtime
  // is the Rust Gateway and the store is SurrealDB, so the copy names neither.
  assert.match(section, /no full-text index/);
  assert.match(section, /analytics\.fts_available/);
  assert.doesNotMatch(section, /Python build|FTS5/);
});

test("the off-stream badge says what actually polls", () => {
  // Only the conversation index re-reads every 10 s. Events and transcripts do
  // not update without the live stream, so "Polling every 10s" claimed more
  // than the code does.
  assert.match(section, /Index polls every 10s/);
  assert.match(section, /only the conversation index re-reads/);
  assert.doesNotMatch(section, /Polling every 10s/);
});

test("analytics numbers are server-measured, not summed client-side", () => {
  // Rendering a locally-counted total would let a partial page look complete.
  assert.match(section, /analytics\.totals\.messages/);
});

// ── honesty guarantees the tab must not lose ────────────────────────────────

test("peer text is never injected as HTML", () => {
  // Peer text is untrusted remote data. Raw-HTML injection here would hand
  // another installation script execution in this operator's browser. Built
  // dynamically so the guard's own comment naming the risk cannot satisfy it.
  const sink = ["dangerously", "SetInnerHTML"].join("");
  assert.ok(
    !section.includes(sink),
    `ExternalAlphaSection must not use ${sink}`,
  );
  assert.ok(
    !section.includes("<iframe"),
    "ExternalAlphaSection must not embed peer content in a frame",
  );
});

test("the two sides are labelled distinctly", () => {
  assert.match(section, /transcriptRoleLabel/);
});

test("an off peer plane is distinguished from an empty transcript", () => {
  // enabled===false must be stated, because the plane defaults OFF and an
  // empty list would otherwise read as "no peers exist".
  assert.match(section, /enabled === false/);
  assert.match(section, /disabled on this installation/);
});

test("truncation is rendered rather than silently trimmed", () => {
  assert.match(section, /transcript\.truncated/);
  assert.match(section, /events_truncated/);
});

test("empty states state what they are not proof of", () => {
  const empties = section.match(/<EmptyState[^>]*hint="([^"]*)"/g) ?? [];
  assert.ok(
    empties.length >= 3,
    `expected several empty states, found ${empties.length}`,
  );
  assert.ok(
    section.includes("not proof"),
    "an empty state must say what it does not prove",
  );
});

test("the live stream is torn down on unmount", () => {
  // A leaked SSE reader holds a Gateway connection open, after which the
  // server-side queue drops events for this client.
  assert.match(section, /return \(\) => \{\s*unsubscribe\(\)/);
  assert.match(section, /subscribePeerEvents/);
});
