// group-tree-unread-honesty.test.mjs - unread: not measured is not zero.
//
// The defect (TRU-12)
// --------------------
// `GroupTreeSidebar` coalesced an absent unread entry with `?? 0`, so a room
// whose history was never read arrived at the row as a measured zero. Both
// states render no badge, but only one of them is a fact - and the fabricated
// zero is what a later change would paint a "0 unread" badge from.
//
// What is pinned here
// --------------------
// 1. The absent entry travels as `null`, never 0.
// 2. A measured zero and an unmeasured room both render no badge; a positive
//    count renders exactly one.
// 3. The rendered tree is the real component through react-dom/server.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) =>
  require("node:url").pathToFileURL(require.resolve(specifier)).href;
const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;
const dataUrl = (code) =>
  `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;
const load = (code) => import(dataUrl(code));

const SIDEBAR_PATH = "../../src/components/sections/GroupTreeSidebar.tsx";
const sidebarSource = read(SIDEBAR_PATH);

test("an unreported unread count travels as null, not as a measured zero", () => {
  assert.doesNotMatch(
    sidebarSource,
    /unreadByRoom\?\.\[[^\]]+\]\s*\?\?\s*0/,
    "coalescing an absent entry to 0 fabricates a measurement",
  );
  assert.match(
    sidebarSource,
    /unread: number \| null/,
    "the row carries the two no-badge states apart",
  );
});

/* ── the rendered tree ───────────────────────────────────────────────────── */

const lucideUrl = new URL(
  "../../node_modules/lucide-react/dist/esm/lucide-react.js",
  import.meta.url,
).href;
const uiStub = dataUrl(
  "export function Btn() { return null; }\nexport const inputCls = \"\";",
);
const groupsTreeUrl = dataUrl(
  transpile(read("../../src/lib/groups-tree.ts")),
);
const messagesViewUrl = dataUrl(
  transpile(read("../../src/lib/messages-view.ts")),
);

const sidebarCode = transpile(sidebarSource, { jsx: ts.JsxEmit.ReactJSX })
  .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`)
  .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
  .replace(/from\s+"lucide-react"/, `from "${lucideUrl}"`)
  .replace(/from\s+"@\/lib\/groups-tree"/, `from "${groupsTreeUrl}"`)
  .replace(/from\s+"@\/components\/ui"/, `from "${uiStub}"`)
  .replace(/from\s+"@\/lib\/messages-view"/, `from "${messagesViewUrl}"`);

const sidebar = await load(sidebarCode);
const { createElement } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

const node = (name) => ({
  room_id: `room-${name}`,
  name,
  topic: "",
  summary: "",
  project_id: null,
  mode: "open",
  moderator: null,
  message_count: 0,
  created_at: null,
  updated_at: null,
  scope: {
    room_id: `room-${name}`,
    parents: [],
    authority_parent: null,
    path: name,
    depth: 0,
    state: "active",
    inbound: "none",
    outbound: "none",
    max_hop: 1,
    mark_relayed: false,
  },
  child_count: 0,
  direct_count: null,
  effective_count: null,
});

const renderTree = (unreadByRoom) =>
  renderToStaticMarkup(
    createElement(sidebar.GroupTreeSidebar, {
      nodes: [node("measured-zero"), node("unmeasured"), node("positive")],
      busyByRoom: {},
      errorsByRoom: {},
      activeRoom: null,
      collapsed: new Set(),
      onToggle() {},
      onOpen() {},
      onNewSubgroup() {},
      onMerge() {},
      unreadByRoom,
    }),
  );

test("only a positive unread count is a badge; zero and unmeasured render none", () => {
  const markup = renderTree({ "measured-zero": 0, positive: 5 });
  assert.match(markup, /5 unread messages in positive/);
  assert.doesNotMatch(markup, /0 unread/, "a measured zero is no badge, not a 0 badge");
  assert.doesNotMatch(
    markup,
    /unmeasured[^<]*unread|unread[^<]*unmeasured/,
    "a room whose history was never read carries no unread claim",
  );
  assert.equal(
    (markup.match(/unread message/g) ?? []).length,
    2,
    "one badge carries its claim twice (title + aria-label), and nothing else",
  );
});
