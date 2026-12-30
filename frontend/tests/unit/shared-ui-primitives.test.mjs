// shared-ui-primitives.test.mjs — the exact-duplicate section primitives and
// mirrored helpers now have one owner each.
//
// `SubTabs` was byte-identical in `ForgeSection` and `ProtocolsSection`, and
// `Panel` was byte-identical in `RunInspectorSection` and `RunInspectorTimeline`
// (the latter even documented that it was reproducing the former's private
// copy). Both were re-measured as exact duplicates after comment/whitespace
// normalization, so the local copies are deleted rather than re-exported.
//
// Later duplicate batches moved the error-body capture to `lib/api-client.ts`,
// uptime/tone-class to `lib/vitals-format.ts`, the browser timezone to
// `lib/time.ts`, and both mention palettes' derivation to
// `components/chat/use-mention-palette.ts`.
// Each test below pins the canonical owner plus the import at every former copy
// site, so a local re-definition fails here.
//
// Divergent same-name panel chrome remains local. The project read-failure
// card has a shared display contract over a label and reason, so its two
// different section result types do not need to be merged.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const source = (name) => read(`../../src/${name}`);
test("components/ui.tsx is the one owner of SubTabs and Panel", () => {
  const ui = source("components/ui.tsx");
  assert.match(ui, /export function SubTabs\(/, "ui.tsx exports SubTabs");
  assert.match(ui, /export function Panel\(/, "ui.tsx exports Panel");
});

test("the consolidated sections import the shared primitives and keep no local copy", () => {
  const expectations = [
    ["components/sections/ForgeSection.tsx", "SubTabs"],
    ["components/sections/WorkflowsSection.tsx", "SubTabs"],
    ["components/sections/RunInspectorSection.tsx", "Panel"],
    ["components/sections/RunInspectorTimeline.tsx", "Panel"],
  ];
  for (const [file, name] of expectations) {
    const src = source(file);
    const uiImport = src.match(/import\s*\{([^}]*)\}\s*from\s*"@\/components\/ui"/);
    assert.ok(uiImport, `${file} imports from @/components/ui`);
    assert.match(uiImport[1], new RegExp(`\\b${name}\\b`), `${file} imports shared ${name}`);
    assert.equal(
      new RegExp(`\\bfunction\\s+${name}\\s*\\(`).test(src),
      false,
      `${file} no longer defines ${name}`,
    );
    assert.equal(
      new RegExp(`\\bconst\\s+${name}\\s*=`).test(src),
      false,
      `${file} no longer defines ${name}`,
    );
  }
});

// Protocols moved from the legacy `SubTabs` strip to the shared `PageTabs`
// pattern. The shared SectionTabPanel now owns panel semantics, and this pin
// follows the page's use of that owner for each domain.
test("ProtocolsSection navigates with the shared PageTabs pattern", () => {
  const src = source("components/sections/ProtocolsSection.tsx");
  assert.match(
    src,
    /import\s*\{[^}]*PageTabs[^}]*\}\s*from\s*"@\/components\/patterns"/,
    "ProtocolsSection imports PageTabs from the shared patterns",
  );
  assert.match(src, /<PageTabs\b/, "ProtocolsSection renders PageTabs");
  assert.match(src, /import\s+\{\s*SectionTabPanel\s*\}\s+from\s+"\.\/SectionTabPanel"/);
  assert.equal(
    (src.match(/<SectionTabPanel\b/g) ?? []).length,
    5,
    "every domain uses the shared panel",
  );
  assert.match(source("components/sections/SectionTabPanel.tsx"), /role="tabpanel"/);
  assert.equal(
    /\bSubTabs\b/.test(src),
    false,
    "ProtocolsSection no longer uses the legacy SubTabs strip",
  );
});

