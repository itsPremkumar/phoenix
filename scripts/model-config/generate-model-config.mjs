/**
 * Deterministically generate config/generated/*.json from the TOML authorities.
 *
 *   node scripts/generate-model-config.mjs [repo-root]
 *   node scripts/generate-model-config.mjs --check [repo-root]
 *
 * There is NO TOML npm dependency in this repository (no root package.json and
 * no node_modules with a toml parser), so this script contains a small STRICT
 * parser sufficient for the project's TOML subset. Supported: comments,
 * bare/quoted dotted keys, scalars (string/integer/float/boolean), arrays and
 * inline tables, [table] and [[array-of-tables]] headers including nested
 * tables under the current array element, and multi-line arrays/inline tables.
 * Unsupported (deliberately rejected, not silently mis-parsed): multi-line
 * basic/literal strings, datetime values, dotted assignment keys with quoted
 * parts containing escapes, and heterogeneous arrays. All authority files are
 * plain scalars/arrays/tables, so this subset is sufficient; the Rust loader
 * must still use the `toml` crate as its parser.
 *
 * Paths, counts and validation patterns are NOT re-declared here: they are
 * read from config/spec/model-config-invariants.json, the single source of
 * truth shared with the Rust validator. The named exports below are kept so
 * existing importers do not need to change.
 */
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const SCRIPT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

/** The shared contract. Read once, synchronously, before any generator work. */
export const SPEC_PATH = path.join(SCRIPT_ROOT, "config/spec/model-config-invariants.json");
export const SPEC = JSON.parse(
  fs.readFileSync(SPEC_PATH, "utf8").replace(/^\uFEFF/, ""),
);
if (SPEC?.schema_version !== 1 || !SPEC.paths || !SPEC.counts || !SPEC.patterns || !Array.isArray(SPEC.codes)) {
  throw new Error(`invalid invariant spec: ${SPEC_PATH}`);
}

// Map the contract's path names onto the historical importer-facing names.
export const PATHS = Object.freeze({
  models: SPEC.paths.models,
  providers: SPEC.paths.providers,
  operator: SPEC.paths.operator_template,
  catalog: SPEC.paths.generated_catalog,
  pricing: SPEC.paths.generated_pricing,
  manifest: SPEC.paths.manifest,
  ledger: SPEC.paths.plugin_ledger,
  envExample: SPEC.paths.env_example,
  secretsExample: SPEC.paths.secrets_example,
});

/** Exact scale invariants for the migration source (S1/G1), from the spec. */
export const EXPECTED_MODEL_COUNT = SPEC.counts.models;
export const EXPECTED_PROVIDER_COUNT = SPEC.counts.providers;

const IDENT = /^[A-Za-z0-9_-]+$/;

/** Strip comments and track bracket depth outside strings for one physical line. */
function scanLine(line) {
  let code = "";
  let quote = null;
  let depth = 0;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (quote === null) {
      if (ch === "#") break;
      if (ch === '"' || ch === "'") quote = ch;
      else if (ch === "[" || ch === "{") depth++;
      else if (ch === "]" || ch === "}") depth--;
      code += ch;
    } else {
      code += ch;
      if (quote === '"' && ch === "\\") {
        i++;
        if (i < line.length) code += line[i];
      } else if (ch === quote) quote = null;
    }
  }
  if (quote !== null) throw new Error("unterminated string on line");
  return { code: code.trim(), depth };
}

function splitDotted(text, line) {
  const parts = [];
  let buffer = "";
  let quote = null;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quote === null) {
      if (ch === ".") {
        parts.push(buffer.trim());
        buffer = "";
        continue;
      }
      if (ch === '"' || ch === "'") quote = ch;
    } else if (ch === quote) {
      if (quote === '"' && buffer.includes("\\") && text[i - 1] === "\\") {
        // escape handled by the scalar parser below; keep scanning
      } else {
        quote = null;
      }
    }
    buffer += ch;
  }
  parts.push(buffer.trim());
  return parts.map((part) => {
    if (part.startsWith('"') && part.endsWith('"') && part.length >= 2) {
      return { key: parseBasicString(part.slice(1, -1), line) };
    }
    if (part.startsWith("'") && part.endsWith("'") && part.length >= 2) {
      return { key: part.slice(1, -1) };
    }
    if (!IDENT.test(part)) throw new Error(`invalid key ${JSON.stringify(part)}`);
    return { key: part };
  });
}

