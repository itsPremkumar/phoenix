import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  RULES_JS_OUTPUT,
  RULES_OUTPUT,
  renderModelRulesJs,
} from "./generate-model-rules.mjs";
import { SPEC, SPEC_PATH, sha256Hex } from "./generate-model-config.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const SPEC_HASH = sha256Hex(fs.readFileSync(SPEC_PATH));

test("the JS rules module renders from the spec", () => {
  const text = renderModelRulesJs(SPEC, SPEC_HASH);
  assert.match(text, new RegExp(SPEC_HASH));
  assert.match(text, /export const ENV_NAME_PATTERN/);
  assert.match(text, /export const SECRET_PREFIXES/);
  assert.match(text, /export const CODES/);
});

test("the checked-in JS rules module matches the generator", () => {
  const onDisk = fs.readFileSync(path.join(ROOT, RULES_JS_OUTPUT), "utf8");
  assert.equal(onDisk, renderModelRulesJs(SPEC, SPEC_HASH));
});

test("the Rust and JS rule modules carry the same spec hash", () => {
  const rust = fs.readFileSync(path.join(ROOT, RULES_OUTPUT), "utf8");
  const js = fs.readFileSync(path.join(ROOT, RULES_JS_OUTPUT), "utf8");
  assert.match(rust, new RegExp(SPEC_HASH));
  assert.match(js, new RegExp(SPEC_HASH));
});
