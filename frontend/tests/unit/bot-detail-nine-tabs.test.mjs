import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { commonJsModule } from "../support/test-modules.mjs";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * Lane U1 - the nine-tab bot detail page (plan F6 / advanced plan 4.1).
 *
 * Two layers, like the other hub suites:
 *   1. PURE READERS - the memory / skills / channels normalizers are executed
 *      from their real source, so "absent stays null" and "sent empty is []"
 *      are tested as behaviour, not as wording.
 *   2. SOURCE PINS - the tab contract (nine real tablist/tabpanel pairs, one
 *      source line per panel, destructive actions behind ConfirmDialog) that a
 *      DOM-less suite cannot render.
 */

const read = (relative) => {
  try {
    return readFileSync(new URL(relative, import.meta.url), "utf8");
  } catch {
    return "";
  }
};

const requireStub = () => (specifier) => {
  if (specifier === "./api-envelope") return stubModuleExports("./api-envelope");
  throw new Error(`Unexpected dependency: ${specifier}`);
};

const botDetail = commonJsModule("bot-detail", {
  require: {
    "./api-envelope": stubModuleExports("./api-envelope"),
    "./api-client": { apiFetch: async () => ({ json: async () => ({}) }) },
    "./bots": { normalizeBot: (raw) => raw },
    "./bot-working-status": {
      fetchPauseState: async () => ({ ok: true, value: {} }),
      normalizeWorkReport: (raw) => raw,
      normalizeHealthOverview: (raw) => raw,
      workRunsFor: () => [],
    },
    "./kanban": { listKanbanTasks: async () => [] },
    "./bot-capabilities": { normalizeCapabilityScope: (raw) => raw },
    "./bot-routines": { normalizeBotRoutines: (raw) => raw },
  },
  globals: { process: { env: {} }, console: { error: () => {} } },
});