test("project panels share their failure UI without sharing section data contracts", () => {
  // These Panels are different components, not the inspector chrome:
  // ProjectInspectorSection takes `note?: string`; WorkforceSection takes
  // `hint?`/`actions?` and renders no icon.
  assert.match(source("components/sections/ProjectInspectorSection.tsx"), /function Panel\(/);
  assert.match(source("components/sections/WorkforceSection.tsx"), /function Panel\(/);
  const failure = source("components/projects/project-section-read-failure.tsx");
  assert.match(failure, /export function ProjectSectionReadFailure\(/);
  assert.match(failure, /reason: string/);
  for (const file of [
    "components/sections/ProjectInspectorSection.tsx",
    "components/projects/project-overview-panel.tsx",
  ]) {
    const src = source(file);
    assert.match(
      src,
      /import\s*\{[^}]*ProjectSectionReadFailure[^}]*\}\s*from\s*"@\/components\/projects\/project-section-read-failure"/,
      `${file} imports the common failed-read card`,
    );
    assert.doesNotMatch(src, /function Failed\(/, `${file} has no local failure-card copy`);
  }
  assert.match(source("lib/project-detail.ts"), /captureProjectSection/);
  assert.match(source("lib/project-inspector.ts"), /async function section</);
  // VitalsSection's `loadTone` dropped the finite guard the canonical
  // `lib/vitals-format.ts` copy has, so the two are not exact duplicates.
  assert.match(source("components/sections/VitalsSection.tsx"), /function loadTone\(/);
});

test("both vitals recheck surfaces use the shared connectivity flow", () => {
  const recheck = source("components/hooks/use-connectivity-recheck.ts");
  assert.match(recheck, /export function useConnectivityRecheck\(/);
  assert.match(recheck, /await recheckConnectivity\(\)/);
  assert.match(recheck, /await refresh\(\)/);
  for (const file of ["components/WorkspaceVitals.tsx", "components/sections/VitalsSection.tsx"]) {
    const src = source(file);
    assert.match(
      src,
      /import\s*\{[^}]*useConnectivityRecheck[^}]*\}\s*from\s*"@\/components\/hooks\/use-connectivity-recheck"/,
      `${file} uses the shared connectivity recheck flow`,
    );
    assert.doesNotMatch(src, /await recheckConnectivity\(\)/, `${file} has no local recheck flow`);
  }
});

test("lib/api-client.ts owns the error-body capture both bot clients use", () => {
  const apiClient = source("lib/api-client.ts");
  assert.match(apiClient, /export function createErrorBodyCapture\(/);
  assert.match(apiClient, /export function createCapturedApiClient\(/);
  assert.match(apiClient, /const capture = createErrorBodyCapture\(options\.fetch\)/);
  for (const file of ["lib/bot-capabilities.ts", "lib/bot-model-config.ts"]) {
    const src = source(file);
    const apiImport = src.match(/import\s*\{([^}]*)\}\s*from\s*"\.\/api-client"/);
    assert.ok(apiImport, `${file} imports from ./api-client`);
    assert.match(
      apiImport[1],
      /\bcreateCapturedApiClient\b/,
      `${file} imports the shared capture client`,
    );
    assert.match(
      src,
      /createCapturedApiClient\(options\)/,
      `${file} uses the shared capture client`,
    );
    assert.equal(
      /(function|const)\s+(capturingFetch|netFetch)\b/.test(src),
      false,
      `${file} no longer defines its own capture wrapper`,
    );
    assert.equal(/\berrorBodies\b/.test(src), false, `${file} no longer owns an error-body map`);
  }
});

test("lib/vitals-format.ts owns uptime and tone class for both vitals screens", () => {
  const vitals = source("lib/vitals-format.ts");
  assert.match(vitals, /export function formatUptime\(/);
  assert.match(vitals, /export function loadToneClass\(/);
  const expectations = [
    ["components/sections/SystemMonitorSection.tsx", ["formatUptime"]],
    ["components/sections/VitalsSection.tsx", ["formatUptime", "loadToneClass"]],
  ];
  for (const [file, names] of expectations) {
    const src = source(file);
    const importLine = src.match(/import\s*\{([^}]*)\}\s*from\s*"@\/lib\/vitals-format"/);
    assert.ok(importLine, `${file} imports from @/lib/vitals-format`);
    for (const name of names) {
      assert.match(importLine[1], new RegExp(`\\b${name}\\b`), `${file} imports shared ${name}`);
      assert.equal(
        new RegExp(`function\\s+${name}\\s*\\(`).test(src),
        false,
        `${file} no longer defines ${name}`,
      );
    }
  }
});

test("lib/time.ts owns the browser timezone for schedules and routines", () => {
  assert.match(source("lib/time.ts"), /export function browserTimezone\(/);
  for (const file of [
    "components/sections/ScheduledSection.tsx",
    "components/bots/BotRoutinesPanel.tsx",
  ]) {
    assert.match(
      source(file),
      /import\s*\{[^}]*browserTimezone[^}]*\}\s*from\s*"@\/lib\/time"/,
      `${file} imports the shared timezone helper`,
    );
  }
  assert.equal(
    /function\s+browserTimezone\s*\(/.test(source("lib/bot-routines.ts")),
    false,
    "bot-routines no longer defines browserTimezone",
  );
  assert.equal(
    /const\s+tz\s*=/.test(source("components/sections/ScheduledSection.tsx")),
    false,
    "ScheduledSection no longer defines a local tz",
  );
});

test("one shared hook derives the mention palette for both chat surfaces", () => {
  const palette = source("lib/mention-palette.tsx");
  assert.match(palette, /export function mentionSections\(/);
  assert.match(
    palette,
    /row\.mode === "switch" \? 1 : row\.mode === "mention" \? 0 : 2/,
    "the canonical grouping keeps the switch/tag/broad bucket order",
  );
  const hook = source("components/chat/use-mention-palette.ts");
  assert.match(hook, /export function useMentionPalette\(/);
  assert.match(hook, /mentionSections\(rows, rosterState\)/);
  for (const [file, src] of [
    ["components/Composer.tsx", source("components/Composer.tsx")],
    ["components/messages/use-room-list.ts", source("components/messages/use-room-list.ts")],
  ]) {
    const importLine = src.match(
      /import\s*\{([^}]*)\}\s*from\s*"@\/components\/chat\/use-mention-palette"/,
    );
    assert.ok(importLine, `${file} imports from @/components/chat/use-mention-palette`);
    assert.match(importLine[1], /\buseMentionPalette\b/, `${file} imports the shared derivation`);
    assert.match(src, /useMentionPalette\(/, `${file} uses the shared derivation`);
    assert.equal(
      /\bconst\s+mentionRows\s*=/.test(src),
      false,
      `${file} no longer derives its mention rows locally`,
    );
  }
});

// Exact mirrored type shapes now have one declaration each. The former copies
// keep their exported names as type-only re-exports, which are erased at build
// time, so no module gains a runtime dependency.
test("exact mirrored exported types have one declaration each", () => {
  const cases = [
    {
      name: "StorageLike",
      owner: "lib/preferences.ts",
      copies: ["lib/delegation-preference.ts", "lib/swarm-preference.ts"],
    },
    {
      name: "BadgeTone",
      owner: "lib/group-coordination-model.ts",
      copies: ["lib/war-room-view.ts"],
    },
  ];
  for (const { name, owner, copies } of cases) {
    assert.match(
      source(owner),
      new RegExp(`export\\s+(interface|type)\\s+${name}\\b`),
      `${owner} declares ${name}`,
    );
    for (const file of copies) {
      const src = source(file);
      assert.equal(
        new RegExp(`export\\s+(interface|type)\\s+${name}\\b`).test(src),
        false,
        `${file} no longer declares ${name}`,
      );
      assert.match(
        src,
        new RegExp(`export\\s+type\\s*\\{[^}]*\\b${name}\\b[^}]*\\}`),
        `${file} re-exports ${name}`,
      );
      assert.match(
        src,
        new RegExp(`import\\s+(type\\s+)?\\{[^}]*\\b${name}\\b[^}]*\\}`),
        `${file} imports ${name}`,
      );
    }
  }
  // CrewView is deliberately NOT merged: the field text matches, but its
  // `collaboration` field resolves to the inspector's nullable settings type
  // and the project client's concrete one, so the two are not interchangeable.
  assert.match(source("lib/projects.ts"), /export interface CrewView\b/);
  assert.match(source("lib/project-inspector.ts"), /export interface CrewView\b/);
});
