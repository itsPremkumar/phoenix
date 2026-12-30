// skills-view.test.mjs — the Skills page is reachable, navigable and keeps every surface.
//
// Three contracts, tested together because they fail together:
//
//  1. **Reachability.** The section is lazy-loaded from the section registry,
//     so a tab that is not wired is dead code.
//  2. **Navigation.** One h1 from PageHeader, the domain strip from PageTabs,
//     and one labelled tabpanel per domain that stays mounted when hidden.
//  3. **Retention.** Every read, action and sentence the page had before the
//     migration still exists. A restructure that drops the install form or the
//     proposal review buttons is a regression, not a redesign.
//
// node --test tests/unit/skills-view.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");

const section = read("../../src/components/sections/SkillsSection.tsx");
const sectionLoaders = read("../../src/lib/workspace-registry.ts");
const sectionTabs = read("../../src/components/sections/section-tabs.tsx");
const tabPanelFrame = read("../../src/components/sections/SectionTabPanel.tsx");
const sectionHelpers = read("../../src/components/sections/section-helpers.ts");
const sectionReadBoundary = read("../../src/components/sections/SectionReadBoundary.tsx");

/** Comments quote the anti-patterns these pins ban, so strip them first. */
function codeOnly(text) {
  return text
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/^\s*\/\/.*$/gm, "")
    .replace(/[ \t]+\/\/.*$/gm, "");
}

const code = codeOnly(section);

test("the section is valid TSX", () => {
  const out = ts.transpileModule(section, {
    compilerOptions: {
      jsx: ts.JsxEmit.ReactJSX,
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
    },
    reportDiagnostics: true,
    fileName: "SkillsSection.tsx",
  });
  const errors = (out.diagnostics ?? []).filter((d) => d.category === ts.DiagnosticCategory.Error);
  assert.deepEqual(
    errors.map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n")),
    [],
  );
});

/* ── Reachability ─────────────────────────────────────────────────────── */

test("the view registry lazy-loads this section", () => {
  assert.match(
    sectionLoaders,
    /import\("@\/components\/sections\/SkillsSection"\)\.then\(\(m\) => \(\{ default: m\.SkillsSection \}\)\)/,
  );
});

/* ── Navigation: the shared page patterns ─────────────────────────────── */

