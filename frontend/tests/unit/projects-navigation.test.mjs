// projects-navigation.test.mjs - the Projects page is navigable by domain.
//
// The detail pane used to be one uninterrupted column of cards. It is now one
// tab per domain over the same cards, and this file pins what a later
// "cleanup" could quietly break: every domain keeps a tab AND a labelled
// panel, a count is only claimed when the read behind it answered, and the
// list pane stays a single list instead of growing tabs it does not need.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/ProjectsSection.tsx", import.meta.url),
  "utf8",
);
const detailPanel = readFileSync(
  new URL("../../src/components/projects/project-detail-panel.tsx", import.meta.url),
  "utf8",
);

test("the page keeps PageHeader and the project page is navigated by PageTabs", () => {
  assert.match(section, /import \{ PageHeader, PageTabs, SettingsCard \}/);
  assert.match(section, /<PageHeader\b/);
  assert.match(section, /title="Projects"/);
  assert.match(section, /<PageTabs\b/);
  assert.match(section, /aria-label="Project detail sections"/);
  // The list and the project page are mutually exclusive now.
  assert.match(section, /\{!open && \(/);
  assert.match(section, /\{open && \(/);
});

test("every detail domain is a tab and a panel named by the same label table", () => {
  const domains = [
    ["overview", "Overview"],
    ["crew", "Crew"],
    ["details", "Details"],
    ["work", "Work"],
    ["messages", "Messages"],
    ["operations", "Operations"],
  ];
  for (const [id, label] of domains) {
    assert.match(
      detailPanel,
      new RegExp(`\\{ id: "${id}", label: "${label}" \\}`),
      `${id} is a tab`,
    );
    assert.match(detailPanel, new RegExp(`<DetailPanel tab="${id}"`), `${id} has a panel`);
  }
  // The panel is named by the tab's own label, never a second literal.
  assert.match(detailPanel, /aria-label=\{detailTabLabel\(props\.tab\)\}/);
  // One panel at a time: the selection decides which one renders.
  assert.match(detailPanel, /if \(props\.tab !== props\.active\) return null;/);
});

test("tab counts are only claimed when the read behind them answered", () => {
  const start = section.indexOf("const detailTabItems");
  const counts = section.slice(start, section.indexOf("return (", start));
  assert.match(counts, /entry\.id === "crew" && membersKnown/);
  assert.match(counts, /entry\.id === "work" && threadRows/);
  assert.match(counts, /entry\.id === "messages" && roomsView/);
  // A count of a failed or pending read is not zero: it is absent.
  assert.match(counts, /: null,/);
});

test("each independent detail read keeps its own boundary and reason", () => {
  assert.match(detailPanel, /<StateBoundary[\s\S]{0,260}loading=\{threadLoading\}/);
  assert.match(detailPanel, /<StateBoundary[\s\S]{0,260}loading=\{roomLoading\}/);
  assert.match(detailPanel, /error=\{threadError \? /);
  assert.match(detailPanel, /error=\{roomError \? /);
  // The server's own reason travels with the sentence, not a generic "failed".
  assert.match(detailPanel, /could not be read: \$\{threadError\}/);
  assert.match(detailPanel, /could not be read: \$\{roomError\}/);
});

test("the list page stays one list - no tabs forced onto it", () => {
  const list = section.slice(
    section.indexOf('<section aria-label="Find a project"'),
    section.indexOf("{open && ("),
  );
  assert.doesNotMatch(list, /<PageTabs\b/);
  assert.match(list, /<section aria-label="Find a project"/);
  // Filters sit above the list's own read states; they never replace them.
  assert.match(list, /<UnavailableNotice\s+what="the project list"/);
  assert.match(list, /<EmptyState/);
});
