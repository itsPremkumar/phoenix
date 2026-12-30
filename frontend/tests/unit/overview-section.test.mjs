// overview-section.test.mjs - Phase 3 pilot A: the Overview on the page pattern.
//
// The Overview used to be a second view catalogue: a hand-written CARDS array
// (with its own titles, blurbs and groups) that drifted from the rail registry.
// This suite pins the opposite contract: the cards are derived from
// VIEW_REGISTRY through railGroups, the groups keep RAIL_GROUPS order, and
// every honesty state the old page carried survives the restyle - a null count
// is "not reported" (never 0), a failed subsystem is named, and a failed read
// still offers retry.
//
// node --test tests/unit/overview-section.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { instantiateCommonJsSource } from "../support/transitive-import-stubs.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const OVERVIEW_SRC = read("../../src/components/sections/OverviewSection.tsx");
const VIEW_SRC = read("../../src/lib/workspace-view.ts");

/**
 * Execute OverviewSection.tsx with the registry real and every UI module
 * stubbed. The exported derivations are plain data and never touch React, so
 * the card set and the count wording can be asserted by running them instead
 * of regex-reading the source.
 */
function loadOverviewSection(workspaceView) {
  const source = ts.transpileModule(OVERVIEW_SRC, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.CommonJS,
      jsx: ts.JsxEmit.ReactJSX,
    },
  }).outputText;
  const exports = {};
  const require = (id) => (id === "@/lib/workspace-view" ? workspaceView : {});
  new Function("exports", "module", "require", source)(exports, { exports }, require);
  return exports;
}