function parseBasicString(body, line) {
  let out = "";
  for (let i = 0; i < body.length; i++) {
    const ch = body[i];
    if (ch !== "\\") {
      out += ch;
      continue;
    }
    const esc = body[++i];
    if (esc === undefined) throw new Error(`line ${line}: dangling escape in string`);
    const map = { n: "\n", t: "\t", r: "\r", b: "\b", f: "\f", '"': '"', "\\": "\\" };
    if (Object.prototype.hasOwnProperty.call(map, esc)) out += map[esc];
    else if (esc === "u") {
      const hex = body.slice(i + 1, i + 5);
      if (!/^[0-9a-fA-F]{4}$/.test(hex)) throw new Error(`line ${line}: invalid \\u escape`);
      out += String.fromCharCode(parseInt(hex, 16));
      i += 4;
    } else throw new Error(`line ${line}: unsupported escape \\${esc}`);
  }
  return out;
}

function parseValue(source, line) {
  let pos = 0;
  const ws = () => {
    while (pos < source.length && /\s/.test(source[pos])) pos++;
  };
  const takeString = (quoteChar) => {
    pos++; // opening quote
    let out = "";
    while (pos < source.length && source[pos] !== quoteChar) {
      if (quoteChar === '"' && source[pos] === "\\") {
        out += source[pos++] + (source[pos] ?? "");
        pos++;
        continue;
      }
      out += source[pos++];
    }
    if (source[pos] !== quoteChar) throw new Error(`line ${line}: unterminated string`);
    pos++;
    return quoteChar === '"' ? parseBasicString(out, line) : out;
  };
  const parseArray = () => {
    pos++; // '['
    const result = [];
    ws();
    if (source[pos] === "]") {
      pos++;
      return result;
    }
    for (;;) {
      result.push(value());
      ws();
      if (source[pos] === ",") {
        pos++;
        ws();
        if (source[pos] === "]") {
          pos++;
          return result;
        }
        continue;
      }
      if (source[pos] === "]") {
        pos++;
        return result;
      }
      throw new Error(`line ${line}: expected ',' or ']' in array`);
    }
  };
  const parseInlineTable = () => {
    pos++; // '{'
    const result = {};
    ws();
    if (source[pos] === "}") {
      pos++;
      return result;
    }
    for (;;) {
      ws();
      const start = pos;
      while (pos < source.length && source[pos] !== "=") pos++;
      if (pos >= source.length) throw new Error(`line ${line}: expected '=' in inline table`);
      const key = source.slice(start, pos).trim();
      if (!IDENT.test(key)) throw new Error(`line ${line}: invalid inline-table key ${JSON.stringify(key)}`);
      if (Object.prototype.hasOwnProperty.call(result, key)) {
        throw new Error(`line ${line}: duplicate key ${key}`);
      }
      pos++;
      result[key] = value();
      ws();
      if (source[pos] === ",") {
        pos++;
        ws();
        if (source[pos] === "}") {
          pos++;
          return result;
        }
        continue;
      }
      if (source[pos] === "}") {
        pos++;
        return result;
      }
      throw new Error(`line ${line}: expected ',' or '}' in inline table`);
    }
  };
  const value = () => {
    ws();
    const ch = source[pos];
    if (ch === '"' || ch === "'") return takeString(ch);
    if (ch === "[") return parseArray();
    if (ch === "{") return parseInlineTable();
    const rest = source.slice(pos);
    const bool = rest.match(/^(true|false)(?=[\s,\]}]|$)/);
    if (bool) {
      pos += bool[0].length;
      return bool[1] === "true";
    }
    const number = rest.match(/^[+-]?(?:\d+\.\d*|\.\d+|\d+)(?:[eE][+-]?\d+)?(?=[\s,\]}]|$)/);
    if (number) {
      pos += number[0].length;
      const parsed = Number(number[0]);
      if (!Number.isFinite(parsed)) throw new Error(`line ${line}: non-finite number ${number[0]}`);
      return parsed;
    }
    throw new Error(`line ${line}: unsupported value ${JSON.stringify(rest.slice(0, 30))}`);
  };
  const result = value();
  ws();
  if (pos < source.length) throw new Error(`line ${line}: trailing characters after value`);
  return result;
}

