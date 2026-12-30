// shell-copy-vocabulary.test.mjs - W7: one vocabulary for absent values, one
// empty-state pattern, named controls, and a documented back/crumb pattern.
//
// The rule this file pins:
//   - "not reported" is about a MEASUREMENT: the server did not answer, the
//     field was absent, the read failed. A retry may change it.
//   - "not set" is about CONFIGURATION: nothing has been configured yet. Only
//     configuring it can change it.
// They were used interchangeably, which sends the operator to the wrong next
// step. `reportedText` / `configuredText` in `components/ui.tsx` are the one
// owner of the words; these tests drive the real exports and pin the call
// sites that used to confuse them.
//
// node --test tests/unit/shell-copy-vocabulary.test.mjs - no server, no browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const dataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;
const stripComments = (source) =>
  source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");

/* ── The real ui module: the words and the two helpers ──────────────────── */

// ui.tsx imports browser focus/scroll helpers; server-side tests do not
// exercise those effects, so they get explicit no-op hooks rather than an
// unresolved `@/lib/a11y` alias inside a data: module.
const a11yUrl = dataUrl("export function useFocusTrap() {} export function useScrollLock() {}");
// ui.tsx renders the shared tab pill from primitives/Tabs; this suite only
// reads the reported/configured helpers, so the import only has to resolve.
const tabsUrl = dataUrl(
  "export const TAB_FOCUS = ''; export const TAB_DISABLED = ''; export function TabCount(props) { return props.count; }",
);
const uiUrl = dataUrl(
  transpile(read("../../src/components/ui.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`)
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/a11y"/, `from "${a11yUrl}"`)
    .replace(/from\s+"\.\/primitives\/Tabs"/, `from "${tabsUrl}"`),
);
const ui = await import(uiUrl);

test("the two markers are different words, and each helper owns one", () => {
  assert.equal(ui.NOT_REPORTED, "not reported");
  assert.equal(ui.NOT_SET, "not set");
  assert.notEqual(ui.NOT_REPORTED, ui.NOT_SET);
});

test("reportedText speaks only for measurements", () => {
  assert.equal(ui.reportedText(null), "not reported", "an absent field is not an empty value");
  assert.equal(ui.reportedText(undefined), "not reported");
  assert.equal(ui.reportedText("   "), "not reported", "whitespace is not a reported value");
  assert.equal(ui.reportedText("0"), "0", "a measured zero is a real answer");
  assert.equal(ui.reportedText("offline"), "offline");
});

test("configuredText speaks only for configuration", () => {
  assert.equal(ui.configuredText(null), "not set", "nothing configured is not a failed read");
  assert.equal(ui.configuredText(undefined), "not set");
  assert.equal(ui.configuredText(""), "not set");
  assert.equal(ui.configuredText("piper"), "piper");
});

test("the distinction is documented where the words live", () => {
  const source = read("../../src/components/ui.tsx");
  const doc = source.slice(0, source.indexOf("export const NOT_REPORTED"));
  assert.match(doc, /MEASUREMENT/, "the doc must name the measurement case");
  assert.match(doc, /CONFIGURATION/, "the doc must name the configuration case");
  assert.match(doc, /retry/, "the doc must say a retry can change a missing measurement");
});

/* ── The call sites that used to confuse them ───────────────────────────── */

const SETTINGS = read("../../src/components/sections/SettingsSection.tsx");
const INTEGRATION = read("../../src/components/sections/IntegrationSection.tsx");
const SYSTEM = read("../../src/components/sections/SystemSection.tsx");

test("Settings: wake word is configuration, threshold and armed-by-default are readings", () => {
  // Wake word engine: nothing configured -> "not set" (was the ad-hoc "unset").
  assert.match(SETTINGS, /configuredText\(wake\?\.engine\)/);
  assert.doesNotMatch(SETTINGS, /wake_word\?\.engine \?\? "unset"/);
  // Threshold: a bare dash said nothing about what was missing.
  assert.match(SETTINGS, /reportedText\(wake\?\.threshold\?\.toString\(\)\)/);
  assert.doesNotMatch(SETTINGS, /wake_word\?\.threshold \?\? "—"/);
  // A null armed_default is not "no": only a reported false is.
  assert.match(SETTINGS, /function yesNo\(value: boolean \| null \| undefined\): string/);
  assert.match(SETTINGS, /if \(value === null \|\| value === undefined\) return NOT_REPORTED;/);
  assert.match(SETTINGS, /yesNo\(wake\?\.armed_default\)/);
});

test("Settings: an unreported follow-up-suggestions flag is not 'Unknown'", () => {
  assert.match(SETTINGS, /suggestionsState === false\s*\? "Off by server"\s*:\s*NOT_REPORTED/);
});

test("Settings: failed actions render through ErrorBox, not a success-toned notice", () => {
  assert.match(SETTINGS, /\{actionError && <ErrorBox message=\{actionError\} \/>\}/);
  for (const failure of [
    "Theme could not be saved",
    "Density could not be saved",
    "Model change could not be saved",
    "local cache could not be cleared",
    "name was not saved",
    "name was not cleared",
  ]) {
    assert.match(SETTINGS, new RegExp(failure), `${failure} must still be disclosed`);
    assert.doesNotMatch(
      SETTINGS,
      new RegExp(`flash\\([^\\n]*${failure}`),
      `${failure} must not be flashed as a success notice`,
    );
  }
});

test("Settings: the model read is no longer swallowed into a fallback list", () => {
  assert.doesNotMatch(SETTINGS, /fetchAvailableModels\(\)\.catch\(\(\) => BUILTIN_FREE_MODELS\)/);
});

/* ── One empty-state pattern ────────────────────────────────────────────── */

test("the shared EmptyState standard is title + one-line reason + optional action", () => {
  const source = read("../../src/components/ui.tsx");
  assert.match(source, /export function EmptyState\(props: \{/);
  assert.match(source, /title: string;/);
  assert.match(source, /hint\?: string \| undefined;/);
  assert.match(source, /action\?: React\.ReactNode;/);
});

test("Settings renders its empty states through EmptyState", () => {
  assert.match(SETTINGS, /title="No models listed"/);
  assert.match(SETTINGS, /title="No models match this filter"/);
  assert.match(SETTINGS, /title="No providers match this filter"/);
  assert.match(SETTINGS, /title="No subsystem probes"/);
  assert.match(SETTINGS, /title="No coverage reported"/);
  assert.doesNotMatch(SETTINGS, /No models currently listed/);
  assert.doesNotMatch(SETTINGS, /No providers match this filter\. Choose another category/);
});

test("Integration never turns a measured empty list into 'none reported'", () => {
  // The inventory parser requires these lists, so `[]` is the server saying
  // "none" - "none reported" would claim it said nothing.
  assert.doesNotMatch(stripComments(INTEGRATION), /"none reported"/);
  assert.match(INTEGRATION, /plugin\.dependencies\.join\(", "\) : "none"/);
  assert.match(INTEGRATION, /plugin\.capabilities\.join\(", "\) : "none"/);
});

test("Integration does not render a zero-denominator ratio as 0%", () => {
  assert.match(INTEGRATION, /cov\.total === 0 \?/);
  assert.match(INTEGRATION, /No entries of this class are declared by the manifest\./);
});

test("System does not render a 0/0 readiness ratio or a count before its read", () => {
  assert.match(SYSTEM, /const capabilitySummary =/);
  assert.match(SYSTEM, /"none to probe"/);
  assert.match(SYSTEM, /probes\.length === 0/);
  assert.doesNotMatch(SYSTEM, /Live capabilities \(\$\{online\}\/\$\{probes\.length\} ready\)/);
  assert.match(SYSTEM, /commandsLoading \|\| commandsError \? NOT_REPORTED : commands\.length/);
  assert.match(SYSTEM, /serversLoading \|\| serversError \? NOT_REPORTED : servers\.length/);
});

/* ── Named controls and keyboard ───────────────────────────────────────── */

const SHELL = {
  "AppRail.tsx": read("../../src/components/shell/AppRail.tsx"),
  "CommandPalette.tsx": read("../../src/components/shell/CommandPalette.tsx"),
  "CommandPaletteHost.tsx": read("../../src/components/shell/CommandPaletteHost.tsx"),
};

test("the shell's icon-only controls all carry an accessible name", () => {
  const rail = SHELL["AppRail.tsx"];
  // The collapse control names its action and its state.
  assert.match(
    rail,
    /aria-label=\{collapsed \? "Expand the navigation" : "Collapse the navigation"\}/,
  );
  // A rail row is icon-only below md / when collapsed, and keeps its label.
  assert.match(rail, /aria-label=\{iconOnly \? entry\.label : undefined\}/);
  // The badge dot is decoration, not a control, and says so.
  assert.match(rail, /aria-hidden="true"[\s\S]{0,120}rounded-full bg-primary/);
  // Palette options are buttons with their visible label as the name.
  const palette = SHELL["CommandPalette.tsx"];
  assert.match(palette, /<span className="truncate">\{entry\.label\}<\/span>/);
});

test("keyboard: Ctrl/Cmd+K opens the palette and Escape closes overlays", () => {
  const host = SHELL["CommandPaletteHost.tsx"];
  const palette = SHELL["CommandPalette.tsx"];
  assert.match(host, /event\.metaKey \|\| event\.ctrlKey/);
  assert.match(host, /event\.key\.toLowerCase\(\) !== "k"/);
  assert.match(host, /isEditableTarget\(event\.target\)/);
  assert.match(palette, /event\.key === "Escape"/);
  // Escape is handled before the list keys, so a focused option cannot trap it.
  assert.ok(
    palette.indexOf('event.key === "Escape"') < palette.indexOf('event.key === "ArrowDown"'),
    "Escape must be handled before the arrow keys",
  );
  // The chord is a toggle, guarded against key repeat.
  assert.match(palette, /if \(event\.repeat\) return;/);
});

/* ── The documented back/crumb pattern ─────────────────────────────────── */

test("PageCrumb documents and implements the working bot-profile breadcrumb", () => {
  const source = read("../../src/components/ui.tsx");
  assert.match(source, /export function PageCrumb\(/);
  assert.match(source, /aria-label="Breadcrumb"/);
  assert.match(source, /aria-current="page"/);
  // The parent is a named control, not an icon-only arrow.
  assert.match(source, /<span aria-hidden="true">←<\/span> \{props\.parent\}/);
  // The doc must point at the working reference and state the apply rule.
  assert.match(source, /AgentHubHeader/);
  assert.match(source, /Apply it only where a page has a parent/);
});

test("Settings uses the crumb where it renders a nested page header", () => {
  assert.match(SETTINGS, /<PageCrumb\s+parent="Chat"\s+current="Settings"/);
  assert.doesNotMatch(SETTINGS, /aria-label="Back to Chat"/);
});

/* ── House rules for the files this lane touched ───────────────────────── */

test("the touched files keep the house rules", () => {
  for (const [file, source] of Object.entries({
    "components/ui.tsx": read("../../src/components/ui.tsx"),
    "sections/SettingsSection.tsx": SETTINGS,
    "sections/IntegrationSection.tsx": INTEGRATION,
    "sections/SystemSection.tsx": SYSTEM,
  })) {
    const body = stripComments(source);
    assert.doesNotMatch(
      body,
      /@ts-ignore|@ts-expect-error|eslint-disable/,
      `${file}: no suppressed check`,
    );
    assert.doesNotMatch(body, /\bas\s+any\b|\bas\s+unknown\s+as\b/, `${file}: no any cast`);
  }
});
