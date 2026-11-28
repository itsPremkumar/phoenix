/**
 * Validate checked-in config files against config/qa/config-schema.json.
 *
 * The schema is emitted by phoenix-config
 * (crates/kernel/phoenix-config/src/config_schema.rs); this script is only a
 * generic interpreter of its small rule vocabulary, so adding or changing a
 * config file never requires editing CI again.
 *
 * Scope: this gate interprets the ENTIRE generated rule vocabulary for
 * checked-in endpoint/owner/protocol/security/default config files. It is not a
 * model-configuration gate: the I1-I10 model authority invariants are owned by
 * scripts/check-model-config.mjs. Neither gate is a subset of the other.
 *
 * Usage: node scripts/config-schema-check.mjs [repository-root]
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SCRIPT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

const isObj = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
const isText = (value) => typeof value === "string" && value.trim().length > 0;

function objectRule(rule) {
  return {
    kind: "object",
    required: rule.required ?? [],
    properties: rule.properties ?? {},
    distinct: rule.distinct ?? [],
  };
}

/** Return an error string, or null when `value` satisfies `rule`. */
function problem(value, rule, at, optional = false) {
  if (value === undefined) return optional ? null : `missing required key ${at}`;
  switch (rule.kind) {
    case "object": {
      if (!isObj(value)) return `${at} must be a JSON object`;
      for (const key of rule.required ?? []) {
        if (!(key in value)) return `missing required key ${at}.${key}`;
      }
      for (const [key, child] of Object.entries(rule.properties ?? {})) {
        const found = problem(value[key], child, `${at}.${key}`, Boolean(child.optional));
        if (found) return found;
      }
      for (const [left, right] of rule.distinct ?? []) {
        if (value[left] === value[right]) return `${at}.${left} and ${at}.${right} must differ`;
      }
      return null;
    }
    case "nonEmptyString":
      return isText(value) ? null : `${at} must be a non-empty string`;
    case "noWhitespaceString": {
      const limit = rule.maxLength ?? 128;
      return isText(value) && value.length <= limit && !/\s/.test(value)
        ? null
        : `${at} must be a non-empty string without whitespace (1..${limit} characters)`;
    }
    case "token": {
      const limit = rule.maxLength ?? 128;
      return isText(value) && value.length <= limit && /^[A-Za-z0-9_-]+$/.test(value)
        ? null
        : `${at} may contain only letters, digits, _ and - (1..${limit} characters)`;
    }
    case "host": {
      // Mirror validate_endpoints_json: a URL delimiter in the host would make
      // every derived probe URL point at a different origin.
      const bracketedIPv6 = isText(value) && value.startsWith("[") && value.endsWith("]");
      return isText(value) &&
        value.length <= (rule.maxLength ?? 253) &&
        !/\s|[\/\\@?#]/.test(value) &&
        !(value.includes(":") && !bracketedIPv6)
        ? null
        : `${at} must be a hostname, IPv4 address or bracketed IPv6 address`;
    }
    case "port":
      return Number.isInteger(value) && value >= 1 && value <= 65535
        ? null
        : `${at} must be an integer port in 1..65535`;
    case "boolean":
      return typeof value === "boolean" ? null : `${at} must be a boolean`;
    case "array":
      return Array.isArray(value) ? null : `${at} must be an array`;
    case "stringMap": {
      if (!isObj(value)) return `${at} must be an object`;
      for (const [key, item] of Object.entries(value)) {
        if (typeof item !== "string") return `${at}.${key} must be a string`;
      }
      return null;
    }
    case "arrayOfObjects": {
      if (!Array.isArray(value)) return `${at} must be an array`;
      const itemRule = objectRule(rule);
      for (let index = 0; index < value.length; index++) {
        const found = problem(value[index], itemRule, `${at}[${index}]`);
        if (found) return found;
      }
      return null;
    }
    default:
      return `unknown rule kind ${JSON.stringify(rule.kind)}`;
  }
}

/**
 * Small line parser for generated TOML defaults: join multi-line arrays by
 * bracket counting, require the generated table and at least one assignment.
 */
function tomlProblem(text, config) {
  let depth = 0;
  let buffer = "";
  let inTable = false;
  let count = 0;
  const statements = [];
  const flush = () => {
    if (buffer.trim()) statements.push(buffer.trim());
    buffer = "";
  };
  for (const line of text.split(/\r?\n/)) {
    const cleaned = line.trim();
    if (depth === 0 && (cleaned === "" || cleaned[0] === "#")) continue;
    buffer += (buffer ? " " : "") + cleaned;
    for (const ch of cleaned) {
      if (ch === "[" || ch === "{") depth++;
      else if (ch === "]" || ch === "}") depth--;
    }
    if (depth <= 0) {
      depth = 0;
      flush();
    }
  }
  flush();
  if (depth !== 0) return "unbalanced brackets in TOML";
  const table = config.requiredTable ?? "defaults";
  for (const statement of statements) {
    if (/^\[[^\]]+\]$/.test(statement)) {
      if (statement === `[${table}]`) inTable = true;
      continue;
    }
    if (!/^[A-Za-z_][A-Za-z0-9_-]*\s*=/.test(statement)) {
      return `unexpected TOML statement: ${statement.slice(0, 60)}`;
    }
    if (inTable) count++;
  }
  if (!inTable) return `missing required table [${table}]`;
  if (count < (config.minValues ?? 1)) return `fewer than ${config.minValues ?? 1} values in [${table}]`;
  return null;
}

