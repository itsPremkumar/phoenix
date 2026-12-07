// shared-ui-primitives.test.mjs — the exact-duplicate section primitives now
// have one owner, `components/ui.tsx`.
//
// `SubTabs` was byte-identical in `ForgeSection` and `ProtocolsSection`, and
// `Panel` was byte-identical in `RunInspectorSection` and `RunInspectorTimeline`
// (the latter even documented that it was reproducing the former's private
// copy). Both were re-measured as exact duplicates after comment/whitespace
// normalization, so the local copies are deleted rather than re-exported.
//
// Divergent same-name locals are deliberately NOT pinned away: see the last
// test and the register entry for why each keeps its own contract.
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
    ["components/sections/ProtocolsSection.tsx", "SubTabs"],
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

test("divergent same-name locals stay local until their contracts are reconciled", () => {
  // WorkflowsSection's SubTabs adds `min-h-6` (comfortable-click floor); the
  // canonical copy must not silently drop that until the variant is adopted.
  assert.match(source("components/sections/WorkflowsSection.tsx"), /function SubTabs\(/);
  // These Panels are different components, not the inspector chrome:
  // ProjectInspectorSection takes `note?: string`; WorkforceSection takes
  // `hint?`/`actions?` and renders no icon.
  assert.match(source("components/sections/ProjectInspectorSection.tsx"), /function Panel\(/);
  assert.match(source("components/sections/WorkforceSection.tsx"), /function Panel\(/);
});
