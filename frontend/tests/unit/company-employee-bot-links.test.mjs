import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) =>
  readFileSync(new URL(`../../src/components/${path}`, import.meta.url), "utf8");

const chat = [
  read("ChatView.tsx"),
  read("chat/use-surface-requests.ts"),
  read("chat/WorkspaceSections.tsx"),
].join("\n");
const company = read("sections/CompanySection.tsx");

test("each company employee links to the canonical bot profile, when present", () => {
  assert.match(company, /onOpenEmployeeBot\?: \(handle: string\) => void;/);
  assert.match(company, /onOpenEmployeeBot\(e\.agent_handle\)/);
  assert.match(company, /roster\.missing_profiles\.some\(/);
  assert.match(company, /This employee has no bot profile in the registry yet\./);
  assert.match(chat, /onOpenEmployeeBot=\{openEmployeeBot\}/);
  // The employee handle is itself a link to the real bot detail route
  // (`/bots/:name`), so "view full details" is a shareable URL redirect, not
  // just an in-workspace jump.
  assert.match(company, /botDetailUrl\(e\.agent_handle\)/);
  assert.match(company, /href=\{botDetailUrl\(e\.agent_handle\)\}/);
});

test("the company link opens the existing profile in the shared Bots workspace", () => {
  assert.match(
    chat,
    /bots\.find\(\(candidate\) => candidate\.name\.toLowerCase\(\) === handle\.toLowerCase\(\)\)/,
  );
  assert.match(chat, /setBotsTab\("profiles"\);\s*setInspectedBot\(bot\);\s*setView\("bots"\);/);
  assert.match(chat, /if \(!bot\) \{[\s\S]*?Bot profile \$\{handle\} is not present in the roster/);
});
