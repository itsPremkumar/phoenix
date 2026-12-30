// scheduled-view.test.mjs — the Scheduled page is navigable and honest.
//
// The page answers three separate questions: what is scheduled, how do I make
// another one, and what actually ran? Each is a real domain, so each is a
// PageTabs tab with its own panel. The rest of this file pins the promises the
// old single-scroll page made and the restructure must not quietly drop:
// every read, every action, and the distinction between "empty" and "failed".
//
// node --test tests/unit/scheduled-view.test.mjs — no server, no browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");
const section = read("../../src/components/sections/ScheduledSection.tsx");
const registry = read("../../src/lib/workspace-view.ts");
const sectionLoaders = read("../../src/lib/workspace-registry.ts");
const sectionTabs = read("../../src/components/sections/section-tabs.tsx");
const tabPanel = read("../../src/components/sections/SectionTabPanel.tsx");

// The full Tailwind default palette under every utility that paints a colour.
// Agent tokens are not in this set (`agent` is not a family), so any hit is a
// class that bypasses the semantic layer.
const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/** A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`. */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)\s[])/;

/** Comments mention classes and syntax by name; only code is swept. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

test("the section is registered and lazily loaded for the scheduled view id", () => {
  assert.match(registry, /id: "scheduled",[\s\S]*?label: "Scheduled"/);
  assert.match(
    sectionLoaders,
    /import\("@\/components\/sections\/ScheduledSection"\)\.then\(\(m\) => \(\{ default: m\.ScheduledSection \}\)\)/,
  );
});

test("the page opens with PageHeader and groups its domains in PageTabs", () => {
  // The shared skeleton every migrated page uses: one h1 from PageHeader, the
  // domain strip from PageTabs, and one labelled tabpanel per domain.
  assert.match(section, /import\s*\{[^}]*PageHeader[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(section, /import\s*\{[^}]*SectionPageTabs[^}]*\}\s*from\s*"\.\/section-tabs"/);
  assert.match(section, /<PageHeader\b[\s\S]*?title="Scheduled"/);
  assert.match(section, /<SectionPageTabs\b[\s\S]*?ariaLabel="Scheduled domains"/);
  assert.match(tabPanel, /role="tabpanel"/);
});

test("the three domains are the schedules, the create form and the run history", () => {
  for (const label of ["Schedules", "New schedule", "Run history"]) {
    assert.match(section, new RegExp(`label: "${label}"`), `${label} is a domain tab`);
  }
  assert.equal(
    (section.match(/id: "(?:schedules|new|history)"/g) ?? []).length,
    3,
    "exactly three domains",
  );
});

test("each panel is named by its tab and stays mounted when inactive", () => {
  // The strip and its panels share one id base through `pageTabIds`, so a tab
  // controls the panel it really renders. Inactive panels are hidden, never
  // unmounted: a half-written schedule and the selected run history survive a
  // tab switch.
  assert.match(
    sectionTabs,
    /<SectionTabPanelById[\s\S]*?id=\{props\.id\}[\s\S]*?baseId=\{props\.baseId\}/,
  );
  assert.match(tabPanel, /const ids = pageTabIds\(props\.baseId, props\.id\);/);
  assert.match(tabPanel, /id=\{ids\.panel\}/);
  assert.match(tabPanel, /labelledBy=\{ids\.tab\}/);
  assert.match(tabPanel, /hidden=\{!props\.active\}/);
});

test("every existing read and action survives the restructure", () => {
  for (const pin of [
    /listScheduledTasks\(\)/,
    /createScheduledTask\(\{/,
    /previewCron\(/,
    /taskRuns\(id\)/,
    /pauseTask\(t\.id\)/,
    /resumeTask\(t\.id\)/,
    /triggerTask\(t\.id\)/,
    /deleteTask\(target\.id\)/,
    /RefreshCw className="size-3\.5" \/> Refresh/,
    /Plus className="size-3\.5" \/> New schedule/,
    /Preview next runs\s*<\/Btn>/,
    /"Save schedule"/,
    /"Run now"/,
    /"Run history"/,
    /const label = paused \? "Resume" : "Pause";/,
    /<Icon className="size-3\.5" \/> \{label\}/,
    /Trash2 className="size-3\.5" \/> Delete/,
  ]) {
    assert.match(section, pin, `missing retained behavior: ${pin}`);
  }
});

test("the read states stay distinct: a failed read is never an empty list", () => {
  // The list read owns its error/loading/empty states through StateBoundary…
  assert.match(section, /<StateBoundary[\s\S]*?error=\{listError\}/);
  assert.match(section, /empty=\{!loading && tasks\.length === 0\}/);
  assert.match(section, /title="Nothing scheduled"/);
  // …and the run history read owns its own, beside its own rows.
  assert.match(section, /error=\{runsError\}/);
  assert.match(section, /No runs recorded yet\./);
  assert.match(section, /Loading run history…/);
});

test("the empty-state action still opens the create form", () => {
  assert.match(
    section,
    /title="Nothing scheduled"[\s\S]*?action=\{\s*<Btn\s+onClick=\{\(\) => setTab\("new"\)\}\s*>/,
  );
});

test("a stale next_run_at is not called the next run", () => {
  // The row printed `next: <stored timestamp>` unconditionally: a paused or
  // completed job advertised a run that will never happen, and an overdue
  // active job looked scheduled.
  assert.match(section, /export function nextRunLabel\(/);
  assert.match(
    section,
    /task\.status === "paused" \|\| task\.status === "completed" \|\| task\.status === "failed"/,
  );
  assert.match(section, /not scheduled \(\$\{task\.status\}\); stored next run:/);
  assert.match(section, /next run overdue since/);
  assert.match(section, /next run unreadable/);
  // The unconditional interpolation is gone; the row goes through the helper.
  assert.match(
    section,
    /\{describeSchedule\(t\)\}\s*\{t\.timezone \? ` • \$\{t\.timezone\}` : ""\}\s*\{nextRunLabel\(t\)\}/,
  );
});

test("a schedule's Run history action still reads that schedule's runs", () => {
  assert.match(section, /onClick=\{\(\) => onRuns\(t\.id\)\}/);
  assert.match(
    section,
    /\{selectedTask\?\.title \?\? runsFor\}/,
    "the history panel names the schedule it is reading",
  );
});

test("no raw palette class, no suppressed check and no non-null assertion", () => {
  const code = stripComments(section);
  assert.doesNotMatch(code, RAW_PALETTE, "raw palette class");
  assert.doesNotMatch(
    code,
    /@ts-ignore|@ts-expect-error|eslint-disable|\bas any\b/,
    "suppressed check",
  );
  assert.doesNotMatch(code, NON_NULL_ASSERTION, "non-null assertion");
});