const hubSections = (() => {
  const source = ts.transpileModule(read("../../src/components/bots/hub/agent-hub-sections.ts"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", "require", source)(exports, requireStub());
  return exports;
})();

const view = read("../../src/components/bots/BotDetailView.tsx");
const tabs = read("../../src/components/bots/hub/AgentHubTabs.tsx");
const tabPrimitives = read("../../src/components/primitives/Tabs.tsx");
const memoryTab = read("../../src/components/bots/BotMemoryTab.tsx");
const skillsTab = read("../../src/components/bots/BotSkillsTab.tsx");
const accessTab = read("../../src/components/bots/BotAccessTab.tsx");
const sharedDetail = read("../../src/components/bots/detail-primitives.tsx");

const NINE = ["overview", "chats", "work", "organization", "access", "memory", "skills", "learning", "settings"];

/* ── Tab contract ───────────────────────────────────────────────────────── */

test("the hub renders the nine tabs in the plan's order", () => {
  assert.deepEqual(hubSections.HUB_TABS.map((tab) => tab.id), NINE);
});

test("every tab names its Gateway source", () => {
  for (const id of NINE) {
    assert.ok(hubSections.TAB_SOURCES[id], `missing source for ${id}`);
  }
});

test("every section has exactly one home among the nine tabs", () => {
  for (const [section, tab] of Object.entries(hubSections.SECTION_TABS)) {
    assert.ok(NINE.includes(tab), `${section} points at unknown tab ${tab}`);
  }
  // The new owners, explicitly.
  assert.equal(hubSections.SECTION_TABS.capabilities, "access");
  assert.equal(hubSections.SECTION_TABS.memoryFacts, "memory");
  assert.equal(hubSections.SECTION_TABS.memoryRecall, "memory");
  assert.equal(hubSections.SECTION_TABS.memoryClear, "memory");
  assert.equal(hubSections.SECTION_TABS.skillCatalog, "skills");
  assert.equal(hubSections.SECTION_TABS.authoredSkills, "skills");
  assert.equal(hubSections.SECTION_TABS.evolution, "learning");
  assert.equal(hubSections.SECTION_TABS.lockedFields, "settings");
  assert.equal(hubSections.SECTION_TABS.subagentPreset, "settings");
});

test("every tab is a mounted tabpanel, inactive ones only hidden", () => {
  for (const id of NINE) {
    assert.match(view, new RegExp(`<TabPanel tab="${id}"`), `expected a ${id} panel`);
  }
  assert.match(view, /hidden=\{active !== tab\}/, "inactive tabs must be hidden, not unmounted");
});

test("the tablist/tabpanel pair is wired by id with roving focus", () => {
  assert.match(tabs, /role="tablist"/);
  assert.match(tabs, /role="tab"/);
  assert.match(tabs, /aria-selected=\{selected\}/);
  assert.match(tabs, /aria-controls=\{tabPanelId\(tab\.id\)\}/);
  assert.match(tabs, /id=\{tabId\(tab\.id\)\}/);
  assert.match(tabs, /tabIndex=\{index === rovingIndex \? 0 : -1\}/);
  assert.match(tabs, /useRovingTabList\(/);
  assert.match(tabPrimitives, /case "ArrowRight"/);
  assert.match(tabPrimitives, /case "ArrowLeft"/);
  assert.match(tabPrimitives, /case "Home"/);
  assert.match(tabPrimitives, /case "End"/);
  // The panel answers the tab.
  assert.match(view, /role="tabpanel"/);
  assert.match(view, /id=\{tabPanelId\(tab\)\}/);
  assert.match(view, /aria-labelledby=\{tabId\(tab\)\}/);
  // No `tabIndex` on the panel: every panel here contains focusable controls,
  // and the WAI-ARIA tabs pattern only requires a focusable panel when it has
  // none. Pinning one would add a second tab stop before the content.
});

/* ── Memory readers ────────────────────────────────────────────────────── */

test("the memory scope read keeps the variant, key and origin verbatim", () => {
  const memory = botDetail.normalizeBotMemory({
    bot: { id: "bot-1", name: "quill" },
    scope: { declared: "project:proj-7", key: "project:proj-7", source: "declared" },
    items: { data: [], count: 0, returned: 0, limit: 50, truncated: false },
    facts: { data: [], returned: 0, limit: 50, truncated: false, count: null, count_basis: "not measured" },
  });
  assert.equal(memory.declared, "project:proj-7");
  assert.equal(memory.key, "project:proj-7");
  assert.equal(memory.source, "declared");
  assert.equal(memory.bot_id, "bot-1");
  assert.equal(memory.item_count, 0, "a measured zero item count stays 0");
});

test("an unreported memory count is null, never zero", () => {
  const memory = botDetail.normalizeBotMemory({});
  assert.equal(memory.item_count, null);
  assert.equal(memory.items, null, "an absent item list is not an empty one");
  assert.equal(memory.facts, null, "an absent fact list is not an empty one");
  assert.equal(memory.facts_count, null);
  assert.equal(memory.declared, null, "an absent scope is never defaulted client-side");
});

test("a sent-empty memory list stays distinct from an absent one", () => {
  const memory = botDetail.normalizeBotMemory({
    items: { data: [] },
    facts: { data: [] },
  });
  assert.deepEqual(memory.items, []);
  assert.deepEqual(memory.facts, []);
});

test("facts keep their state and the server's own count basis", () => {
  const memory = botDetail.normalizeBotMemory({
    facts: {
      data: [{ id: "f1", tier: "semantic", content: "likes tea", state: "supported", confidence: 0.8 }],
      returned: 1,
      limit: 50,
      truncated: false,
      count: null,
      count_basis: "not measured: only the returned page and the limit are known",
    },
  });
  assert.equal(memory.facts[0].state, "supported");
  assert.equal(memory.facts[0].confidence, 0.8);
  assert.equal(memory.facts_count, null);
  assert.match(memory.facts_count_basis, /not measured/);
});

test("the clear answer reads its tiers and keeps an absent total null", () => {
  const cleared = botDetail.normalizeClearedMemory({
    cleared: 3,
    scope: "bot:bot-1",
    declared: "bot",
    tiers: [{ tier: "semantic", cleared: 3 }],
  });
  assert.equal(cleared.cleared, 3);
  assert.deepEqual(cleared.tiers, [{ tier: "semantic", cleared: 3 }]);
  assert.equal(botDetail.normalizeClearedMemory({}).cleared, null);
  assert.equal(botDetail.normalizeClearedMemory({}).tiers, null);
});

test("recall keeps an absent hit list null and an unreported count null", () => {
  const recall = botDetail.normalizeRecall({ tiers: ["semantic"] }, "tea");
  assert.equal(recall.hits, null);
  assert.equal(recall.count, null);
  assert.equal(recall.query, "tea");
  const hits = botDetail.normalizeRecall({ hits: [{ id: "h1", tier: "semantic", content: "tea" }], count: 1 }, "tea");
  assert.equal(hits.hits.length, 1);
  assert.equal(hits.count, 1);
});

/* ── Skills readers ────────────────────────────────────────────────────── */

test("an unrestricted skill selection keeps selected null, not an empty selection", () => {
  const skills = botDetail.normalizeBotSkills({ unrestricted: true, selected: null, authored: [] });
  assert.equal(skills.unrestricted, true);
  assert.equal(skills.selected, null);
  assert.deepEqual(skills.authored, []);
});

test("skill rows keep the state the server resolved and its catalog flags", () => {
  const skills = botDetail.normalizeBotSkills({
    selected: [{ name: "web-search", state: "missing", installed: true, catalog_enabled: false }],
    pending: [{ id: "p1", action: "create", name: "drafted", reason: "new" }],
  });
  assert.equal(skills.selected[0].state, "missing");
  assert.equal(skills.selected[0].installed, true);
  assert.equal(skills.selected[0].catalog_enabled, false);
  assert.equal(skills.pending[0].action, "create");
});

/* ── Channel readers ──────────────────────────────────────────────────── */

test("the channel roster reads the map shape and the array shape", () => {
  const fromMap = botDetail.channelRoster({ channels: { slack: { enabled: true, state: "ok" } } });
  assert.deepEqual(fromMap, [{ name: "slack", enabled: true, status: "ok" }]);
  const fromArray = botDetail.channelRoster({ channels: [{ id: "discord", enabled: false }] });
  assert.deepEqual(fromArray, [{ name: "discord", enabled: false, status: null }]);
});

test("a channel without a binding is null, not an invented empty binding", () => {
  const roster = { name: "slack", enabled: true, status: "ok" };
  assert.equal(botDetail.normalizeChannelBinding(roster, { channel: "slack", binding: null }), null);
  const binding = botDetail.normalizeChannelBinding(roster, {
    channel: "slack",
    binding: { channel: "slack", bot_id: "bot-1", allowed_users: [] },
  });
  assert.equal(binding.bot_id, "bot-1");
  assert.deepEqual(binding.allowed_users, [], "a cleared allowlist is empty, not absent");
  assert.equal(
    botDetail.normalizeChannelBinding(roster, { binding: { bot_id: "bot-1" } }).allowed_users,
    null,
    "an omitted allowlist is not an empty one",
  );
});

/* ── Profile extras ───────────────────────────────────────────────────── */

test("the profile extras read the record id and caps, never defaulting them", () => {
  const extras = botDetail.normalizeRouteExtras({ data: { id: "bot-1", max_concurrency: 4, budget: { usd: 5 } } });
  assert.equal(extras.id, "bot-1");
  assert.equal(extras.max_concurrency, 4);
  assert.deepEqual(extras.budget, { usd: 5 });
  const absent = botDetail.normalizeRouteExtras({});
  assert.equal(absent.id, null);
  assert.equal(absent.max_concurrency, null);
  assert.equal(absent.budget, null);
});

/* ── Panel honesty pins ───────────────────────────────────────────────── */

test("the memory tab's clear is destructive behind ConfirmDialog with a pending state", () => {
  assert.match(memoryTab, /<ConfirmDialog/);
  assert.match(memoryTab, /destructive/);
  assert.match(memoryTab, /onConfirm=\{runClear\}/);
  assert.match(memoryTab, /await clearBotMemory\(name, name\)/);
  // The pending state is ConfirmDialog's own (it disables and labels the
  // confirm while the promise is in flight) - the panel does not fake it.
  assert.match(memoryTab, /confirmOpen/);
});

test("delete and archive confirm through ConfirmDialog, not an inline menu block", () => {
  const header = read("../../src/components/bots/hub/AgentHubHeader.tsx");
  assert.match(header, /<ConfirmDialog[\s\S]*?onConfirm=\{onConfirmArchive\}/);
  assert.match(header, /<ConfirmDialog[\s\S]*?onConfirm=\{onConfirmDelete\}[\s\S]*?destructive/);
  assert.doesNotMatch(header, /data-menu-confirm/, "the inline menu confirmation is gone");
  // A refusal keeps the dialog open with its reason instead of closing as if
  // the action had succeeded.
  assert.match(view, /throw err;/);
});

test("the memory tab offers no dead control", () => {
  // Recall is disabled without a scope key or a query; clear is disabled for
  // an unknown or operator-owned scope, each with the reason in the title.
  assert.match(memoryTab, /disabled=\{recalling \|\| !recallQuery\.trim\(\) \|\| scopeKey === null\}/);
  assert.match(memoryTab, /disabled=\{!clearable\}/);
  assert.match(memoryTab, /The operator's workspace scope cannot be cleared/);
});

test("counts equal the rows rendered or are marked as a cap", () => {
  assert.match(memoryTab, /m\.item_count > shown/);
  assert.match(memoryTab, /the page is capped, not the whole scope/);
  assert.match(memoryTab, /m\.facts_truncated === true/);
  assert.match(memoryTab, /capped at the limit/);
  assert.match(skillsTab, /workspace\.selected\.length/);
  assert.match(skillsTab, /workspace\.authored\.length/);
  assert.match(skillsTab, /workspace\.pending\.length/);
  assert.match(accessTab, /value\.bindings\.length/);
  assert.match(accessTab, /CHANNEL_BINDING_READ_CAP/);
});

test("the access tab names the sandbox's absence instead of showing an empty policy", () => {
  assert.match(accessTab, /SECTION_TITLES\.sandboxPolicy/);
  assert.match(accessTab, /no per-bot sandbox-policy read/i);
  // The absence is a sentence with its reason, never a null row that the
  // primitive could silently turn into an empty policy.
  assert.match(accessTab, /not available yet/);
  assert.doesNotMatch(accessTab, /label="Per-bot sandbox policy" value=\{null\}/);
  // The channels read has its own retry, and only the newest read may publish:
  // a retry bumps a monotonic token that the in-flight read checks before it
  // lands, so a slow answer cannot overwrite a newer one.
  assert.match(accessTab, /onClick=\{retry\}/);
  assert.match(accessTab, /token\.current !== t/);
  assert.match(accessTab, /useBotDetailRead\(botId, fetchBotChannelBindings\)/);
  // A failed channel read stays a failure with its reason; it never becomes
  // an empty binding list.
  assert.match(accessTab, /state=\{sectionReadState\(channels\)\}/);
  assert.match(sharedDetail, /if \(read\.state === "error"\) return \{ state: "error", reason: read\.reason \}/);
  assert.match(sharedDetail, /The gateway said:/);
  assert.match(accessTab, /value\.failures\.length > 0/);
});

test("the skills tab separates selected from authored and says which is which", () => {
  assert.match(skillsTab, /SECTION_TITLES\.skillCatalog/);
  assert.match(skillsTab, /SECTION_TITLES\.authoredSkills/);
  assert.match(skillsTab, /SECTION_TITLES\.skillPending/);
  assert.match(skillsTab, /unrestricted === true/);
  assert.match(skillsTab, /not an empty\s+selection/);
  assert.match(skillsTab, /not offered here/);
});

test("the view carries the nine panels' real content", () => {
  // Each named section is rendered through its owning tab panel.
  const panelOf = (tab) => {
    const start = view.indexOf(`<TabPanel tab="${tab}"`);
    assert.ok(start !== -1, `missing ${tab} panel`);
    const next = view.indexOf("<TabPanel tab=", start + 1);
    return view.slice(start, next === -1 ? view.length : next);
  };
  assert.match(panelOf("access"), /<CapabilityScopePanel/);
  assert.match(panelOf("access"), /<BotAccessTab/);
  assert.match(panelOf("memory"), /<BotMemoryTab/);
  assert.match(panelOf("skills"), /<BotSkillsTab/);
  assert.match(panelOf("learning"), /<BotEvolutionPanel/);
  assert.match(panelOf("settings"), /<BotSettingsPanel/);
  assert.match(panelOf("settings"), /<BotModelConfigPanel/);
  assert.match(panelOf("settings"), /<BotSubagentPresetControl/);
  assert.match(panelOf("settings"), /SECTION_TITLES\.lockedFields/);
  assert.match(panelOf("settings"), /reason=/);
  assert.match(panelOf("organization"), /SECTION_TITLES\.swarms/);
  assert.match(panelOf("organization"), /SECTION_TITLES\.projects/);
  assert.match(panelOf("work"), /SECTION_TITLES\.directMessages/);
  assert.match(panelOf("overview"), /SECTION_TITLES\.ownership/);
});
