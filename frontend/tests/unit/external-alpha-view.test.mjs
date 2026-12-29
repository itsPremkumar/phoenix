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
import ts from "@typescript/typescript6";
import { requireStub } from "../support/transitive-import-stubs.mjs";

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

const nav = read("../../src/components/NavTabs.tsx");
const views = read("../../src/lib/workspace-view.ts");
const sectionLoaders = read("../../src/lib/workspace-registry.ts");
const chatView = read("../../src/components/chat/WorkspaceSections.tsx");
const section = read("../../src/components/sections/ExternalAlphaSection.tsx");
const sharedPanel = read("../../src/components/sections/SectionTabPanel.tsx");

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
  // lives in the section registry.
  assert.match(
    sectionLoaders,
    /import\("@\/components\/sections\/ExternalAlphaSection"\)\.then\(\(m\) => \(\{ default: m\.ExternalAlphaSection \}\)\)/,
  );
  assert.match(chatView, /SECTION_LOADERS\[entry\.id\]/);
  assert.match(chatView, /dynamic\(load/);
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

test("the section is exported as the named binding the registry loader uses", () => {
  assert.match(section, /export function ExternalAlphaSection\(\{\s*chatOnly = false\s*}/);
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
  assert.match(section, /import \{ SectionTabPanel \} from "@\/components\/sections\/SectionTabPanel"/);
  assert.match(sharedPanel, /role="tabpanel"/);
  assert.match(sharedPanel, /aria-label=\{props\.label\}/);
  for (const tab of [
    "overview",
    "conversations",
    "search",
    "timeline",
    "forensics",
  ]) {
    assert.ok(section.includes(`<SectionTabPanel label={tabLabel("${tab}")}`));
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
  // The search route has no FTS flag; it states its own bound in `scan`.
  // The UI must print that verbatim rather than calling the match "ranked".
  assert.match(section, /searchResults\.scan/);
  assert.match(section, /Search is bounded/);
  assert.doesNotMatch(section, /ranked full-text/);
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

test("the events panel says what it really reads", () => {
  // /peer-network/events is a JSON snapshot, not a stream: the copy must not
  // claim a live stream, and only the index polls on its own.
  assert.match(section, /Snapshot only/);
  assert.match(section, /Re-reading every 10s/);
  assert.match(section, /not a stream/);
  assert.doesNotMatch(section, /Streaming/);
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

test("the events poll is torn down on unmount", () => {
  // The events route is a snapshot, so the live control is an interval, not an
  // SSE reader; the interval must be cleared when the tab unmounts or stops.
  // The teardown now belongs to followVisibility (which clears the interval in
  // a hidden window too), so the effect must return it.
  assert.match(section, /listPeerEvents/);
  assert.match(section, /return followVisibility\(\s*\(\) => window\.setInterval/);
  assert.doesNotMatch(section, /subscribePeerEvents/);
});

test("search hits render the route's fields, not a full transcript entry", () => {
  assert.match(section, /searchResults\.hits\.map/);
  assert.match(section, /hit\.text/);
  assert.match(section, /hit\.peer_id/);
  assert.doesNotMatch(section, /searchResults\.entries/);
  // The route reads only q and limit; offering scoping it ignores would lie.
  assert.doesNotMatch(section, /searchDirection/);
  assert.doesNotMatch(section, /Scoped to the selected conversation/);
});

test("a new search clears the previous hits and only the newest answer may land", () => {
  // The results panel renders whatever `searchResults` holds. Keeping the
  // previous query's hits while the next search runs - or after it fails -
  // shows an answer to a question that was not asked, and a late answer for an
  // older query must not overwrite the newest one either.
  const start = section.indexOf("const runSearch = useCallback(");
  const run = section.slice(start, section.indexOf("useEffect(", start));
  assert.match(run, /const generation = \+\+searchGeneration\.current/);
  assert.ok(
    run.indexOf("setSearchResults(null)") < run.indexOf("await searchTranscripts("),
    "the old hits are cleared before the new read starts",
  );
  assert.match(
    run,
    /searchGeneration\.current !== generation/,
    "a stale answer or failure must not write state",
  );
  assert.match(section, /import \{[^}]*useRef[^}]*\} from "react"/);
});

test("the index row shows the fields the route sends", () => {
  assert.match(section, /entry\.conversation_id/);
  assert.match(section, /entry\.peer_id/);
  assert.match(section, /entry\.messages/);
  assert.match(section, /entry\.updated_at/);
  assert.doesNotMatch(section, /entry\.counts\./);
});

test("the trace row renders the kernel event envelope", () => {
  assert.match(section, /data\.trace\.map/);
  assert.match(section, /event\.kind/);
  assert.match(section, /event\.body/);
  assert.doesNotMatch(section, /trace\.payload_sha256/);
});

// ── the client maps the routes' real shapes ────────────────────────────────

/** Load external-alpha.ts with a per-URL `get` stub; any other URL throws. */
function loadClient(routes) {
  const source = ts.transpileModule(read("../../src/lib/external-alpha.ts"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const http = {
    get: async (url) => {
      if (Object.hasOwn(routes, url)) return routes[url];
      throw new Error(`unexpected GET ${url}`);
    },
    send: async () => {
      throw new Error("send must not be used");
    },
    asList: (body, keys) => {
      if (Array.isArray(body)) return body;
      for (const key of keys) {
        if (body && typeof body === "object" && Array.isArray(body[key])) return body[key];
      }
      return [];
    },
    pick: (obj, keys, fallback) => {
      if (obj && typeof obj === "object") {
        for (const key of keys) if (obj[key] !== undefined && obj[key] !== null) return obj[key];
      }
      return fallback;
    },
  };
  const exports = {};
  new Function("exports", "module", "require", source)(
    exports,
    { exports },
    requireStub({ "./http": http }),
  );
  return exports;
}

test("searchTranscripts maps hits and surfaces the server's scan", async () => {
  const client = loadClient({
    "/peer-network/transcripts/search?q=hello&limit=50": {
      query: "hello",
      hits: [
        {
          message_id: "m1",
          conversation_id: "c1",
          peer_id: "p1",
          text: "hello there",
          created_at: "2026-12-18T00:00:00Z",
        },
      ],
      count: 1,
      scan: "bounded to the newest 500 owner-scoped messages",
    },
  });
  const result = await client.searchTranscripts({ q: " hello " });
  assert.equal(result.query, "hello");
  assert.equal(result.count, 1);
  assert.equal(result.hits[0].text, "hello there");
  assert.equal(result.hits[0].peer_id, "p1");
  assert.match(result.scan, /bounded/);
  assert.equal(result.empty_query, false);
});

test("a blank q is labelled, not sent to a route that answers 400", async () => {
  // loadClient throws on any request, so a request here fails the test.
  const client = loadClient({});
  const result = await client.searchTranscripts({ q: "   " });
  assert.equal(result.empty_query, true);
  assert.equal(result.count, 0);
  assert.deepEqual(result.hits, []);
});

test("listTranscripts maps the index row the route sends", async () => {
  const client = loadClient({
    "/peer-network/transcripts?limit=50": {
      transcripts: [
        {
          conversation_id: "c1",
          peer_id: "p1",
          state: "active",
          messages: 4,
          updated_at: "2026-12-18T00:00:00Z",
        },
      ],
      count: 1,
    },
  });
  const index = await client.listTranscripts();
  assert.equal(index.count, 1);
  assert.equal(index.transcripts[0].conversation_id, "c1");
  assert.equal(index.transcripts[0].peer_id, "p1");
  assert.equal(index.transcripts[0].state, "active");
  assert.equal(index.transcripts[0].messages, 4);
  assert.equal(index.enabled, null, "the index route does not report the plane switch");
});

test("getTurnForensics maps the turn ARRAY into a message list", async () => {
  const client = loadClient({
    "/peer-network/transcripts/c1/turns/r1": {
      conversation_id: "c1",
      run_id: "r1",
      turn: [
        {
          id: "m1",
          message_id: "m1",
          direction: "outbound",
          text: "hi",
          status: "read",
          body: { text: "hi", direction: "outbound" },
        },
      ],
      count: 1,
    },
  });
  const turn = await client.getTurnForensics("c1", "r1");
  assert.equal(turn.conversation_id, "c1");
  assert.equal(turn.count, 1);
  assert.equal(turn.messages.length, 1, "an array is mapped as a list, never as one record");
  assert.equal(turn.messages[0].role, "local_reply");
  assert.equal(turn.messages[0].text, "hi");
  assert.equal(turn.messages[0].entry_id, "m1");
});

test("getTurnTrace maps the trace envelope the route sends", async () => {
  const client = loadClient({
    "/peer-network/transcripts/c1/turns/r1/trace": {
      conversation_id: "c1",
      run_id: "r1",
      trace: [
        {
          event_id: "e1",
          seq: 3,
          kind: "message_appended",
          body: { run_id: "r1" },
          at: "2026-12-18T00:00:00Z",
        },
      ],
      count: 1,
      note: "journal events for this conversation",
    },
  });
  const trace = await client.getTurnTrace("c1", "r1");
  assert.equal(trace.count, 1);
  assert.equal(trace.trace[0].kind, "message_appended");
  assert.equal(trace.trace[0].seq, 3);
  assert.deepEqual(trace.trace[0].body, { run_id: "r1" });
  assert.equal(trace.note, "journal events for this conversation");
});

test("listPeerEvents reads the JSON snapshot", async () => {
  const client = loadClient({
    "/peer-network/events": {
      events: [
        {
          id: "ev1",
          collection: "peer_event",
          state: "delivered",
          version: 1,
          body: { type: "message.inbound" },
          created_at: "2026-12-18T00:00:00Z",
          updated_at: "2026-12-18T00:01:00Z",
        },
      ],
      count: 1,
    },
  });
  const snapshot = await client.listPeerEvents();
  assert.equal(snapshot.count, 1);
  assert.equal(snapshot.events[0].id, "ev1");
  assert.equal(snapshot.events[0].state, "delivered");
  assert.deepEqual(snapshot.events[0].body, { type: "message.inbound" });
});
