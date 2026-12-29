// H4-4: the capability panel normalized ceiling / enforcement / epoch /
// version / last_rescope / changed, but the Gateway route sends none of them
// (GET answers the bot profile's declared surface; PUT is a plain profile
// patch). The panel therefore claimed a ceiling check and a "Saved." record it
// could never have observed.
//
// H4-10: the project conversation badge forced a local count with `?? 0`, so
// its "not reported" branch was unreachable and "{N} in this project"
// described this bot's loaded threads, not the project.
//
// These tests render the two components with their real React and pin only the
// claims that changed.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";
import { stubModuleUrl } from "../support/transitive-import-stubs.mjs";

const require = createRequire(import.meta.url);
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const dataUrl = (source) => `data:text/javascript;base64,${Buffer.from(source).toString("base64")}`;
const packageUrl = (name) => pathToFileURL(require.resolve(name)).href;

const reactUrl = packageUrl("react");
const jsxRuntimeUrl = packageUrl("react/jsx-runtime");

const transpile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  }).outputText;

/** Point the compiled imports at the stubs this test owns. */
const rewrite = (code, map) =>
  code.replace(/from\s+"([^"]+)"/g, (whole, specifier) =>
    Object.hasOwn(map, specifier) ? `from ${JSON.stringify(map[specifier])}` : whole,
  );

const { createElement } = await import(reactUrl);
const { renderToStaticMarkup } = await import(packageUrl("react-dom/server"));

/* ══ H4-4: the capability scoping panel ═════════════════════════════════ */

const jsxImport = `import { jsx } from ${JSON.stringify(jsxRuntimeUrl)};`;

const primitivesStub = dataUrl(`${jsxImport}
export function Notice({ children }) { return jsx("p", { "data-notice": "", children }); }
export function Row({ label, value }) { return jsx("div", { "data-row": label, children: label + ": " + (value || "not reported") }); }
export function TagList({ items, empty }) { return jsx("p", { children: items.length ? items.join(", ") : empty }); }
`);

const uiStub = dataUrl(`${jsxImport}
export const inputCls = "";
export function Btn({ children, ...rest }) { return jsx("button", { ...rest, children }); }
`);

const panelLucideStub = dataUrl(`
const Icon = () => null;
export const AlertTriangle = Icon;
export const Loader2 = Icon;
export const Save = Icon;
`);

const httpStub = dataUrl(`
export function errMsg(error) { return error instanceof Error ? error.message : String(error); }
export async function send() { return {}; }
`);

const panel = await import(
  dataUrl(
    rewrite(transpile(read("../../src/components/bots/CapabilityScopePanel.tsx")), {
      react: reactUrl,
      "react/jsx-runtime": jsxRuntimeUrl,
      "lucide-react": panelLucideStub,
      "@/components/ui": uiStub,
      "@/lib/bot-capabilities": stubModuleUrl("bot-capabilities"),
      "@/lib/http": httpStub,
      "./detail-primitives": primitivesStub,
    }),
  )
);

const scope = (overrides = {}) => ({
  bot: "quill",
  requested: ["observe", "reason"],
  effective: null,
  denied: null,
  demoted: null,
  last_rescope: null,
  ceiling: null,
  known: [
    { name: "observe", rank: null },
    { name: "reason", rank: null },
  ],
  declared: {
    toolsets: ["all"],
    skills: [],
    mcp_servers: [],
    memory_scope: "workspace",
    model: null,
  },
  epoch: null,
  version: null,
  enforcement: {},
  change: null,
  ...overrides,
});

const renderPanel = (value) =>
  renderToStaticMarkup(
    createElement(panel.CapabilityScopePanel, {
      name: "quill",
      state: { state: "ok", value },
      onSaved() {},
    }),
  );

test("no ceiling on the wire means no ceiling check and no refusal claim", () => {
  const markup = renderPanel(scope());
  assert.doesNotMatch(markup, /checked against the ceiling/i);
  assert.doesNotMatch(markup, /refused with its violations/i);
  assert.match(markup, /no live ceiling/i);
  assert.match(markup, /plain bot-profile patch/i);
  assert.doesNotMatch(
    markup,
    /Ceiling: not reported/,
    "an unreported ceiling is not painted as a row",
  );
  assert.doesNotMatch(markup, /Saved\./);
});

