// settings-appearance-copy.test.mjs — the Settings controls do what they say.
//
// Three controls on this page claimed more than they did:
//   - "Autoplay replies" wrote a preference whose own caption admitted that
//     playback is not wired in this build, so it was a toggle that changed
//     nothing observable.
//   - "Hard Reload Web App" called `window.location.reload()`: a normal reload,
//     not one that bypasses the cache.
//   - "Base URL *" was marked required, but a blank value silently fell back to
//     the Ollama URL on submit.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const settings = readFileSync(
  new URL("../../src/components/sections/SettingsSection.tsx", import.meta.url),
  "utf8",
);

test("the unwired Autoplay replies control is gone", () => {
  assert.doesNotMatch(settings, /Autoplay replies/);
  assert.doesNotMatch(settings, /voiceAutoplay/);
  assert.doesNotMatch(settings, /readAutoplayEnabled|writeAutoplayEnabled/);
});

test("the reload button is named for the reload it performs", () => {
  assert.match(settings, /Reload Web App/);
  assert.doesNotMatch(settings, /Hard Reload Web App/);
  // The title states what a normal reload does not do.
  assert.match(settings, /does not bypass the browser cache/);
  assert.match(settings, /window\.location\.reload\(\)/);
});

test("a blank custom Base URL discloses the Ollama fallback instead of claiming required", () => {
  assert.doesNotMatch(settings, /Base URL \*/);
  assert.match(settings, /Optional: blank uses the Ollama URL/);
  // The fallback is still exactly what the submit sends.
  assert.match(settings, /base_url: customBaseUrl\.trim\(\) \|\| ollamaBaseUrl\(\)/);
});
