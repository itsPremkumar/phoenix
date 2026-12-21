import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

/*
 * OCR settings honesty (`lib/ocr-settings.ts`): the status line may only name
 * an OCR engine the capability report marks available, and the server's detail
 * text is shown verbatim.
 */

const { ocrOptions } = await import(moduleUrl("ocr-settings"));

const row = (engine, status, detail = "") => ({
  capability: "ocr",
  tier: "T0",
  engine,
  status,
  detail,
});
const report = (rows) => ({ rows, voice: { enabled: false }, note: "" });

test("an available ocrs row names the local engine", () => {
  const detail = "ocrs is loaded from tools.ocr_models_dir";
  const options = ocrOptions(report([row("ocrs", "available", detail)]));
  assert.equal(options.engine, "ocrs");
  assert.equal(options.detail, detail);
});

test("the retired oar_ocr name is never reported as the local engine", () => {
  assert.equal(ocrOptions(report([row("oar_ocr", "available")])).engine, "other");
});

test("an available tesseract row names tesseract", () => {
  assert.equal(ocrOptions(report([row("tesseract", "available")])).engine, "tesseract");
});

test("an available engine the UI does not know is reported as other, never guessed", () => {
  assert.equal(ocrOptions(report([row("rapidocr", "available")])).engine, "other");
  assert.equal(ocrOptions(report([row("phoenix_vision_model", "available")])).engine, "other");
  assert.equal(ocrOptions(report([row("", "available")])).engine, "other");
  assert.equal(ocrOptions(report([row("ocrs_v2", "available")])).engine, "other");
});

test("an engine name is only ever claimed from an available row", () => {
  for (const status of ["not_installed", "not_configured", "skipped_no_provider", "probe_failed"]) {
    const options = ocrOptions(report([row("ocrs", status, `ocr ${status} detail`)]));
    assert.equal(options.engine, null, status);
    assert.equal(options.detail, `ocr ${status} detail`, status);
  }
});

test("the server's detail text is kept verbatim, not rewritten", () => {
  const detail =
    "no local OCR engine installed (rapidocr-onnxruntime / tesseract); set tools.ocr_models_dir";
  assert.equal(ocrOptions(report([row("tesseract", "not_installed", detail)])).detail, detail);
});

test("a non-ocr row is never read as the OCR capability", () => {
  const tts = {
    capability: "tts",
    tier: "T0",
    engine: "ocrs",
    status: "available",
    detail: "tts detail",
  };
  assert.deepEqual(ocrOptions(report([tts])), { engine: null, detail: "" });
});

test("an absent or malformed report claims nothing", () => {
  assert.deepEqual(ocrOptions(undefined), { engine: null, detail: "" });
  assert.deepEqual(ocrOptions(null), { engine: null, detail: "" });
  assert.deepEqual(ocrOptions({}), { engine: null, detail: "" });
  assert.deepEqual(ocrOptions({ rows: "nope" }), { engine: null, detail: "" });
});
