import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

/**
 * Structural pins for the Agent Hub redesign of `/bots/:name`.
 *
 * These are source-level assertions on purpose: this suite has no DOM, so the
 * things worth pinning are the ones a screenshot cannot prove either way -
 * that no section was dropped in the move to tabs, that the tab order is the
 * promised one, that the settings panels are still mounted, and that the new
 * markup did not reintroduce the shortcuts the design system bans.
 *
 * A missing file reads as "" rather than throwing, so the first run fails on
 * the assertions (what is missing) instead of an ENOENT stack.
 */

const HUB_FILES = [
  "../../src/components/bots/hub/AgentHubHeader.tsx",
  "../../src/components/bots/hub/AgentHubSummary.tsx",
  "../../src/components/bots/hub/AgentHubTabs.tsx",
  "../../src/components/bots/hub/AgentHubCard.tsx",
  "../../src/components/bots/hub/agent-hub-sections.ts",
  "../../src/components/bots/hub/index.ts",
];
const VIEW_FILE = "../../src/components/bots/BotDetailView.tsx";

function read(relative) {
  try {
    return readFileSync(new URL(relative, import.meta.url), "utf8");
  } catch {
    return "";
  }
}

const view = read(VIEW_FILE);
const hub = Object.fromEntries(HUB_FILES.map((file) => [file, read(file)]));
const hubSource = Object.values(hub).join("\n");
const sections = hub["../../src/components/bots/hub/agent-hub-sections.ts"];

/**
 * Every section title the flat page rendered before the redesign, extracted
 * from the original `BotDetailView.tsx`. The redesign may move them into tabs
 * and cards, but not drop one.
 */
const ORIGINAL_SECTION_TITLES = [
  "Identity",
  "Soul",
  "Capabilities",
  "Skills & toolsets",
  "Working now",
  "Performance",
  "Liveness",
  "Projects",
  "Groups & subgroups",
  "Company employment",
  "Board tasks",
  "Chat history",
  "Direct messages",
  "Routines",
  "Evolution",
  "Organization position",
  "Fleet context",
  "Organization events",
];

/** Tailwind palette utilities are banned; the semantic tokens are not. */
const RAW_PALETTE =
  /\b(?:bg|text|border|from|to|via|ring|fill|stroke|outline|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|white|black)(?:-\d{2,3})?\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)\s[])/;

test("the hub files exist", () => {
  assert.ok(view.length > 0, "expected BotDetailView.tsx");
  for (const file of HUB_FILES) assert.ok(hub[file].length > 0, `expected ${file}`);
});

test("retention: every original section title survives the redesign", () => {
  const searchable = `${sections}\n${hubSource}`;
  for (const title of ORIGINAL_SECTION_TITLES) {
    assert.ok(searchable.includes(`"${title}"`), `expected a "${title}" section`);
  }
});

test("the tab list is Overview, Chats, Work, Organization, Settings in order", () => {
  const start = sections.indexOf("HUB_TABS");
  assert.ok(start !== -1, "expected a HUB_TABS declaration");
  const block = sections.slice(start, sections.indexOf("];", start));
  let cursor = -1;
  for (const label of ["Overview", "Chats", "Work", "Organization", "Settings"]) {
    const at = block.indexOf(`"${label}"`);
    assert.ok(at > cursor, `${label} is missing from HUB_TABS or out of order`);
    cursor = at;
  }
});

test("the settings panels are still mounted", () => {
  for (const panel of [
    "BotSettingsPanel",
    "BotModelConfigPanel",
    "BotScreenPanel",
    "BotEvolutionPanel",
  ]) {
    assert.match(view, new RegExp(`<${panel}\\b`), `expected ${panel} to stay rendered`);
  }
});

test("every tab panel stays mounted so its read keeps running", () => {
  for (const tab of ["overview", "chats", "work", "organization", "settings"]) {
    assert.match(view, new RegExp(`<TabPanel tab="${tab}"`), `expected a ${tab} panel`);
  }
  assert.match(view, /hidden=\{active !== tab\}/, "inactive tabs must be hidden, not unmounted");
});

test("the header has exactly one h1 and an Open chat action", () => {
  const header = hub["../../src/components/bots/hub/AgentHubHeader.tsx"];
  assert.equal((header.match(/<h1\b/g) ?? []).length, 1, "the page needs exactly one h1");
  assert.match(header, /Open chat/);
});

test("the overflow menu is keyboard operable and returns focus", () => {
  const header = hub["../../src/components/bots/hub/AgentHubHeader.tsx"];
  assert.match(header, /onKeyDown=\{onMenuKeyDown\}/, "the menu owns its key handling");
  assert.match(header, /event\.key === "Escape"/, "Escape must close the menu");
  assert.match(
    header,
    /moreButtonRef\.current\?\.focus\(\)/,
    "closing must return focus to the trigger",
  );
  assert.match(header, /ArrowDown/, "arrow keys move between menu controls");
  // Destructive actions no longer confirm inline in the menu: they open the
  // shared ConfirmDialog, whose focus policy puts the safe action first.
  assert.match(
    header,
    /<ConfirmDialog[\s\S]*?onConfirm=\{onConfirmDelete\}[\s\S]*?destructive/,
    "delete confirms through the destructive ConfirmDialog",
  );
});

test("identity is a definition list and timestamps keep the raw value in title", () => {
  assert.match(view, /<dl\b/, "expected a <dl>");
  assert.match(view, /<dt\b/, "expected <dt> rows");
  assert.match(view, /<dd\b/, "expected <dd> values");
  assert.match(
    view,
    /title=\{raw \?\? undefined\}/,
    "the raw timestamp must stay available as a title",
  );
  assert.match(
    view,
    /raw=\{b\.created_at\}/,
    "created_at must pass its raw value beside the readable one",
  );
});

test("no raw payload is left in an open pre", () => {
  const all = `${view}\n${hubSource}`;
  assert.doesNotMatch(all, /<pre\b/, "raw payloads must be readable rows or a collapsed <details>");
  assert.doesNotMatch(all, /<pre[^>]*>\s*\{[^}]*JSON\.stringify/);
});

test("no forbidden UI shortcuts in the new or modified files", () => {
  const files = [[VIEW_FILE, view], ...Object.entries(hub)];
  for (const [file, source] of files) {
    if (source.length === 0) continue;
    assert.doesNotMatch(source, /text-\[10px\]/, `${file}: no 10px type`);
    assert.doesNotMatch(source, RAW_PALETTE, `${file}: no raw palette class`);
    assert.doesNotMatch(source, /window\.confirm/, `${file}: no window.confirm`);
    assert.doesNotMatch(source, /@ts-ignore/, `${file}: no @ts-ignore`);
    assert.doesNotMatch(source, /@ts-expect-error/, `${file}: no @ts-expect-error`);
    assert.doesNotMatch(source, /\bas\s+any\b/, `${file}: no as any`);
    assert.doesNotMatch(source, /\bas\s+unknown\s+as\b/, `${file}: no as unknown as`);
    assert.doesNotMatch(source, NON_NULL_ASSERTION, `${file}: no non-null assertion`);
  }
});
