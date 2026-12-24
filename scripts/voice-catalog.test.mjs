/**
 * Voice catalog gate (production-ready plan T7; audit 04 coverage gap #7).
 *
 * `config/catalogs/voice_models.json` is the runtime authority for voice
 * engine defaults — phoenix-voice fails closed without it — yet nothing
 * validated its schema, engine keys or case collisions. These tests pin:
 *   - the exact section set (stt_models / tts_models / tts_voices);
 *   - every entry maps an engine name to a non-empty string;
 *   - engine names are the ones `phoenix-voice`'s enums parse;
 *   - no case-insensitive duplicate engine keys within a section;
 *   - the default engine of each enum has a default in every section.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const ROOT = dirname(dirname(fileURLToPath(import.meta.url)));
const CATALOG = join(ROOT, "config/catalogs/voice_models.json");

// Keep in sync with phoenix-voice's SttEngine/TtsEngine `as_str()` lists.
const STT_ENGINES = ["openai_compatible", "groq", "voicebox", "local_whisper", "sherpa"];
const TTS_ENGINES = ["openai_compatible", "voicebox", "local_piper", "sherpa"];
const DEFAULT_STT = "openai_compatible";
const DEFAULT_TTS = "openai_compatible";

const catalog = JSON.parse(readFileSync(CATALOG, "utf8").replace(/^\uFEFF/, ""));

test("the catalog exposes the known voice and local OCR sections", () => {
  assert.deepEqual(
    Object.keys(catalog).sort(),
    ["_comment", "_ocr_comment", "ocr_engines", "ocr_models", "stt_models", "tts_models", "tts_voices"].sort(),
  );
  assert.equal(typeof catalog._comment, "string");
  assert.equal(typeof catalog._ocr_comment, "string");
});

test("every entry maps an engine to a non-empty string", () => {
  for (const section of ["stt_models", "tts_models", "tts_voices"]) {
    for (const [engine, value] of Object.entries(catalog[section])) {
      assert.equal(typeof value, "string", `${section}.${engine} must be a string`);
      assert.ok(value.trim().length > 0, `${section}.${engine} must be non-empty`);
    }
  }
});

test("engine keys are names phoenix-voice parses, no case collisions", () => {
  const allowed = new Set([...STT_ENGINES, ...TTS_ENGINES]);
  for (const section of ["stt_models", "tts_models", "tts_voices"]) {
    const seen = new Map();
    for (const engine of Object.keys(catalog[section])) {
      assert.ok(allowed.has(engine), `${section} has unknown engine ${engine}`);
      const lower = engine.toLowerCase();
      assert.ok(!seen.has(lower), `${section} has case-colliding engine keys: ${seen.get(lower)} vs ${engine}`);
      seen.set(lower, engine);
    }
  }
});

test("the default engine of each enum has a default in every section", () => {
  assert.ok(catalog.stt_models[DEFAULT_STT], "stt_models must cover the default STT engine");
  assert.ok(catalog.tts_models[DEFAULT_TTS], "tts_models must cover the default TTS engine");
  assert.ok(catalog.tts_voices[DEFAULT_TTS], "tts_voices must cover the default TTS engine");
});