test("a ceiling the Gateway actually reported keeps the ceiling language", () => {
  const markup = renderPanel(
    scope({
      ceiling: {
        schema_version: 1,
        max_capability_rank: 20,
        allowed_capabilities: null,
        max_live_profiles: null,
        max_total_profiles: null,
        source: "server default",
      },
    }),
  );
  assert.match(markup, /marked against the reported ceiling/i);
  assert.doesNotMatch(markup, /no live ceiling/i);
});

test("Saved. is rendered only from the answer's stored grant", () => {
  const markup = renderToStaticMarkup(
    createElement(panel.SaveAnswerNotice, {
      answer: scope({ requested: ["reason", "observe"] }),
      requested: ["observe", "reason"],
    }),
  );
  assert.match(markup, /Saved\./);
  assert.match(markup, /The Gateway stored:/);
});

test("an answer that reports no stored grant is never called Saved", () => {
  const markup = renderToStaticMarkup(
    createElement(panel.SaveAnswerNotice, {
      answer: scope({ requested: null }),
      requested: ["observe"],
    }),
  );
  assert.doesNotMatch(markup, /Saved\./);
  assert.match(markup, /did not report the stored grant/i);
});

test("a stored grant that differs from the request warns instead of claiming Saved", () => {
  const markup = renderToStaticMarkup(
    createElement(panel.SaveAnswerNotice, {
      answer: scope({ requested: ["observe"] }),
      requested: ["observe", "reason"],
    }),
  );
  assert.doesNotMatch(markup, /Saved\./);
  assert.match(markup, /different grant than requested/i);
});

test("a real server change record is the other source of Saved", () => {
  const markup = renderToStaticMarkup(
    createElement(panel.SaveAnswerNotice, {
      answer: scope({
        version: 4,
        epoch: "ep-abc",
        change: {
          previous_capabilities: ["reason"],
          effective_capabilities: ["observe", "reason"],
          epoch_before: "ep-abc",
          epoch_moved: false,
          version_before: 3,
          note: "grant only",
        },
      }),
      requested: ["observe", "reason"],
    }),
  );
  assert.match(markup, /Saved\./);
  assert.match(markup, /epoch unchanged/);
  assert.match(markup, /grant only/);
});

/* ══ H4-10: the project conversation badge ══════════════════════════════ */

const lucideNames = [
  "ChevronRight",
  "ChevronDown",
  "ChevronUp",
  "Folder",
  "FolderOpen",
  "MessageSquare",
  "MoreHorizontal",
  "Pencil",
  "Plus",
  "RefreshCw",
  "Trash2",
  "Star",
  "Code2",
  "Users",
  "Sparkles",
];
const railLucideStub = dataUrl(
  `const Icon = () => null;\n${lucideNames.map((name) => `export const ${name} = Icon;`).join("\n")}`,
);