/**
 * Walk a table path. Array segments carry an index; a plain key encountered
 * while the current node is an array-of-tables descends into its last element.
 */
function walk(root, segments, { create = false, line = 1, path = null } = {}) {
  let node = root;
  const descend = () => {
    if (!node.length) throw new Error(`line ${line}: empty array-of-tables in path`);
    if (path && path.length) {
      const last = path[path.length - 1];
      if (last.index === undefined) path[path.length - 1] = { key: last.key, index: node.length - 1 };
    }
    node = node[node.length - 1];
  };
  for (const seg of segments) {
    while (Array.isArray(node) && seg.index === undefined) descend();
    if (node === null || typeof node !== "object") {
      throw new Error(`line ${line}: path element ${seg.key} is not a table`);
    }
    if (seg.index !== undefined) {
      // An indexed segment selects element `index` of the array stored at `key`.
      if (!Object.prototype.hasOwnProperty.call(node, seg.key)) {
        if (!create) throw new Error(`line ${line}: unknown array-of-tables ${seg.key}`);
        node[seg.key] = [];
      }
      const array = node[seg.key];
      if (!Array.isArray(array)) throw new Error(`line ${line}: expected array-of-tables`);
      if (!array[seg.index]) {
        if (!create) throw new Error(`line ${line}: missing array element for ${seg.key}`);
        array[seg.index] = {};
      }
      node = array[seg.index];
      if (path) path.push({ key: seg.key, index: seg.index });
    } else {
      if (!Object.prototype.hasOwnProperty.call(node, seg.key)) {
        if (!create) throw new Error(`line ${line}: unknown table ${seg.key}`);
        node[seg.key] = {};
      }
      node = node[seg.key];
      if (path) path.push({ key: seg.key });
    }
  }
  // A path ending at an array-of-tables addresses its last element. Without
  // this, nested [[models.capabilities]] / [[models.tiers]] would be attached
  // to the models array instead of the current model element.
  if (Array.isArray(node)) descend();
  return node;
}

/** Identity of a table header including array-of-tables element indices. */
function tableIdentity(root, segments) {
  const parts = [];
  let node = root;
  for (const seg of segments) {
    while (Array.isArray(node)) {
      parts.push(`#${node.length - 1}`);
      node = node[node.length - 1];
    }
    parts.push(seg.key);
    node = node?.[seg.key];
  }
  return parts.join("\u0000");
}

