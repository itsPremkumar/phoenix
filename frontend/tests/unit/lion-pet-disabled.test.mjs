// lion-pet-disabled.test.mjs — the lion companion is switched off in the UI,
// not deleted.
//
// The owner asked for the pet to be invisible and inactive, but the whole
// feature (component, styles, assets, settings, preferences) must stay in the
// codebase so it can come back by flipping one flag. These tests pin the master
// switch, the guarded mount, and that nothing was removed to achieve the
// disable.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const lionDir = new URL("../../src/components/lion-pet/", import.meta.url);

test("the master switch is exported and off", async () => {
  const source = read("../../src/components/lion-pet/lion-pet-config.ts");
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  });
  const config = await import(
    `data:text/javascript;base64,${Buffer.from(outputText).toString("base64")}`
  );
  assert.equal(config.LION_PET_ENABLED, false);

  // And the feature's public barrel re-exports it, so ChatView imports it from
  // the lion-pet entry point rather than reaching into a private file.
  assert.match(
    read("../../src/components/lion-pet/index.ts"),
    /export { LION_PET_ENABLED } from "\.\/lion-pet-config";/,
  );
});

test("ChatView mounts the pet only behind the master switch", () => {
  const chatSource = read("../../src/components/ChatView.tsx");
  assert.match(chatSource, /LION_PET_ENABLED\s*&&\s*\(?\s*<LionPet/);

  // Match every occurrence: one unguarded mount is enough to bring the pet
  // back, and "there is a guarded one somewhere" would not catch it.
  const mounts = [...chatSource.matchAll(/<LionPet\b/g)];
  assert.ok(mounts.length > 0, "the guarded mount must stay in ChatView, not be deleted");
  for (const mount of mounts) {
    const before = chatSource.slice(Math.max(0, mount.index - 80), mount.index);
    assert.match(
      before,
      /LION_PET_ENABLED\s*&&\s*\(?\s*$/,
      `unguarded <LionPet at index ${mount.index}: every mount must sit behind LION_PET_ENABLED`,
    );
  }
});

test("the pet component was not deleted", () => {
  const component = new URL("LionPet.tsx", lionDir);
  assert.ok(existsSync(component), "LionPet.tsx must stay in the codebase");
  assert.match(
    readFileSync(component, "utf8"),
    /export function LionPet\(/,
    "LionPet must still be exported so re-enabling is a one-line change",
  );
});

test("the lion-pet stylesheet is still imported", () => {
  assert.match(
    read("../../src/main.tsx"),
    /import "\.\/components\/lion-pet\/lion-pet\.css";/,
    "removing the CSS import would be a deletion, not a disable",
  );
});

test("no lion-pet file was deleted", () => {
  const files = new Set(readdirSync(lionDir));
  for (const expected of [
    "LionPet.tsx",
    "index.ts",
    "lion-pet.css",
    "lion-pet-model.ts",
    "useLionPetActivity.ts",
  ]) {
    assert.ok(
      files.has(expected),
      `${expected} must stay: the pet is disabled by flag, never deleted`,
    );
  }
});
