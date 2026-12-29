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
// `lib/time.ts`, and the mention-palette grouping to `lib/mention-palette.tsx`.
// Each test below pins the canonical owner plus the import at every former copy
// site, so a local re-definition fails here.
//
// Divergent same-name locals are deliberately NOT pinned away: see the last
// test and the register entry for why each keeps its own contract.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const source = (name) => read(`../../src/${name}`);
// The Messages workspace is a shell plus its panel modules; a pin on it reads
// the whole workspace, never a weaker subset.
const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const messagesWorkspace = () =>
  [
    source("components/sections/MessagesSection.tsx"),
    ...readdirSync(MESSAGES_DIR)
      .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
      .sort()
      .map((file) => readFileSync(new URL(file, MESSAGES_DIR), "utf8")),
  ].join("\n");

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
  assert.equal((src.match(/<SectionTabPanel\b/g) ?? []).length, 5, "every domain uses the shared panel");
  assert.match(source("components/sections/SectionTabPanel.tsx"), /role="tabpanel"/);
  assert.equal(/\bSubTabs\b/.test(src), false, "ProtocolsSection no longer uses the legacy SubTabs strip");
});

test("divergent same-name locals stay local until their contracts are reconciled", () => {
  // These Panels are different components, not the inspector chrome:
  // ProjectInspectorSection takes `note?: string`; WorkforceSection takes
  // `hint?`/`actions?` and renders no icon.
  assert.match(source("components/sections/ProjectInspectorSection.tsx"), /function Panel\(/);
  assert.match(source("components/sections/WorkforceSection.tsx"), /function Panel\(/);
  // `Failed` has one body but two nominal section contracts
  // (`InspectorSection<unknown>` vs `DetailSection<unknown>`), and the two
  // `section` readers return those different nominal types. Structurally they
  // match today; merging them is a type-contract decision, not a body copy.
  assert.match(source("components/sections/ProjectInspectorSection.tsx"), /function Failed\(/);
  assert.match(source("components/projects/project-overview-panel.tsx"), /function Failed\(/);
  assert.match(source("lib/project-detail.ts"), /captureProjectSection/);
  assert.match(source("lib/project-inspector.ts"), /async function section</);
  // VitalsSection's `loadTone` dropped the finite guard the canonical
  // `lib/vitals-format.ts` copy has, so the two are not exact duplicates.
  assert.match(source("components/sections/VitalsSection.tsx"), /function loadTone\(/);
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
    assert.match(apiImport[1], /\bcreateCapturedApiClient\b/, `${file} imports the shared capture client`);
    assert.match(src, /createCapturedApiClient\(options\)/, `${file} uses the shared capture client`);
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

test("lib/mention-palette.tsx owns the mention section grouping for both palettes", () => {
  const palette = source("lib/mention-palette.tsx");
  assert.match(palette, /export function mentionSections\(/);
  assert.match(
    palette,
    /row\.mode === "switch" \? 1 : row\.mode === "mention" \? 0 : 2/,
    "the canonical grouping keeps the switch/tag/broad bucket order",
  );
  for (const [file, src] of [
    ["components/Composer.tsx", source("components/Composer.tsx")],
    ["components/messages (the Messages workspace)", messagesWorkspace()],
  ]) {
    const importLine = src.match(/import\s*\{([^}]*)\}\s*from\s*"@\/lib\/mention-palette"/);
    assert.ok(importLine, `${file} imports from @/lib/mention-palette`);
    assert.match(importLine[1], /\bmentionSections\b/, `${file} imports the shared grouping`);
    assert.equal(
      /\bconst\s+mentionSections\s*=/.test(src),
      false,
      `${file} no longer defines mentionSections`,
    );
    assert.match(src, /\{sections\.map\(/, `${file} renders the shared grouping`);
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