/** Strict, small TOML parser (see the module header for the supported subset). */
export function parseToml(input, label = "TOML") {
  const text = String(input).replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n");
  const root = {};
  let currentPath = [];
  let buffer = "";
  let bufferLine = 1;
  let depth = 0;
  const explicitTables = new Set();
  const fail = (line, message) => {
    throw new Error(`${label}:${line}: ${message}`);
  };

  const process = (statement, line) => {
    if (statement.startsWith("[[") && statement.endsWith("]]")) {
      const segments = splitDotted(statement.slice(2, -2).trim(), line);
      const parentPath = [];
      const parent = walk(root, segments.slice(0, -1), { line, path: parentPath });
      const key = segments[segments.length - 1].key;
      if (!Object.prototype.hasOwnProperty.call(parent, key)) parent[key] = [];
      if (!Array.isArray(parent[key])) fail(line, `${key} is not an array-of-tables`);
      parent[key].push({});
      currentPath = [...parentPath, { key, index: parent[key].length - 1 }];
      return;
    }
    if (statement.startsWith("[") && statement.endsWith("]")) {
      const segments = splitDotted(statement.slice(1, -1).trim(), line);
      const id = tableIdentity(root, segments);
      if (explicitTables.has(id)) fail(line, `duplicate table [${segments.map((s) => s.key).join(".")}]`);
      explicitTables.add(id);
      const path = [];
      walk(root, segments, { create: true, line, path });
      currentPath = path;
      return;
    }
    const eq = statement.indexOf("=");
    if (eq <= 0) fail(line, `unexpected TOML statement ${JSON.stringify(statement.slice(0, 60))}`);
    const segments = splitDotted(statement.slice(0, eq).trim(), line);
    const value = parseValue(statement.slice(eq + 1).trim(), line);
    const parent = walk(root, currentPath, { line });
    let node = parent;
    for (let i = 0; i < segments.length - 1; i++) {
      const key = segments[i].key;
      if (!Object.prototype.hasOwnProperty.call(node, key)) node[key] = {};
      else if (node[key] === null || typeof node[key] !== "object") fail(line, `duplicate key ${key}`);
      node = node[key];
    }
    const last = segments[segments.length - 1].key;
    if (Object.prototype.hasOwnProperty.call(node, last)) fail(line, `duplicate key ${last}`);
    node[last] = value;
  };

  // Stream physical lines by index instead of materialising a ~150k-element
  // array of lines for the full-scale authority (memory stays bounded).
  let cursor = 0;
  let lineNo = 1;
  while (cursor <= text.length) {
    let end = text.indexOf("\n", cursor);
    if (end === -1) end = text.length;
    let scanned;
    try {
      scanned = scanLine(text.slice(cursor, end));
    } catch (error) {
      fail(lineNo, error.message);
    }
    if (!buffer && !scanned.code) {
      cursor = end + 1;
      lineNo++;
      continue;
    }
    if (!buffer) bufferLine = lineNo;
    buffer += (buffer ? " " : "") + scanned.code;
    depth += scanned.depth;
    if (depth === 0) {
      process(buffer, bufferLine);
      buffer = "";
    }
    cursor = end + 1;
    lineNo++;
  }
  if (depth !== 0 || buffer.trim()) fail(bufferLine, "unbalanced brackets in TOML");
  return root;
}

/** Deterministic serializer: recursively sorted keys, 2-space indent, LF, final newline. */
export function stableStringify(value) {
  // Chunked emission: the full catalog has ~9k models, so building nested
  // strings recursively would allocate the whole document many times over.
  // Chunks are joined once, preserving the exact historical byte layout.
  const chunks = [];
  const render = (node, level) => {
    const pad = "  ".repeat(level);
    if (Array.isArray(node)) {
      if (!node.length) {
        chunks.push("[]");
        return;
      }
      chunks.push("[\n");
      for (let i = 0; i < node.length; i++) {
        chunks.push(pad, "  ");
        render(node[i], level + 1);
        chunks.push(i === node.length - 1 ? "\n" : ",\n");
      }
      chunks.push(pad, "]");
      return;
    }
    if (node !== null && typeof node === "object") {
      const keys = Object.keys(node).sort();
      if (!keys.length) {
        chunks.push("{}");
        return;
      }
      chunks.push("{\n");
      for (let i = 0; i < keys.length; i++) {
        const key = keys[i];
        chunks.push(pad, "  ", JSON.stringify(key), ": ");
        render(node[key], level + 1);
        chunks.push(i === keys.length - 1 ? "\n" : ",\n");
      }
      chunks.push(pad, "}");
      return;
    }
    chunks.push(JSON.stringify(node) ?? "null");
  };
  render(value, 0);
  chunks.push("\n");
  return chunks.join("");
}

export function sha256Hex(bytes) {
  return crypto.createHash("sha256").update(bytes).digest("hex");
}

/** Normalize UTF-8 source text to the repository's LF convention before hashing or parsing. */
export function canonicalSourceBytes(bytes) {
  return Buffer.from(Buffer.from(bytes).toString("utf8").replace(/\r\n?/g, "\n"), "utf8");
}

