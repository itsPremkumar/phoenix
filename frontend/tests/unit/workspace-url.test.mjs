// workspace-url.test.mjs — a section link must survive reload, Back/Forward and
// a copy, and must not leak another section's filter.
//
// The defect this pins: `ChatView`'s only navigation entry point was a bare
// `setView` state write. The URL therefore still described whichever section
// the operator *landed* on; refreshing, pressing Back, or copying the address
// dropped the current view and its project/company/room target. `setView` now
// writes `/?view=<id>` through `workspaceViewUrlFor`, which keeps only the
// parameters the target view can restore.
//
// These are runtime tests over the real exported helpers, transpiled the same
// way `absent-value-honesty.test.mjs` loads its subjects.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (file) =>
  ts.transpileModule(read(`../../src/lib/${file}`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

function load(file) {
  const source = transpile(file);
  const exports = {};
  new Function("exports", "module", "require", source)(exports, { exports }, () => ({}));
  return exports;
}

const view = load("workspace-view.ts");

test("a view URL carries its own view id", () => {
  assert.equal(view.workspaceViewUrl("kanban"), "/?view=kanban");
  // `chat` is the default section, so its URL is the bare page. Writing
  // `?view=chat` would make every landing URL look explicit and non-default.
  assert.equal(view.workspaceViewUrl("chat"), "/");
});

test("a view keeps only the parameters it can restore", () => {
  const query = { project: "proj-1", company: "co-1", room: "room-1", panel: "work" };

  assert.equal(
    view.workspaceViewUrlFor("projects", "/", query),
    "/?view=projects&project=proj-1",
  );
  assert.equal(
    view.workspaceViewUrlFor("kanban", "/", query),
    "/?view=kanban&project=proj-1",
  );
  assert.equal(
    view.workspaceViewUrlFor("messages", "/", query),
    "/?view=messages&room=room-1",
  );
  assert.equal(
    view.workspaceViewUrlFor("company", "/", query),
    "/?view=company&company=co-1&panel=work",
  );
});

test("an unrelated section does not inherit another section's filter", () => {
  // Clicking Bots while a project is open must produce a clean Bots link;
  // otherwise a refresh on Bots silently jumps back to the project inspector.
  assert.equal(
    view.workspaceViewUrlFor("bots", "/", { project: "proj-1", panel: "work" }),
    "/?view=bots",
  );
  assert.equal(view.workspaceViewUrlFor("chat", "/", { room: "room-1" }), "/");
});

test("every view with parameters is a real workspace view", () => {
  for (const id of Object.keys(view.WORKSPACE_VIEW_PARAMS)) {
    assert.ok(
      view.WORKSPACE_VIEW_IDS.includes(id),
      `WORKSPACE_VIEW_PARAMS names \`${id}\`, which is not a WorkspaceView`,
    );
  }
});

test("the parameter allow-list is the one the deep-link resolver reads", () => {
  // `ChatView` resolves `?project=`, `?assignee=`, `?company=`/`?panel=` and
  // `?room=`; each of those keys has to be allowed on the view that renders it
  // or the link the resolver just handled would be stripped on the next
  // navigation.
  assert.deepEqual([...view.workspaceViewParamsFor("projects")], ["project"]);
  assert.deepEqual([...view.workspaceViewParamsFor("kanban")], ["project", "assignee"]);
  assert.deepEqual([...view.workspaceViewParamsFor("company")], ["company", "panel"]);
  assert.deepEqual([...view.workspaceViewParamsFor("messages")], ["room"]);
  assert.deepEqual([...view.workspaceViewParamsFor("bots")], []);
});

test("the shared target builders spell the keys the resolver reads", () => {
  assert.equal(view.projectViewUrl("proj-1"), "/?view=projects&project=proj-1");
  assert.equal(view.boardViewUrl("proj-1"), "/?view=kanban&project=proj-1");
  assert.equal(view.boardAssigneeUrl("data-lead"), "/?view=kanban&assignee=data-lead");
  assert.equal(view.roomViewUrl("room-1"), "/?view=messages&room=room-1");
  assert.equal(view.companyViewUrl("co-1"), "/?view=company&company=co-1");
  assert.equal(
    view.companyViewUrl("co-1", "workforce"),
    "/?view=company&company=co-1&panel=workforce",
  );
});

test("the bot detail page link is real route, not a view param", () => {
  assert.equal(view.botDetailUrl("data-lead"), "/bots/data-lead");
  assert.equal(view.botDetailUrl("a/b c"), "/bots/a%2Fb%20c");
});

test("a bot link with no handle goes to the roster, never a blank route", () => {
  // `/bots/` matches no route (`/bots/:name` needs a segment), so an empty
  // handle rendered a completely blank document. A caller holding an empty
  // handle (an employment row, a crew member, an entity ref) must still lead
  // somewhere useful.
  assert.equal(view.botDetailUrl(""), "/?view=bots");
  assert.equal(view.botDetailUrl("   "), "/?view=bots");
});

// ------------------------------------------------ the wiring, pinned in source

const CHAT = [
  read("../../src/components/ChatView.tsx"),
  read("../../src/components/chat/use-navigation-wiring.ts"),
].join("\n");
const NAV = read("../../src/components/NavTabs.tsx");

test("the shell writes the section into the URL on navigation", () => {
  assert.match(CHAT, /workspaceViewUrlFor/);
  assert.match(CHAT, /window\.history\.pushState/, "a section change is a history entry");
  assert.match(
    CHAT,
    /window\.history\.replaceState/,
    "the post-hydration seed must not add an entry",
  );
});

test("the shell restores a section from Back/Forward", () => {
  assert.match(CHAT, /addEventListener\("popstate"/);
  assert.match(CHAT, /removeEventListener\("popstate"/);
  // Back/Forward has to restore the deep-linked target too, not just the
  // section, or a project link steps back to the empty Projects list.
  assert.match(CHAT, /applyUrlTargets\(\)/);
});

test("the shell resolves every target a link can carry", () => {
  for (const key of ["project", "company", "room"]) {
    assert.match(CHAT, new RegExp(`\\.get\\("${key}"\\)`), `?${key}= must be resolved`);
  }
});

test("nav tabs are real links, not buttons that cannot be shared", () => {
  assert.match(NAV, /href=\{workspaceViewUrl\(t\.id\)\}/);
  // A modifier click has to fall through to the browser's new-tab handling.
  assert.match(NAV, /event\.metaKey/);
  assert.match(NAV, /event\.preventDefault\(\)/);
});