/** Blank out comments before class-name and banned-construct scanning. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)\s[])/;

test("the overview derives its cards from the rail registry, not a local catalogue", () => {
  const body = stripComments(OVERVIEW_SRC);
  assert.doesNotMatch(body, /\bCARDS\b/, "the local CARDS array must be gone");
  assert.doesNotMatch(body, /\bAtlasCard\b/, "the local AtlasCard type must be gone");
  assert.match(
    body,
    /import\s*\{[^}]*railGroups[^}]*\}\s*from\s*"@\/lib\/workspace-view"/s,
    "railGroups is the grouping source",
  );
  assert.match(body, /\bVIEW_REGISTRY\b/, "the cards come from the one registry");
  assert.match(body, /\bworkspaceViewUrl\b/, "each card links through the shared URL builder");
});

test("every registered view is reachable from the derived cards exactly once", () => {
  const view = instantiateCommonJsSource(VIEW_SRC, { "lucide-react": {} });
  const overview = loadOverviewSection(view);
  const cards = overview.overviewGroups().flatMap((group) => group.cards);
  assert.deepEqual(
    cards.map((card) => card.view).sort(),
    view.VIEW_REGISTRY.map((entry) => entry.id).sort(),
    "the derived cards must cover the whole registry",
  );
  assert.equal(
    new Set(cards.map((card) => card.view)).size,
    cards.length,
    "a view is listed twice",
  );
});

test("cards that measure a live domain map to it", () => {
  const view = instantiateCommonJsSource(VIEW_SRC, { "lucide-react": {} });
  const overview = loadOverviewSection(view);
  const domains = overview
    .overviewGroups()
    .flatMap((group) => group.cards)
    .filter((card) => card.domain !== null)
    .map((card) => card.domain);
  assert.deepEqual([...domains].sort(), [
    "agents",
    "bots",
    "channels",
    "memory",
    "projects",
    "runs",
    "scheduled",
    "skills",
    "workflows",
  ]);
});

test("group headings render in RAIL_GROUPS order", () => {
  const view = instantiateCommonJsSource(VIEW_SRC, { "lucide-react": {} });
  const overview = loadOverviewSection(view);
  assert.deepEqual(
    overview.overviewGroups().map((group) => group.id),
    view.RAIL_GROUPS.map((group) => group.id),
  );
  assert.match(OVERVIEW_SRC, /railGroups\(\)/, "the page reads the one registry grouping");
  assert.match(OVERVIEW_SRC, /\{group\.label\}/, "the heading is the registry group label");
});

test("a null domain count is 'not reported', never zero", () => {
  const view = instantiateCommonJsSource(VIEW_SRC, { "lucide-react": {} });
  const overview = loadOverviewSection(view);
  assert.match(overview.overviewCountBadge(null, null, false).text, /not reported/);
  assert.match(overview.overviewCountBadge(null, "gateway said no", false).text, /not reported/);
  assert.match(overview.overviewCountBadge(0, null, false).text, /0 live/);
  assert.match(
    overview.overviewCountBadge(null, "agents api disabled", true).text,
    /off by config/,
  );

  const body = stripComments(OVERVIEW_SRC);
  assert.doesNotMatch(body, /\?\?\s*0\b/, "no null-to-zero fallback");
  assert.doesNotMatch(body, /\|\|\s*0\b/, "no falsy-to-zero fallback");
});

test("the live read keeps its retaining lifecycle", () => {
  assert.match(OVERVIEW_SRC, /fetchOverview/, "the snapshot still comes from fetchOverview");
  assert.match(OVERVIEW_SRC, /useAsyncRead/, "the mount read is still the shared hook");
  assert.match(OVERVIEW_SRC, /keepPrevious:\s*true/, "the last snapshot survives a reload");
  assert.match(OVERVIEW_SRC, /byDomain/, "the domain map still feeds the cards");
});

test("a failed subsystem is named and a failed read offers retry", () => {
  assert.match(OVERVIEW_SRC, /failedNames\.length/, "the notice counts the failed reads");
  assert.match(
    OVERVIEW_SRC,
    /did not answer/,
    "the notice still says the subsystem did not answer",
  );
  assert.match(OVERVIEW_SRC, /failedNames\.join/, "the notice names them");
  assert.match(
    OVERVIEW_SRC,
    /<ErrorBox[\s\S]*?onRetry=\{reload\}/,
    "the error box keeps its retry",
  );
});

test("search filters by label, blurb and group and drops empty groups", () => {
  const view = instantiateCommonJsSource(VIEW_SRC, { "lucide-react": {} });
  const overview = loadOverviewSection(view);
  const all = overview.overviewGroups();
  for (const needle of ["memory", "run", "channel", "Home"]) {
    const groups = overview.filterOverviewGroups(all, needle);
    const cards = groups.flatMap((group) => group.cards);
    assert.ok(cards.length > 0, `"${needle}" must match something`);
    for (const card of cards) {
      const haystack = `${card.label} ${card.blurb} ${card.groupLabel}`.toLowerCase();
      assert.ok(
        haystack.includes(needle.toLowerCase()),
        `${card.view} matched "${needle}" but none of its label, blurb or group contains it`,
      );
    }
    assert.ok(
      groups.every((group) => group.cards.length > 0),
      "a filtered group is never empty",
    );
  }
  assert.deepEqual(overview.filterOverviewGroups(all, "zzz-no-match"), []);
  assert.match(OVERVIEW_SRC, /No view matches/, "the empty result is explicit");
});

test("each card is a keyboard-operable control with a visible focus ring and a group-qualified name", () => {
  const body = stripComments(OVERVIEW_SRC);
  assert.match(
    body,
    /href=\{workspaceViewUrl\(card\.view\)\}/,
    "the card is a real link to its view",
  );
  assert.match(body, /onKeyDown=/, "Space needs an explicit handler on a link");
  assert.match(body, /event\.key === " "/, "Space activates the card");
  assert.match(body, /focus-visible:ring-2/, "the focus ring is visible");
  assert.match(body, /focus-visible:ring-agent-line-focus/);
  assert.match(body, /aria-label=/, "the control has an accessible name");
  assert.match(body, /card\.label/, "the name includes the view label");
  assert.match(body, /card\.groupLabel/, "the name includes its group");
});

test("the page opens with the shared PageHeader, not a duplicate Section title", () => {
  assert.match(
    OVERVIEW_SRC,
    /import\s*\{[^}]*\bPageHeader\b[^}]*\}\s*from\s*"@\/components\/patterns"/,
    "PageHeader comes from the shared patterns",
  );
  assert.match(OVERVIEW_SRC, /<PageHeader[\s\S]*?title="Overview"/);
  assert.doesNotMatch(stripComments(OVERVIEW_SRC), /<Section\b/, "the old Section wrapper is gone");
});

test("the body is grouped into labelled tab panels that stay mounted", () => {
  const body = stripComments(OVERVIEW_SRC);
  const tabs = read("../../src/components/sections/section-tabs.tsx");
  const panel = read("../../src/components/sections/SectionTabPanel.tsx");
  // The shared skeleton: the domain strip comes from PageTabs, and each
  // domain renders one panel named by the same label table as its tab.
  assert.match(
    body,
    /<SectionPageTabs\b[\s\S]*?ariaLabel="Overview domains"/,
    "the domains use the shared section tab strip",
  );
  assert.match(body, /<SectionTabPanel\b/);
  assert.match(tabs, /<PageTabs\b/);
  assert.match(tabs, /<SectionTabPanelById/);
  assert.match(panel, /role="tabpanel"/);
  assert.match(
    panel,
    /aria-labelledby=\{props\.labelledBy\}/,
    "a panel is named by its controlling tab",
  );
  assert.match(panel, /hidden=\{!props\.active\}/, "inactive panels are hidden, not unmounted");
  assert.equal((body.match(/<SectionTabPanel\b/g) ?? []).length, 3, "three domains, three panels");
  for (const label of ["Atlas", "Snapshot", "Attention"]) {
    assert.ok(body.includes(label), `missing domain label ${label}`);
  }
  // The snapshot read keeps its four honest states in the panels that show it.
  assert.match(body, /<StateBoundary/, "the read is rendered through StateBoundary");
});

test("groups render as a responsive card grid and empty groups render nothing", () => {
  assert.match(OVERVIEW_SRC, /\bsm:grid-cols-2\b/);
  assert.match(OVERVIEW_SRC, /\blg:grid-cols-3\b/);
  assert.match(
    stripComments(OVERVIEW_SRC),
    /if \(group\.cards\.length === 0\) return null/,
    "an empty group renders nothing",
  );
});

test("the page uses semantic tokens and no suppressed or unsafe construct", () => {
  const body = stripComments(OVERVIEW_SRC);
  assert.doesNotMatch(body, RAW_PALETTE, "raw palette class");
  assert.doesNotMatch(body, /text-\[10px\]/, "10px type");
  assert.doesNotMatch(body, /window\.confirm/, "window.confirm");
  assert.doesNotMatch(body, /@ts-ignore|@ts-expect-error|eslint-disable/, "suppressed check");
  assert.doesNotMatch(body, /\bas\s+any\b|\bas\s+unknown\s+as\b/, "any cast");
  assert.doesNotMatch(body, NON_NULL_ASSERTION, "non-null assertion");
});
