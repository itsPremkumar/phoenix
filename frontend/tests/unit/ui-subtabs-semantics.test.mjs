// ui-subtabs-semantics.test.mjs - SubTabs is a tab strip, not a row of buttons.
//
// The shared `SubTabs` primitive rendered plain <button>s: no tablist, no tab
// role, no selected state for assistive tech (the active tab was conveyed by
// background colour alone). The component is transpiled and rendered through
// react-dom/server here, so the assertions read the real emitted markup.
import assert from "node:assert/strict";
import test from "node:test";
import { createRenderHarness } from "./_render-harness.mjs";

const renderHarness = createRenderHarness(import.meta.url);
const { tabsUrl } = await renderHarness.loadTabsPrimitives();
const { ui, h, renderToStaticMarkup } = await renderHarness.loadUiPrimitives({ tabsUrl });
const { SubTabs, nextSubTabId, subTabIds } = ui;

const tabs = [
  { id: "proposals", label: "Proposals" },
  { id: "authoring", label: "Authoring" },
];

const markup = renderToStaticMarkup(
  h(SubTabs, {
    id: "workshop",
    value: "proposals",
    onChange: () => {},
    ariaLabel: "Workshop view",
    tabs,
  }),
);

test("SubTabs is an ARIA tablist with a name", () => {
  assert.match(markup, /role="tablist"/, "the strip declares the tablist role");
  assert.match(markup, /aria-label="Workshop view"/, "the tablist is named");
});

test("every SubTab is a tab and the active one is announced", () => {
  const buttons = [...markup.matchAll(/<button\b[^>]*>[\s\S]*?<\/button>/g)].map(
    (match) => match[0],
  );
  assert.equal(buttons.length, 2, "both tabs render");
  for (const button of buttons) {
    assert.match(button, /role="tab"/, "each control is a tab");
  }
  assert.match(buttons[0], /aria-selected="true"/, "the active tab is selected");
  assert.match(buttons[1], /aria-selected="false"/, "an inactive tab is not");
  assert.match(buttons[0], /Proposals/);
  assert.match(buttons[1], /Authoring/);
});

test("each tab has an id and controls the panel region", () => {
  const ids = subTabIds("workshop", "proposals");
  assert.deepEqual(ids, { tab: "workshop-tab-proposals", panel: "workshop-panel" });
  assert.match(markup, /id="workshop-tab-proposals"/, "the tab is addressable");
  assert.match(markup, /id="workshop-tab-authoring"/, "every tab has an id");
  assert.equal(
    [...markup.matchAll(/aria-controls="workshop-panel"/g)].length,
    2,
    "every tab points at the panel region it drives",
  );
});

test("the strip has exactly one roving tab stop", () => {
  const stops = [...markup.matchAll(/<button\b[^>]*\btabindex="(-?\d+)"[^>]*>/g)].map(
    (match) => match[1],
  );
  assert.deepEqual(stops, ["0", "-1"], "only the active tab is in the Tab order");
});

test("arrow keys wrap and Home/End jump within the strip", () => {
  assert.equal(nextSubTabId(tabs, "proposals", "ArrowRight"), "authoring");
  assert.equal(nextSubTabId(tabs, "authoring", "ArrowRight"), "proposals", "ArrowRight wraps");
  assert.equal(nextSubTabId(tabs, "proposals", "ArrowLeft"), "authoring", "ArrowLeft wraps");
  assert.equal(nextSubTabId(tabs, "authoring", "Home"), "proposals");
  assert.equal(nextSubTabId(tabs, "proposals", "End"), "authoring");
  assert.equal(nextSubTabId(tabs, "proposals", "Enter"), null, "other keys are not hijacked");
  assert.equal(
    nextSubTabId([], "proposals", "ArrowRight"),
    null,
    "an empty strip has nowhere to go",
  );
});
