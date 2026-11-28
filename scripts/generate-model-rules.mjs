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
import { SCRIPT_ROOT, SPEC, SPEC_PATH, sha256Hex } from "./generate-model-config.mjs";

export const RULES_OUTPUT = "crates/contracts/phoenix-model-config/src/rules_generated.rs";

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
  for (const field of ["code", "invariant", "severity", "message"]) {
    if (typeof code[field] !== "string" || !code[field]) {
      throw new Error(`codes[].${field} must be a non-empty string in ${SPEC_PATH}`);
    }
  }
  if (!Array.isArray(code.engines) || !code.engines.length || code.engines.some((e) => typeof e !== "string" || !e)) {
    throw new Error(`codes[].engines must be a non-empty array of strings in ${SPEC_PATH} (${code.code})`);
  }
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

/** Build the exact expected Rust source from the spec. */
export function renderModelRules(spec = SPEC, specSha256 = sha256Hex(fs.readFileSync(SPEC_PATH))) {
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
  }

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
    `pub const MODEL_COUNT: usize = ${counts.models};`,
    `pub const PROVIDER_COUNT: usize = ${counts.providers};`,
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

/** Generate or verify the Rust file. In --check mode nothing is written. */
export function generateModelRules(root = SCRIPT_ROOT, { check = false, quiet = false } = {}) {
  const specSha256 = sha256Hex(fs.readFileSync(SPEC_PATH));
  const text = renderModelRules(SPEC, specSha256);
  const file = path.join(root, RULES_OUTPUT);
  const drift = [];
  if (check) {
    let actual = null;
    try {
      actual = fs.readFileSync(file, "utf8");
    } catch {
      drift.push(`${RULES_OUTPUT}: missing`);
    }
    if (actual !== null && actual !== text) drift.push(`${RULES_OUTPUT}: content differs from generated source`);
  } else {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text, "utf8");
    if (!quiet) console.log(`  [WRITE] ${RULES_OUTPUT}`);
  }
  return { drift, text, specSha256 };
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
        ? `model rules: generated Rust is up to date (spec ${specSha256.slice(0, 12)})`
        : `model rules: generated Rust written (spec ${specSha256.slice(0, 12)})`,
    );
  } catch (error) {
    console.error(`generate-model-rules: ${error.message}`);
    process.exit(1);
  }
}