const botsTypesStub = dataUrl(
  `export const botDisplayName = (bot) => bot.display_name || bot.name || "Agent";`,
);
const linkStub = dataUrl(`export default function Link() { return null; }`);
const defaultAgentStub = dataUrl(
  `export const DEFAULT_AGENT_NAME = "Phoenix";\nexport const DEFAULT_AGENT_AVATAR = "avatar.png";`,
);
const projectsStub = dataUrl(`
export async function listBotProjects() { return []; }
export function scopeProjectsToBot(projects, botName, membership) {
  if (!botName) return projects;
  if (membership === null) return [];
  return projects.filter((project) => membership.has(project.id));
}
`);
const chatShellStub = dataUrl(`
export function countLoadedProjectConversations(threads) {
  const counts = new Map();
  for (const thread of threads) {
    if (thread.projectId) counts.set(thread.projectId, (counts.get(thread.projectId) ?? 0) + 1);
  }
  return counts;
}
export function pluralCount(count, singular, plural = singular + "s") {
  return count + " " + (count === 1 ? singular : plural);
}
export function groupConversations(threads) {
  const standalone = [];
  const byProject = new Map();
  for (const thread of threads) {
    const id = thread.projectId || "";
    if (!id) { standalone.push(thread); continue; }
    if (!byProject.has(id)) byProject.set(id, []);
    byProject.get(id).push(thread);
  }
  return {
    standalone: { projectId: "", name: null, known: true, items: standalone },
    projects: [...byProject].map(([id, items]) => ({ projectId: id, name: null, known: true, items })),
  };
}
export function dedupeBots(bots) { return bots; }
export function botPresence() { return { state: "unrecorded", label: "presence not reported", raw: null }; }
export function presenceLabel() { return "presence not reported"; }
export function railRowFor(rows, projectId) {
  return rows.find((row) => row.projectId === projectId) ?? {
    projectId, conversationCount: null, conversationError: null,
    members: null, crewError: null, leadsSelectedBot: null,
  };
}
export async function readProjectRailRows() { return []; }
`);
const chatExperienceStub = dataUrl(
  `export function groupThreadsByAge() { return []; }\nexport function nextGrowCount(count) { return count; }`,
);
const historyStoreStub = dataUrl(
  `export function removeLocalThread() {}\nexport function upsertLocalThread() {}`,
);
const floatingMenuStub = dataUrl(`export function useFloatingMenu() {}`);
const asyncReadStub = dataUrl(
  `export async function settleRead(read, stale, land) { const value = await read(); if (!stale()) land({ state: "ok", value }); }`,
);
const honestStub = dataUrl(`export function PresenceDot() { return null; }`);
const botDropdownStub = dataUrl(
  `export function BotDropdownMenu({ children }) { return children ?? null; }`,
);
const projectDropdownStub = dataUrl(
  `export function ProjectDropdownMenu({ children }) { return children ?? null; }`,
);
const dynamicStub = dataUrl(
  `export default function dynamic() { return function Dynamic() { return null; }; }`,
);
const threadsExtStub = dataUrl(`
export function threadTitle(thread) { return thread.title || thread.thread_id; }
export async function renameThread() {}
export async function deleteThread() {}
`);

const rail = await import(
  dataUrl(
    rewrite(transpile(read("../../src/components/chat-shell/BotWorkspaceRail.tsx")), {
      react: reactUrl,
      "react/jsx-runtime": jsxRuntimeUrl,
      "lucide-react": railLucideStub,
      "@/types/bots": botsTypesStub,
      "@/components/Link": linkStub,
      "@/lib/default-agent": defaultAgentStub,
      "@/lib/projects": projectsStub,
      "@/lib/chat-shell": chatShellStub,
      "@/lib/chat-experience": chatExperienceStub,
      "@/lib/http": httpStub,
      "@/lib/history-store": historyStoreStub,
      "@/lib/use-floating-menu": floatingMenuStub,
      "@/lib/use-async-read": asyncReadStub,
      "./Honest": honestStub,
      "./BotDropdownMenu": botDropdownStub,
      "./ProjectDropdownMenu": projectDropdownStub,
      "@/lib/dynamic": dynamicStub,
      "@/lib/threads-ext": threadsExtStub,
    }),
  )
);

const noop = () => {};
const renderRail = () =>
  renderToStaticMarkup(
    createElement(rail.BotWorkspaceRail, {
      bots: [],
      activeBot: null,
      threads: [{ thread_id: "t1", projectId: "p1", title: "One" }],
      projects: [
        { id: "p1", name: "Launch" },
        { id: "p2", name: "Ops" },
      ],
      activeThreadId: null,
      activeProjectId: null,
      onSelectBot: noop,
      onSelectThread: noop,
      onNewConversation: noop,
      onPickProject: noop,
      onOpenView: noop,
      onProjectsChanged: noop,
    }),
  );

test("the project badge counts loaded threads with this bot, and stays unknown otherwise", () => {
  const markup = renderRail();
  assert.match(markup, /title="1 conversation loaded with Phoenix"/);
  assert.match(markup, />1 chat<\/span>/, "reported counts have a readable label");
  assert.doesNotMatch(markup, /No conversation count was loaded for this project|>—<\/span>/);
  assert.doesNotMatch(markup, /title="No conversation count was loaded for this project"/);
  assert.doesNotMatch(
    markup,
    /loaded conversations in this project|in this project, none with/i,
    "the loaded count is not the project's total",
  );
});
