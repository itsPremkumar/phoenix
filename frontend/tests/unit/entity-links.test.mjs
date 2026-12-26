// entity-links.test.mjs - one typed way to refer to an entity, one way to
// render it, and no context parameter that the target view cannot restore.
//
// `entity-ref.ts` is the typed layer over the canonical workspace-view URL
// builders. `EntityChip` / `RelatedPanel` are the shared renderers. The runtime
// assertions load the real modules through the same TypeScript transpile the
// other unit tests use; the renderer assertions scan source because these
// tests run without a DOM.
//
// node --test tests/unit/entity-links.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const transpile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

/** Load a TS module with an explicit CommonJS require map. */
function load(relative, requireMap = {}) {
  const source = transpile(read(relative));
  const exports = {};
  const module = { exports };
  new Function("exports", "module", "require", source)(exports, module, (id) => {
    if (Object.hasOwn(requireMap, id)) return requireMap[id];
    throw new Error(`unexpected require(${id}) while loading ${relative}`);
  });
  return module.exports;
}

// workspace-view.ts imports lucide icons; the URL helpers under test never
// touch them, so an empty icon module is enough.
const dummyUrl = load("../../src/lib/dummy-url.ts");
const view = load("../../src/lib/workspace-view.ts", { "lucide-react": {} });
const entityRef = load("../../src/lib/entity-ref.ts", {
  "./workspace-view": view,
  "./dummy-url": dummyUrl,
});

const searchParams = (url) => new URL(url, "http://phoenix.invalid").searchParams;

test("a project entity resolves through the existing project builder", () => {
  assert.equal(
    entityRef.entityUrl({ kind: "project", id: "p1" }),
    view.projectViewUrl("p1"),
  );
});

test("an agent context on a board becomes the board's assignee filter", () => {
  const params = searchParams(
    entityRef.entityUrl({ kind: "board", id: "p1" }, { agent: "a1" }),
  );
  assert.equal(params.get("project"), "p1");
  assert.equal(params.get("assignee"), "a1");
});

test("a context key the target view does not declare is dropped", () => {
  const url = entityRef.entityUrl({ kind: "project", id: "p1" }, { agent: "a1" });
  assert.equal(url, view.projectViewUrl("p1"));
  const params = searchParams(url);
  assert.equal(params.has("agent"), false, "projects does not declare ?agent=");
  assert.equal(params.has("assignee"), false, "projects does not declare ?assignee=");
});

test("an agent entity is a path route with an encoded id", () => {
  const id = "a/b c";
  const url = entityRef.entityUrl({ kind: "agent", id });
  assert.ok(url.startsWith("/bots/"), `expected /bots/<name>, got ${url}`);
  assert.ok(url.includes(encodeURIComponent(id)), `the id must be encoded: ${url}`);
});

test("an empty id is the plain target view, never another entity link", () => {
  assert.equal(entityRef.entityUrl({ kind: "room", id: "" }), view.workspaceViewUrl("messages"));
  assert.equal(
    entityRef.entityUrl({ kind: "room", id: "   " }),
    view.workspaceViewUrl("messages"),
  );
  assert.equal(searchParams(entityRef.entityUrl({ kind: "room", id: "" })).has("room"), false);
  // A context id must not stand in for the missing entity id.
  assert.equal(
    entityRef.entityUrl({ kind: "room", id: "" }, { room: "r1" }),
    view.workspaceViewUrl("messages"),
  );
});

test("every emitted query key is declared by the resolved view", () => {
  const FULL_CONTEXT = { agent: "a1", project: "p1", company: "c1", room: "r1" };
  const RESOLVED_VIEW = {
    project: "projects",
    board: "kanban",
    company: "company",
    room: "messages",
  };
  for (const [kind, viewId] of Object.entries(RESOLVED_VIEW)) {
    const allowed = view.workspaceViewParamsFor(viewId);
    const params = searchParams(entityRef.entityUrl({ kind, id: "id-1" }, FULL_CONTEXT));
    for (const key of params.keys()) {
      // `view` selects the section itself; every other key is a filter that
      // the section has to be able to restore.
      if (key === "view") continue;
      assert.ok(
        allowed.includes(key),
        `${kind} link carries ?${key}=, which ${viewId} does not declare`,
      );
    }
  }
  // The agent kind is exempt from the check: it is a path route, not a view.
  assert.equal(
    entityRef.entityUrl({ kind: "agent", id: "a1" }, FULL_CONTEXT),
    "/bots/a1",
  );
});