function requireModelAuthority(doc) {
  if (doc.schema_version !== 1) throw new Error("models.toml: schema_version must be 1");
  if (!Array.isArray(doc.models) || !doc.models.length) throw new Error("models.toml: models must be a non-empty array");
  if (!doc.aliases || typeof doc.aliases !== "object" || Array.isArray(doc.aliases)) {
    throw new Error("models.toml: [aliases] is required");
  }
  for (const model of doc.models) {
    if (typeof model.canonical_id !== "string" || !model.canonical_id) {
      throw new Error("models.toml: every model needs a canonical_id");
    }
    if (!model.cost_per_million || typeof model.cost_per_million !== "object") {
      throw new Error(`models.toml: ${model.canonical_id} needs [models.cost_per_million]`);
    }
  }
  return doc;
}

function requireProviderAuthority(doc) {
  if (doc.schema_version !== 1) throw new Error("providers.toml: schema_version must be 1");
  if (!Array.isArray(doc.providers) || !doc.providers.length) {
    throw new Error("providers.toml: providers must be a non-empty array");
  }
  for (const provider of doc.providers) {
    if (typeof provider.id !== "string" || typeof provider.base_url !== "string") {
      throw new Error("providers.toml: every provider needs id and base_url");
    }
  }
  return doc;
}

/**
 * Report case-insensitive duplicate pricing keys. Advisory only: the spec's
 * `case_collision_policy` records that this is reported, not repaired, until
 * an operator signs off. Never alters ids, rates or generated bytes.
 */
export function findCaseCollisions(pricing) {
  if (!pricing || typeof pricing !== "object" || Array.isArray(pricing)) return [];
  const groups = new Map();
  for (const [id, rate] of Object.entries(pricing)) {
    const folded = id.toLowerCase();
    if (!groups.has(folded)) groups.set(folded, []);
    groups.get(folded).push({ id, rate });
  }
  return [...groups.entries()]
    .filter(([, entries]) => entries.length > 1)
    .map(([key, entries]) => ({ key, entries }));
}

/** Deterministic one-line rate rendering for collision warnings. */
function compactRate(rate) {
  if (!rate || typeof rate !== "object" || Array.isArray(rate)) return JSON.stringify(rate) ?? "null";
  return `{${Object.keys(rate)
    .sort()
    .map((key) => `${JSON.stringify(key)}:${JSON.stringify(rate[key])}`)
    .join(",")}}`;
}

export function formatCaseCollisions(collisions) {
  return collisions.map(
    ({ key, entries }) =>
      `  ${key}: ${entries.map(({ id, rate }) => `${id} -> ${compactRate(rate)}`).join(" | ")}`,
  );
}

