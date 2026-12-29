// page-tab-panel-links.test.mjs - a tab and its panel point at each other.
//
// `PageTabs` emits stable tab ids and, when the consumer renders the panels,
// `aria-controls` from the same base id (`pageTabIds`). The pages that render
// their own panels used to stop at the strip: panels had `aria-label` but no
// id, so the tab controlled nothing. This suite pins the completed pair in the
// first consumers - one id base threaded through the strip and every panel -
// and the Agent Hub strip's adoption of the shared TabItem/TabCount contract.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

// ── The pages that render their own panels ────────────────────────────────

const PANEL_VIEWS = [
  {
    name: "OverviewSection",
    file: "../../src/components/sections/OverviewSection.tsx",
    ids: ["atlas", "snapshot", "attention"],
  },
  {
    name: "RunsSection",
    file: "../../src/components/sections/RunsSection.tsx",
    ids: ["history", "active", "inspector"],
  },
  {
    name: "SkillsSection",
    file: "../../src/components/sections/SkillsSection.tsx",
    ids: ["library", "proposals"],
  },
  {
    name: "AgentsSection",
    file: "../../src/components/sections/AgentsSection.tsx",
    ids: ["agents", "about"],
  },
  {
    name: "SentinelSection",
    file: "../../src/components/sections/SentinelSection.tsx",
    ids: ["overview", "kinds", "handoffs", "passes", "signals"],
  },
  {
    name: "SystemSection",
    file: "../../src/components/sections/SystemSection.tsx",
    ids: ["status", "host", "audit", "commands", "connections", "tools"],
  },
  {
    name: "ScheduledSection",
    file: "../../src/components/sections/ScheduledSection.tsx",
    ids: ["schedules", "new", "history"],
  },
  {
    name: "SupervisorSection",
    file: "../../src/components/sections/SupervisorSection.tsx",
    ids: ["loops", "sentinel", "history", "signals"],
  },
];

const sectionTabs = read("../../src/components/sections/section-tabs.tsx");
const panelFrame = read("../../src/components/sections/SectionTabPanel.tsx");
const sectionShell = read("../../src/components/sections/sentinelFormat.tsx");

for (const view of PANEL_VIEWS) {
  test(`${view.name} threads one id base through the strip and every panel`, () => {
    const source = read(view.file);
    if (source.includes("const tabsBaseId = useId();")) {
      assert.match(source, /const tabsBaseId = useId\(\);/, "one base id per page");
    } else {
      assert.match(source, /useSectionTabs\(/, "the shared shell hook owns one base id per page");
      assert.match(sectionShell, /const tabsBaseId = useId\(\);/);
    }
    if (source.includes("<PageTabs")) {
      assert.match(source, /<PageTabs\b[\s\S]*?id=\{tabsBaseId\}/, "the strip and the panels share the base");
      assert.match(source, /getPanelId=\{\(tabId\) => pageTabIds\(tabsBaseId, tabId\)\.panel\}/);
    } else if (source.includes("<SectionPageTabs")) {
      assert.match(source, /<SectionPageTabs\b[\s\S]*?baseId=\{tabsBaseId\}/);
      assert.match(sectionTabs, /getPanelId=\{\(tabId\) => pageTabIds\(props\.baseId, tabId\)\.panel\}/);
    } else {
      assert.match(source, /<SectionShell\b[\s\S]*?tabsBaseId=\{tabsBaseId\}/);
      assert.match(sectionShell, /<PageTabs\b[\s\S]*?id=\{props\.tabsBaseId\}/);
      assert.match(sectionShell, /getPanelId=\{\(tabId\) => pageTabIds\(props\.tabsBaseId, tabId\)\.panel\}/);
    }

    assert.match(source, /import\s*\{[^}]*SectionTabPanel(?:s)?[^}]*\}\s*from\s*"\.\/section-tabs"/);
    const panelStart = source.indexOf("const tabsBaseId = useId();");
    const panelArea = source.slice(panelStart >= 0 ? panelStart : source.indexOf("<SectionShell"));
    const panelIds = [
      ...[...panelArea.matchAll(/<SectionTabPanel\b[^>]*\bid="([^"]+)"/g)].map((match) => match[1]),
      ...[...panelArea.matchAll(/\bid:\s*"([^"]+)"(?:\s+as const)?\s*,\s*(?:children|title):/g)].map((match) => match[1]),
    ];
    assert.deepEqual(panelIds.sort(), [...view.ids].sort(), `${view.name} renders every declared tab panel once`);
  });
}