export function validateConfigSchema(root = SCRIPT_ROOT, schemaOverride) {
  let passed = 0;
  let failed = 0;
  const display = (file) => path.relative(root, file).split(path.sep).join("/");
  const pass = (file, detail) => {
    console.log(`  [PASS] ${display(file)} - ${detail}`);
    passed++;
  };
  const fail = (file, detail) => {
    console.log(`  [FAIL] ${display(file)} - ${detail}`);
    failed++;
  };
  const skip = (file, detail) => console.log(`  [SKIP] ${display(file)} - ${detail}`);

  const schemaPath = path.join(root, "config/qa/config-schema.json");
  let schema = schemaOverride;
  if (!schema) {
    try {
      schema = JSON.parse(fs.readFileSync(schemaPath, "utf8"));
    } catch (error) {
      throw new Error(`cannot read generated schema ${schemaPath}: ${error.message}`);
    }
  }
  if (schema.schemaVersion !== 1) {
    throw new Error(`unsupported config schema version ${schema.schemaVersion}`);
  }

  function checkJsonFile(file, rule, detail) {
    let raw;
    try {
      raw = fs.readFileSync(file, "utf8");
    } catch (error) {
      fail(file, `cannot read file: ${error.message}`);
      return;
    }
    let value;
    try {
      value = JSON.parse(raw);
    } catch (error) {
      fail(file, `invalid JSON: ${error.message}`);
      return;
    }
    const found = problem(value, rule, "<root>");
    if (found) fail(file, found);
    else pass(file, detail);
  }

  function checkTomlFile(file, config) {
    let raw;
    try {
      raw = fs.readFileSync(file, "utf8");
    } catch (error) {
      fail(file, `cannot read file: ${error.message}`);
      return;
    }
    const found = tomlProblem(raw, config);
    if (found) fail(file, found);
    else pass(file, `${config.requiredTable ?? "defaults"} table parsed`);
  }

  for (const entry of schema.files ?? []) {
    const file = path.join(root, entry.path);
    checkJsonFile(file, entry.rule, "required keys and values are valid");
  }

  for (const entry of schema.directories ?? []) {
    const dir = path.join(root, entry.dir);
    if (!fs.existsSync(dir)) {
      if (entry.optional) skip(dir, "directory not present (optional)");
      else fail(dir, "required directory is missing");
      continue;
    }
    let names;
    try {
      names = fs.readdirSync(dir).filter((name) => name.endsWith(entry.extension)).sort();
    } catch (error) {
      fail(dir, `cannot list directory: ${error.message}`);
      continue;
    }
    if (!names.length) {
      skip(dir, `no ${entry.extension} files found`);
      continue;
    }
    for (const name of names) {
      const file = path.join(dir, name);
      if (entry.toml) checkTomlFile(file, entry.toml);
      else checkJsonFile(file, entry.rule, "required keys and values are valid");
    }
  }

  console.log(`Config validation: ${passed} passed, ${failed} failed`);
  return { passed, failed };
}

const invokedDirectly =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : SCRIPT_ROOT;
  const result = validateConfigSchema(root);
  process.exit(result.failed ? 1 : 0);
}