test("the page opens with PageHeader and groups its domains in PageTabs", () => {
  assert.match(section, /import\s*\{[^}]*PageHeader[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(section, /import\s*\{[^}]*PageTabs[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(section, /<PageHeader\b[\s\S]*?title="Skills"/);
  assert.match(section, /<PageTabs\b[\s\S]*?aria-label="Skills domains"/);
});

test("each domain is a labelled tabpanel that stays mounted when hidden", () => {
  // The strip and its panels share one id base, so the panel is named by the
  // tab that controls it. `hidden` (not unmount) keeps typed input and search.
  assert.match(section, /<SectionTabPanel id="library"/);
  assert.match(section, /<SectionTabPanel id="proposals"/);
  assert.match(sectionTabs, /SectionTabPanelById/);
  assert.match(tabPanelFrame, /role="tabpanel"/);
  assert.match(tabPanelFrame, /aria-labelledby=\{props\.labelledBy\}/);
  assert.match(tabPanelFrame, /hidden=\{!props\.active\}/);
  assert.match(tabPanelFrame, /const ids = pageTabIds\(props\.baseId, props\.id\)/);
});

test("the two domains are the skill library and the proposals", () => {
  for (const label of ["Skill library", "Proposals"]) {
    assert.match(section, new RegExp(`label: "${label}"`), `${label} is a domain tab`);
  }
});

test("a tab selection is narrowed back to the section's own union", () => {
  assert.match(section, /selectSectionTab\(SKILLS_TABS, id, setTab\)/);
  assert.match(sectionHelpers, /const next = pickSectionTab\(items, id\);/);
  assert.match(sectionHelpers, /if \(next\) setTab\(next\);/);
});

/* ── Retention: every pre-existing surface still exists ───────────────── */

test("the header sentence, controls and both forms are retained", () => {
  for (const pin of [
    "Skills are abilities the agent can use",
    "Switch off anything you don't need.",
    "Reload",
    "Search skills…",
    "Search skills",
    "Install a skill by name",
    "The name of a skill pack, e.g. a team-shared skill.",
    "skill-name…",
    "Skill name to install",
    "Install",
  ]) {
    assert.ok(section.includes(pin), `missing retained text or control: ${pin}`);
  }
});

test("the enabled count and the proposal review sentence are retained", () => {
  assert.match(section, /\{enabledCount\} of \{skills\.length\} enabled/);
  // The count is only a count when the read answered; a failed read says so.
  assert.match(
    section,
    /Review requested\s*\(\{readAnswered\s*\?\s*proposals\.length\s*:\s*"not read"\}\)\s*—\s*the agent\s+proposes new skills, you approve them\./,
  );
  assert.match(section, />\s*Approve\s*</);
  assert.match(section, />\s*Reject\s*</);
});

test("a failed proposals read rejects instead of rendering as zero proposals", async () => {
  // The client used to catch every failure and return [], which the page then
  // rendered as "No proposals waiting" - a failure wearing an empty state.
  const httpUrl = controllableHttpStubUrl();
  const skills = await import(moduleUrl("skills", { stubs: { "./http": httpUrl } }));
  const { setHttpHandler } = await import(httpUrl);
  setHttpHandler(() => {
    throw new Error("proposals store offline");
  });
  await assert.rejects(skills.listProposals(), /proposals store offline/);
  // An answered empty list is still a measured zero.
  setHttpHandler(() => ({ proposals: [] }));
  assert.deepEqual(await skills.listProposals(), []);
});

test("the library still filters on name and description", () => {
  assert.match(
    section,
    /`\$\{s\.name\} \$\{s\.description\}`\.toLowerCase\(\)\.includes\(search\.toLowerCase\(\)\)/,
  );
});

/* ── Reads and actions ────────────────────────────────────────────────── */

test("the one read still loads skills and proposals together", () => {
  assert.match(
    section,
    /runLoad\(\s*setLoading,\s*setError,\s*\(\) => Promise\.all\(\[\s*listSkills\(\),\s*listProposals\(\)\s*,?\s*\]\)/,
  );
  assert.match(sectionHelpers, /onSuccess\(await work\(\)\)/);
  assert.match(section, /setSkills\(s\);/);
  assert.match(section, /setProposals\(p\);/);
});

test("the toggle patches the row instead of replacing it with the partial response", () => {
  // The backend returns only {name, updated}; replacing the row blanked the
  // description and lost the enabled state until reload.
  assert.match(
    section,
    /prev\.map\(\(x\) => \(x\.name === s\.name \? \{ \.\.\.x, enabled: next \} : x\)\)/,
  );
  assert.match(section, /role="switch"/);
  assert.match(section, /aria-checked=\{s\.enabled\}/);
  assert.ok(
    section.includes(`aria-label={\`\${s.enabled ? "Disable" : "Enable"} skill \${s.name}\`}`),
  );
});

test("a skill the server marks missing renders as missing, not as an enabled switch", () => {
  // The route sends `missing: true` on a row it still records as installed
  // when the files are gone. A green switch would claim there is something to
  // turn off; the row must show the missing state instead.
  assert.match(section, /missing\?: boolean/);
  assert.match(section, /const missing = isMissing\(s\);/);
  assert.match(section, /\{missing \? \(/);
  assert.match(section, />\s*missing\s*</);
  // ...and a missing row does not inflate the enabled count.
  assert.match(section, /skills\.filter\(\(s\) => s\.enabled && !isMissing\(s\)\)\.length/);
  assert.match(section, /missingCount > 0 \? `[\s\S]*?\$\{missingCount\} missing from disk`/);
});

/* ── Honest states ────────────────────────────────────────────────────── */

test("each domain has its own loading, error and empty state", () => {
  assert.match(section, /<SectionReadBoundary/);
  assert.match(sectionReadBoundary, /loading=\{props\.loading && !props\.hasData\}/);
  assert.match(sectionReadBoundary, /error=\{!props\.hasData \? props\.error : null\}/);
  assert.match(
    sectionReadBoundary,
    /empty=\{!props\.loading && props\.error === null && \(props\.empty \?\? false\)\}/,
  );
  assert.match(sectionReadBoundary, /emptyState=\{props\.emptyState\}/);
  assert.match(sectionReadBoundary, /onRetry=\{props\.onRetry\}/);
});

test("a failed read never renders as an empty list", () => {
  // The empty branch is gated on `error === null`; the two empty hints keep
  // "the server has none" and "your search matched none" distinguishable.
  assert.match(
    section,
    /hint=\{\s*skills\.length === 0\s*\?\s*"The server reported no skills\."\s*:\s*"Try a different search\."\s*\}/,
  );
  assert.match(
    section,
    /<EmptyState\s+title="No proposals waiting"\s+hint="The agent has not proposed any new skills\."\s*\/>/,
    "the proposals empty state is its own honest sentence",
  );
});

test("tab counts appear only when the read actually answered", () => {
  assert.match(section, /const readAnswered = !loading && error === null;/);
  assert.match(section, /library: readAnswered \? skills\.length : null/);
  assert.match(section, /proposals: readAnswered \? proposals\.length : null/);
  assert.match(sectionHelpers, /count: counts\[item\.id\] \?\? null/);
});

/* ── House rules ──────────────────────────────────────────────────────── */

test("the page speaks the agent tokens, not the raw palette", () => {
  for (const banned of [
    "bg-white",
    "bg-primary",
    "bg-muted",
    "text-muted-foreground",
    "bg-card",
    "border-border",
  ]) {
    assert.ok(!code.includes(banned), `${banned} is raw palette; use the agent token`);
  }
});

test("no suppressed checks, any casts or non-null assertions", () => {
  assert.doesNotMatch(code, /@ts-ignore|@ts-expect-error|eslint-disable|\bas any\b/);
  assert.doesNotMatch(code, /\w!\./);
});