/** Compute all generated bytes in memory. Never writes and never embeds config in Rust. */
export function computeArtifacts(root = SCRIPT_ROOT, { reportWarnings = true } = {}) {
  const modelPath = path.join(root, PATHS.models);
  const providerPath = path.join(root, PATHS.providers);
  const modelBytes = canonicalSourceBytes(fs.readFileSync(modelPath));
  const providerBytes = canonicalSourceBytes(fs.readFileSync(providerPath));
  const models = requireModelAuthority(parseToml(modelBytes.toString("utf8"), PATHS.models));
  const providers = requireProviderAuthority(parseToml(providerBytes.toString("utf8"), PATHS.providers));
  // Refuse to emit a partial catalog: a truncated authority would otherwise
  // produce a perfectly valid but silently incomplete generated cache.
  if (models.models.length !== EXPECTED_MODEL_COUNT) {
    throw new Error(`models.toml: expected ${EXPECTED_MODEL_COUNT} models, found ${models.models.length}`);
  }
  if (providers.providers.length !== EXPECTED_PROVIDER_COUNT) {
    throw new Error(`providers.toml: expected ${EXPECTED_PROVIDER_COUNT} providers, found ${providers.providers.length}`);
  }

  const modelList = [...models.models].sort((a, b) => a.canonical_id.localeCompare(b.canonical_id));
  const providerList = [...providers.providers].sort((a, b) => a.id.localeCompare(b.id));
  const catalog = {
    schema_version: 1,
    aliases: { ...models.aliases },
    models: modelList,
    providers: providerList,
  };
  // Exact canonical ids only. No families, no contains, no glob, no substring matching.
  const pricing = {};
  for (const model of modelList) pricing[model.canonical_id] = { ...model.cost_per_million };

  // Advisory report only: colliding keys are emitted verbatim and no price or
  // authority data is changed. The gate reports the same collisions separately.
  const caseCollisions = findCaseCollisions(pricing);
  if (reportWarnings && caseCollisions.length) {
    console.warn(
      `  [WARN] E_PRICE_KEY_COLLISION: ${caseCollisions.length} case-insensitive duplicate pricing key group(s) emitted (non-blocking; operator sign-off pending)`,
    );
    for (const line of formatCaseCollisions(caseCollisions)) console.warn(line);
  }

  const catalogText = stableStringify(catalog);
  const pricingText = stableStringify(pricing);
  const manifest = {
    schema_version: 1,
    generator: "scripts/generate-model-config.mjs",
    sources: {
      [PATHS.models]: { bytes: modelBytes.length, sha256: sha256Hex(modelBytes) },
      [PATHS.providers]: { bytes: providerBytes.length, sha256: sha256Hex(providerBytes) },
    },
    outputs: {
      [PATHS.catalog]: {
        bytes: Buffer.byteLength(catalogText),
        sha256: sha256Hex(catalogText),
        model_count: modelList.length,
        alias_count: Object.keys(models.aliases).length,
        provider_count: providerList.length,
      },
      [PATHS.pricing]: {
        bytes: Buffer.byteLength(pricingText),
        sha256: sha256Hex(pricingText),
        model_count: modelList.length,
      },
    },
  };
  const manifestText = stableStringify(manifest);
  return {
    files: new Map([
      [PATHS.catalog, catalogText],
      [PATHS.pricing, pricingText],
      [PATHS.manifest, manifestText],
    ]),
    modelIds: modelList.map((model) => model.canonical_id),
    providerIds: providerList.map((provider) => provider.id),
    aliasKeys: Object.keys(models.aliases),
    caseCollisions,
    manifest,
    documents: { models, providers },
  };
}

/** Generate or verify. In --check mode nothing is written. */
export function generateModelConfig(root = SCRIPT_ROOT, { check = false, quiet = false } = {}) {
  const artifacts = computeArtifacts(root, { reportWarnings: !quiet });
  const drift = [];
  if (check) {
    for (const [rel, expected] of artifacts.files) {
      const file = path.join(root, rel);
      let actual = null;
      try {
        actual = fs.readFileSync(file, "utf8");
      } catch {
        drift.push(`${rel}: missing`);
        continue;
      }
      if (actual !== expected) drift.push(`${rel}: content differs from generated bytes`);
    }
  } else {
    for (const [rel, text] of artifacts.files) {
      const file = path.join(root, rel);
      if (!fs.existsSync(path.dirname(file))) fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, text, "utf8");
      if (!quiet) console.log(`  [WRITE] ${rel}`);
    }
  }
  return { drift, artifacts, caseCollisions: artifacts.caseCollisions };
}

const invokedDirectly =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) {
  const args = process.argv.slice(2);
  const check = args.includes("--check");
  const positional = args.find((arg) => !arg.startsWith("--"));
  const root = positional ? path.resolve(positional) : SCRIPT_ROOT;
  try {
    const { drift } = generateModelConfig(root, { check });
    if (check && drift.length) {
      for (const line of drift) console.error(`  [DRIFT] ${line}`);
      process.exit(1);
    }
    console.log(
      check
        ? `model config: generated artifacts are up to date (${root})`
        : `model config: generated artifacts written (${root})`,
    );
  } catch (error) {
    console.error(`generate-model-config: ${error.message}`);
    process.exit(1);
  }
}