test("the shared tab panel derives its accessible ids from the same base", () => {
  assert.match(sectionTabs, /import\s*\{ PageTabs, pageTabIds \} from "@\/components\/patterns"/);
  assert.match(sectionTabs, /<SectionTabPanel key=\{item\.id\} id=\{item\.id\} active=\{props\.activeId === item\.id\} baseId=\{props\.baseId\}>/);
  assert.match(panelFrame, /const ids = pageTabIds\(props\.baseId, props\.id\);/);
  assert.match(panelFrame, /id=\{ids\.panel\}/);
  assert.match(panelFrame, /labelledBy=\{ids\.tab\}/);
  assert.match(panelFrame, /aria-labelledby=\{props\.labelledBy\}/);
  assert.doesNotMatch(panelFrame.slice(panelFrame.indexOf("export function SectionTabPanelById")), /aria-label=/);
});

// ── The inner Connect strip links its inline panels ───────────────────────

test("PeerConnectPanel threads one id base through its strip and both panels", () => {
  const source = read("../../src/components/sections/PeerConnectPanel.tsx");
  assert.match(
    source,
    /import\s*\{[^}]*pageTabIds[^}]*\}\s*from\s*"@\/components\/patterns"/,
    "the id pair comes from the pattern that owns it",
  );
  assert.match(source, /const tabsBaseId = useId\(\);/, "one base id for the inner strip");
  assert.match(source, /<PageTabs\b[\s\S]*?id=\{tabsBaseId\}/, "the strip owns the base");
  assert.match(
    source,
    /getPanelId=\{\(tabId\) => pageTabIds\(tabsBaseId, tabId\)\.panel\}/,
    "each tab controls the panel it will really render",
  );
  for (const id of ["share", "join"]) {
    assert.match(source, new RegExp(`const ${id}Ids = pageTabIds\\(tabsBaseId, "${id}"\\);`));
    assert.match(source, new RegExp(`id=\\{${id}Ids\\.panel\\}`), `${id} panel is the element the tab controls`);
    assert.match(source, new RegExp(`aria-labelledby=\\{${id}Ids\\.tab\\}`), `${id} panel is named by its tab`);
  }
});

// ── The Agent Hub strip adopts the shared contract ────────────────────────
const utilsUrl = dataUrl(
  'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
);
const tabsUrl = dataUrl(
  transpile(read("../../src/components/primitives/Tabs.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`),
);
const hubSectionsUrl = dataUrl(
  transpile(read("../../src/components/bots/hub/agent-hub-sections.ts")),
);
const hubTabsUrl = dataUrl(
  transpile(read("../../src/components/bots/hub/AgentHubTabs.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"\.\.\/\.\.\/primitives\/Tabs"/, `from "${tabsUrl}"`)
    .replace(/from\s+"\.\/agent-hub-sections"/, `from "${hubSectionsUrl}"`)
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`),
);

const { AgentHubTabs } = await import(hubTabsUrl);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

const renderTabs = (props) =>
  renderToStaticMarkup(
    h(AgentHubTabs, { value: "overview", onChange: () => {}, ...props }),
  );
const buttons = (markup) => [
  ...markup.matchAll(/<button\b[^>]*>[\s\S]*?<\/button>/g),
].map((match) => match[0]);

test("AgentHubTabs renders the shared count pill, including a measured zero", () => {
  const [overview, chats, work] = buttons(
    renderTabs({ counts: { chats: 0, work: 2 } }),
  );
  assert.doesNotMatch(overview, /tab-count/, "no count supplied, no pill");
  assert.match(chats, /data-slot="tab-count"[^>]*>0</, "zero is a real count, not an absent one");
  assert.match(work, /data-slot="tab-count"[^>]*>2</);
});

test("AgentHubTabs tabs carry the shared focus ring and a disabled state", () => {
  const [overview, chats] = buttons(
    renderTabs({
      tabs: [
        { id: "overview", label: "Overview" },
        { id: "chats", label: "Chats", disabled: true },
      ],
    }),
  );
  assert.match(overview, /focus-visible:ring-agent-line-focus/, "every tab shows the shared focus ring");
  assert.match(chats, /disabled=""/, "a disabled tab is a real disabled control");
  assert.match(chats, /disabled:opacity-50/, "and reads as unavailable");
  assert.match(overview, /tabindex="0"/, "the roving stop stays on a reachable tab");
  assert.match(chats, /tabindex="-1"/, "a disabled tab leaves the tab order");
});
