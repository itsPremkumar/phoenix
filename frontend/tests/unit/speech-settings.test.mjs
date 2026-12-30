import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

/*
 * Voice settings honesty (`lib/speech-settings.ts`): the panel may only claim
 * an engine the capability report actually marks available, and it may call
 * the engine "sherpa" (local) only when the report itself says so.
 */

const { speechOptions } = await import(moduleUrl("speech-settings"));

const row = (capability, engine, status, detail = "") => ({
  capability,
  tier: "T0",
  engine,
  status,
  detail,
});
const report = (rows, voice = { enabled: false }) => ({ rows, voice, note: "" });

test("an available sherpa tts row selects the local engine", () => {
  const options = speechOptions(report([row("tts", "sherpa", "available", "kokoro-82m int8")]));
  assert.equal(options.engine, "sherpa");
  assert.equal(options.detail, "kokoro-82m int8");
});

test("an available http engine is reported as http, never as local", () => {
  assert.equal(
    speechOptions(report([row("tts", "openai_compatible", "available")])).engine,
    "http",
  );
});

test("a not_configured report claims no engine", () => {
  const options = speechOptions(
    report([row("tts", "sherpa", "not_configured", "set tools.speech_models_dir")]),
  );
  assert.equal(options.engine, null);
  assert.equal(options.detail, "set tools.speech_models_dir");
});

test("an absent or malformed report claims nothing", () => {
  assert.equal(speechOptions(undefined).engine, null);
  assert.equal(speechOptions(null).engine, null);
  assert.deepEqual(speechOptions({}).sttModels, []);
});

test("configured model and voice come from the voice block, not invented", () => {
  const options = speechOptions(
    report([], {
      enabled: true,
      tts: { autoplay: false, voice: "af" },
      stt: { model_size: "zipformer-en", language: null },
    }),
  );
  assert.deepEqual(options.ttsVoices, ["af"]);
  assert.deepEqual(options.sttModels, ["zipformer-en"]);
});