// ------------------------------------------------ the renderers, pinned in source

const CHIP = read("../../src/components/entities/EntityChip.tsx");
const PANEL = read("../../src/components/entities/RelatedPanel.tsx");
const INDEX = read("../../src/components/entities/index.ts");

test("EntityChip is an accessible link with a visible label", () => {
  assert.match(CHIP, /aria-label/, "the chip must name what it opens");
  assert.match(CHIP, /import Link from "@\/components\/Link"/, "the chip reuses the Link shim");
  assert.match(CHIP, /\{label\}/, "the chip renders a visible label");
});

test("RelatedPanel groups by kind, counts honestly and has an empty state", () => {
  assert.match(PANEL, /GROUP_LABEL/, "each kind group has a heading");
  assert.match(PANEL, /<h4/, "group headings are real headings");
  assert.match(PANEL, /\{items\.length\}/, "the count is the group's real length");
  assert.match(PANEL, /\{empty\}/, "the empty text is rendered");
  assert.match(PANEL, /No related records reported\./, "the default empty text is explicit");
});

test("the entities index exports both renderers", () => {
  assert.match(INDEX, /EntityChip/);
  assert.match(INDEX, /RelatedPanel/);
});

test("entity URLs come from the canonical builders, not a re-spelled table", () => {
  const SOURCE = read("../../src/lib/entity-ref.ts");
  for (const builder of [
    "projectViewUrl",
    "boardViewUrl",
    "roomViewUrl",
    "companyViewUrl",
    "botDetailUrl",
  ]) {
    assert.match(
      SOURCE,
      new RegExp(`\\b${builder}\\(`),
      `entityUrl must resolve through ${builder}`,
    );
  }
});

test("the renderers use the agent semantic layer, not the legacy aliases", () => {
  const LEGACY = [
    "bg-card",
    "text-card-foreground",
    "border-border",
    "bg-muted",
    "text-muted-foreground",
    "ring-ring",
    "ring-offset-background",
  ];
  for (const [name, source] of [
    ["EntityChip.tsx", CHIP],
    ["RelatedPanel.tsx", PANEL],
  ]) {
    assert.match(source, /agent-(surface|ink|line)-/, `${name} must use agent-* tokens`);
    for (const legacy of LEGACY) {
      assert.doesNotMatch(
        source,
        new RegExp(`\\b${legacy}\\b`),
        `${name} must not use the legacy ${legacy} alias`,
      );
    }
  }
});

test("the renderers never use a raw palette, 10px text, or a suppressed check", () => {
  const COLOUR_PREFIXES = [
    "bg", "text", "border", "ring", "ring-offset", "divide", "outline", "fill",
    "stroke", "from", "via", "to", "placeholder", "accent", "caret", "decoration",
    "shadow",
  ];
  const COLOUR_FAMILIES = [
    "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber",
    "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue",
    "indigo", "violet", "purple", "fuchsia", "pink", "rose",
  ];
  const RAW_PALETTE = new RegExp(
    `\\b(?:${COLOUR_PREFIXES.join("|")})-(?:${COLOUR_FAMILIES.join("|")})(?:-\\d{2,3})?\\b|` +
      `\\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\\b`,
    "g",
  );
  for (const [name, source] of [
    ["EntityChip.tsx", CHIP],
    ["RelatedPanel.tsx", PANEL],
  ]) {
    assert.doesNotMatch(source, /text-\[10px\]/, `${name} must not use 10px text`);
    assert.doesNotMatch(source, /window\.confirm/, `${name} must not use window.confirm`);
    assert.doesNotMatch(source, /@ts-ignore|@ts-expect-error/, `${name} must not suppress tsc`);
    assert.doesNotMatch(source, /\bas\s+any\b/, `${name} must not cast to any`);
    const offenders = [...source.matchAll(RAW_PALETTE)].map((match) => match[0]);
    assert.deepEqual(offenders, [], `${name} uses raw palette values: ${offenders.join(", ")}`);
  }
});
