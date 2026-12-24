/**
 * Generate the Rust constants that make the model-config invariant contract
 * available to the phoenix-model-config validator.
 *
 *   node scripts/generate-model-rules.mjs [repo-root]
 *   node scripts/generate-model-rules.mjs --check [repo-root]
 *
 * The ONLY data source is config/spec/model-config-invariants.json. This script
 * contains no rule codes, patterns, counts or messages of its own; the emitted
 * file carries the SHA-256 of the exact spec bytes it was generated from and
 * --check fails on any drift. The generated file must never be hand-edited.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { canonicalSourceBytes, SCRIPT_ROOT, SPEC, SPEC_PATH, sha256Hex } from "./generate-model-config.mjs";

export const RULES_OUTPUT = "crates/contracts/phoenix-model-config/src/rules_generated.rs";
export const RULES_JS_OUTPUT = "scripts/lib/model-rules.generated.mjs";

/** Hash the canonical LF form so Windows checkout conversion cannot stale generated artifacts. */
export function hashModelRulesSpec(bytes) {
  return sha256Hex(canonicalSourceBytes(bytes));
}

/** Emit a valid Rust string literal, including for control characters. */
function rustString(value) {
  const escaped = String(value)
    .replace(/\\/g, "\\\\")
    .replace(/"/g, '\\"')
    .replace(/\n/g, "\\n")
    .replace(/\r/g, "\\r")
    .replace(/\t/g, "\\t")
    .replace(/[\u0000-\u001f\u007f]/g, (ch) => `\\u{${ch.codePointAt(0).toString(16)}}`);
  return `"${escaped}"`;
}

/** Emit a valid JS string literal (JSON string syntax is a JS subset). */
function jsString(value) {
  return JSON.stringify(String(value));
}

/** One validation of a code entry, shared by both language renderers. */
function validatedCode(code) {
  for (const field of ["code", "invariant", "severity", "message"]) {
    if (typeof code[field] !== "string" || !code[field]) {
      throw new Error(`codes[].${field} must be a non-empty string in ${SPEC_PATH}`);
    }
  }
  if (!Array.isArray(code.engines) || !code.engines.length || code.engines.some((e) => typeof e !== "string" || !e)) {
    throw new Error(`codes[].engines must be a non-empty array of strings in ${SPEC_PATH} (${code.code})`);
  }
  return code;
}

/** One validation of the spec shape, shared by both language renderers. */
function validatedSpec(spec) {
  const { patterns, counts, codes } = spec;
  if (!patterns || !counts || !Array.isArray(codes) || !codes.length) {
    throw new Error(`incomplete invariant spec: ${SPEC_PATH}`);
  }
  if (!Number.isSafeInteger(counts.models) || !Number.isSafeInteger(counts.providers)) {
    throw new Error(`counts.models/providers must be integers in ${SPEC_PATH}`);
  }
  if (typeof patterns.env_name !== "string" || typeof patterns.provider_id !== "string") {
    throw new Error(`patterns.env_name/provider_id must be strings in ${SPEC_PATH}`);
  }
  const seen = new Set();
  for (const code of codes) {
    if (typeof code?.code !== "string" || seen.has(code.code)) {
      throw new Error(`codes[] has a missing or duplicate code in ${SPEC_PATH}`);
    }
    seen.add(code.code);
    validatedCode(code);
  }
  return { patterns, counts, codes };
}

function rustStringSlice(name, values) {
  if (!Array.isArray(values) || !values.length || values.some((value) => typeof value !== "string")) {
    throw new Error(`${name} must be a non-empty array of strings in ${SPEC_PATH}`);
  }
  return [
    `pub const ${name}: &[&str] = &[`,
    ...values.map((value) => `    ${rustString(value)},`),
    "];",
  ].join("\n");
}

function rustCode(code) {
  validatedCode(code);
  return [
    "    RuleCode {",
    `        code: ${rustString(code.code)},`,
    `        invariant: ${rustString(code.invariant)},`,
    `        engines: &[${code.engines.map(rustString).join(", ")}],`,
    `        severity: ${rustString(code.severity)},`,
    `        message: ${rustString(code.message)},`,
    "    },",
  ].join("\n");
}

function jsCode(code) {
  validatedCode(code);
  return [
    "  {",
    `    code: ${jsString(code.code)},`,
    `    invariant: ${jsString(code.invariant)},`,
    `    engines: [${code.engines.map(jsString).join(", ")}],`,
    `    severity: ${jsString(code.severity)},`,
    `    message: ${jsString(code.message)},`,
    "  },",
  ].join("\n");
}

function jsStringArray(name, values) {
  if (!Array.isArray(values) || !values.length || values.some((value) => typeof value !== "string")) {
    throw new Error(`${name} must be a non-empty array of strings in ${SPEC_PATH}`);
  }
  return [
    `export const ${name} = [`,
    ...values.map((value) => `  ${jsString(value)},`),
    "];",
  ].join("\n");
}

/** Build the exact expected JS source from the spec. */
export function renderModelRulesJs(spec = SPEC, specSha256 = sha256Hex(fs.readFileSync(SPEC_PATH))) {
  const { patterns, counts, codes } = validatedSpec(spec);
  return [
    "// GENERATED FILE - DO NOT EDIT.",
    "// Produced by scripts/generate-model-rules.mjs from",
    `// config/spec/model-config-invariants.json (SHA-256: ${specSha256}).`,
    "// Regenerate with `node scripts/generate-model-rules.mjs`; CI enforces --check.",
    "",
    `export const SPEC_SHA256 = ${jsString(specSha256)};`,
    `export const ENV_NAME_PATTERN = ${jsString(patterns.env_name)};`,
    `export const PROVIDER_ID_PATTERN = ${jsString(patterns.provider_id)};`,
    jsStringArray("CAPABILITY_STATES", patterns.capability_state),
    "",
    jsStringArray("SECRET_PREFIXES", patterns.secret_prefixes),
    "",
    jsStringArray("PRICING_RULE_TOKENS", patterns.pricing_rule_tokens),
    "",
    jsStringArray("OPERATOR_PRICE_TOKENS", patterns.operator_price_tokens),
    "",
    `export const MODEL_COUNT = ${counts.models};`,
    `export const PROVIDER_COUNT = ${counts.providers};`,
    "",
    "export const CODES = [",
    ...codes.map(jsCode),
    "];",
    "",
  ].join("\n");
}

/** Build the exact expected Rust source from the spec. */
export function renderModelRules(spec = SPEC, specSha256 = sha256Hex(fs.readFileSync(SPEC_PATH))) {
  const { patterns, counts, codes } = validatedSpec(spec);

  return [
    "//! GENERATED FILE - DO NOT EDIT.",
    "//! Produced by scripts/generate-model-rules.mjs from",
    `//! config/spec/model-config-invariants.json (SHA-256: ${specSha256}).`,
    "//! Regenerate with `node scripts/generate-model-rules.mjs`; CI enforces --check.",
    "",
    `pub const ENV_NAME_PATTERN: &str = ${rustString(patterns.env_name)};`,
    `pub const PROVIDER_ID_PATTERN: &str = ${rustString(patterns.provider_id)};`,
    rustStringSlice("CAPABILITY_STATES", patterns.capability_state),
    "",
    rustStringSlice("SECRET_PREFIXES", patterns.secret_prefixes),
    "",
    rustStringSlice("PRICING_RULE_TOKENS", patterns.pricing_rule_tokens),
    "",
    rustStringSlice("OPERATOR_PRICE_TOKENS", patterns.operator_price_tokens),
    "",
    "pub struct RuleCode {",
    "    pub code: &'static str,",
    "    pub invariant: &'static str,",
    "    pub engines: &'static [&'static str],",
    "    pub severity: &'static str,",
    "    pub message: &'static str,",
    "}",
    "",
    "pub static CODES: &[RuleCode] = &[",
    ...codes.map(rustCode),
    "];",
    "",
  ].join("\n");
}

/** Generate or verify both rule modules. In --check mode nothing is written. */
export function generateModelRules(root = SCRIPT_ROOT, { check = false, quiet = false } = {}) {
  const specSha256 = hashModelRulesSpec(fs.readFileSync(SPEC_PATH));
  const outputs = [
    [RULES_OUTPUT, renderModelRules(SPEC, specSha256)],
    [RULES_JS_OUTPUT, renderModelRulesJs(SPEC, specSha256)],
  ];
  const drift = [];
  for (const [relative, text] of outputs) {
    const file = path.join(root, relative);
    if (check) {
      let actual = null;
      try {
        actual = fs.readFileSync(file, "utf8");
      } catch {
        drift.push(`${relative}: missing`);
      }
      if (actual !== null && actual !== text) {
        drift.push(`${relative}: content differs from generated source`);
      }
    } else {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, text, "utf8");
      if (!quiet) console.log(`  [WRITE] ${relative}`);
    }
  }
  return { drift, text: outputs[0][1], specSha256 };
}

const invokedDirectly =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) {
  const args = process.argv.slice(2);
  const check = args.includes("--check");
  const positional = args.find((arg) => !arg.startsWith("--"));
  const root = positional ? path.resolve(positional) : SCRIPT_ROOT;
  try {
    const { drift, specSha256 } = generateModelRules(root, { check });
    if (check && drift.length) {
      for (const line of drift) console.error(`  [DRIFT] ${line}`);
      process.exit(1);
    }
    console.log(
      check
        ? `model rules: generated Rust and JS are up to date (spec ${specSha256.slice(0, 12)})`
        : `model rules: generated Rust and JS written (spec ${specSha256.slice(0, 12)})`,
    );
  } catch (error) {
    console.error(`generate-model-rules: ${error.message}`);
    process.exit(1);
  }
}
