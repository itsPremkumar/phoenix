/**
 * CI gate for the model-configuration authority (architecture doc §8, I1-I10).
 *
 *   node scripts/check-model-config.mjs [repo-root]
 *
 * Exit 1 when any invariant fails. Import `checkModelConfig(root)` to run it
 * from a test harness; it returns { passed, failed, issues }.
 *
 * Scope note: the legacy config/catalogs/** registries are import-only until
 * stage S5, so I7 rejects embedding/compiling the NEW editable authorities and
 * generated caches, not the pre-existing legacy catalog compressor.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  EXPECTED_MODEL_COUNT,
  EXPECTED_PROVIDER_COUNT,
  PATHS,
  SCRIPT_ROOT,
  computeArtifacts,
  parseToml,
  sha256Hex,
} from "./generate-model-config.mjs";

export const INVARIANTS = Object.freeze(["I1", "I2", "I3", "I4", "I5", "I6", "I7", "I8", "I9", "I10"]);

const IGNORED_DIRS = new Set([
  ".git",
  "target",
  "node_modules",
  ".pnpm-store",
  ".npm-cache",
  ".tmp",
  ".phoenix",
]);
// 302AI_API_KEY legitimately starts with a digit; wafer.ai is a canonical
// provider prefix from the migration source.
const ENV_NAME = /^[A-Z0-9][A-Z0-9_]*$/;
const PROVIDER_ID = /^[a-z0-9][a-z0-9_.-]*$/;
const CAPABILITY_STATE = new Set(["supported", "not_verified", "unsupported"]);

function walkFiles(root, extensions, maxDepth = 12) {
  const found = [];
  const stack = [[root, 0]];
  while (stack.length) {
    const [dir, depth] = stack.pop();
    if (depth > maxDepth || !fs.existsSync(dir)) continue;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (!IGNORED_DIRS.has(entry.name)) stack.push([full, depth + 1]);
      } else if (entry.isFile() && extensions.some((ext) => entry.name.endsWith(ext))) {
        found.push(full);
      }
    }
  }
  return found;
}

function withoutComment(line) {
  let quote = null;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (quote === null) {
      if (ch === "#") return line.slice(0, i);
      if (ch === '"' || ch === "'") quote = ch;
    } else if (ch === quote && line[i - 1] !== "\\") {
      quote = null;
    }
  }
  return line;
}

/** Collect `[[providers]]` blocks with their physical line numbers. */
function providerBlocks(text) {
  const blocks = [];
  let current = null;
  for (const [index, physical] of text.split(/\r?\n/).entries()) {
    const line = withoutComment(physical).trim();
    if (line === "[[providers]]") {
      current = { start: index + 1, lines: [] };
      blocks.push(current);
      continue;
    }
    if (line.startsWith("[")) {
      current = null;
      continue;
    }
    if (current && line) current.lines.push({ line: index + 1, text: line });
  }
  return blocks;
}

/** Collect `default_model` assignments inside each `[profiles.<name>]` block. */
function profileDefaultLines(text) {
  const blocks = new Map();
  let current = null;
  for (const [index, physical] of text.split(/\r?\n/).entries()) {
    const line = withoutComment(physical).trim();
    const header = line.match(/^\[profiles\.([A-Za-z0-9_-]+)\]$/);
    if (header) {
      current = header[1];
      blocks.set(current, []);
      continue;
    }
    if (line.startsWith("[")) {
      current = null;
      continue;
    }
    if (current && /^default_model\s*=/.test(line)) blocks.get(current).push(index + 1);
  }
  return blocks;
}

export function checkModelConfig(root = SCRIPT_ROOT, { quiet = false } = {}) {
  const issues = [];
  const log = quiet ? () => {} : (...args) => console.log(...args);
  const add = (code, file, message) => issues.push({ code, file, message });
  const read = (rel) => {
    const file = path.join(root, rel);
    return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : null;
  };
  const display = (file) => (path.isAbsolute(file) ? path.relative(root, file) : file).split(path.sep).join("/");

  const raw = {
    models: read(PATHS.models) ?? "",
    providers: read(PATHS.providers) ?? "",
    operator: read(PATHS.operator) ?? "",
  };
  const parsed = {};
  for (const [key, rel] of [
    ["models", PATHS.models],
    ["providers", PATHS.providers],
    ["operator", PATHS.operator],
  ]) {
    try {
      parsed[key] = parseToml(raw[key], rel);
    } catch (error) {
      add("E_SCHEMA", rel, error.message);
      parsed[key] = {};
    }
  }

  const models = Array.isArray(parsed.models.models) ? parsed.models.models : [];
  const providers = Array.isArray(parsed.providers.providers) ? parsed.providers.providers : [];
  const aliases = parsed.models.aliases && typeof parsed.models.aliases === "object" ? parsed.models.aliases : {};
  const profiles = parsed.operator.profiles && typeof parsed.operator.profiles === "object" ? parsed.operator.profiles : {};
  const canonicalIds = models.map((model) => model.canonical_id).filter((id) => typeof id === "string");
  const canonicalSet = new Set(canonicalIds);
  const providerIds = providers.map((provider) => provider.id).filter((id) => typeof id === "string");
  const providerSet = new Set(providerIds);
  const modelById = new Map(models.filter((m) => typeof m.canonical_id === "string").map((m) => [m.canonical_id, m]));

  /** I1 — unique canonical id; generated pricing keys equal the source set. */
  const checkI1 = () => {
    if (canonicalIds.length !== EXPECTED_MODEL_COUNT) {
      add(
        "E_COUNT_MISMATCH",
        PATHS.models,
        `expected exactly ${EXPECTED_MODEL_COUNT} models, found ${canonicalIds.length}`,
      );
    }
    const seen = new Set();
    for (const [index, line] of raw.models.split(/\r?\n/).entries()) {
      const match = line.match(/^\s*canonical_id\s*=\s*"([^"]+)"/);
      if (!match) continue;
      if (seen.has(match[1])) add("E_MODEL_DUP_ID", PATHS.models, `duplicate canonical_id ${match[1]} at line ${index + 1}`);
      seen.add(match[1]);
    }
    for (const id of canonicalIds) {
      if (!seen.has(id)) add("E_MODEL_DUP_ID", PATHS.models, `canonical_id ${id} was not found by the line scan`);
    }
    const pricingText = read(PATHS.pricing);
    if (pricingText === null) return; // I6 reports missing generated artifacts
    let pricing;
    try {
      pricing = JSON.parse(pricingText.replace(/^\uFEFF/, ""));
    } catch (error) {
      add("E_MODEL_DUP_ID", PATHS.pricing, `invalid generated JSON: ${error.message}`);
      return;
    }
    const keySet = new Set(Object.keys(pricing));
    for (const key of keySet) {
      if (!canonicalSet.has(key)) add("E_MODEL_DUP_ID", PATHS.pricing, `price key ${key} has no source model`);
    }
    for (const id of canonicalSet) {
      if (!keySet.has(id)) add("E_MODEL_DUP_ID", PATHS.pricing, `missing generated price for ${id}`);
    }
  };

  /** I2 — one base URL per provider; no request-path suffix; distinct protocol ids. */
  const checkI2 = () => {
    if (providerIds.length !== EXPECTED_PROVIDER_COUNT) {
      add(
        "E_COUNT_MISMATCH",
        PATHS.providers,
        `expected exactly ${EXPECTED_PROVIDER_COUNT} providers, found ${providerIds.length}`,
      );
    }
    const blocks = providerBlocks(raw.providers);
    for (const block of blocks) {
      const urlLines = block.lines.filter(({ text }) =>
        /^(base_url|base_urls|alt_base_url|secondary_base_url|base_url_2)\s*=/.test(text),
      );
      if (urlLines.length !== 1 || !/^base_url\s*=/.test(urlLines[0]?.text ?? "")) {
        add("E_PROVIDER_MULTI_URL", PATHS.providers, `provider block at line ${block.start} must have exactly one base_url`);
      }
      for (const { line, text } of urlLines) {
        const value = (text.match(/=\s*(.*)$/)?.[1] ?? "").trim().replace(/^["']|["']$/g, "");
        if (/\/chat\/completions\/?$/.test(value)) {
          add("E_PROVIDER_MULTI_URL", PATHS.providers, `line ${line}: base_url must not include /chat/completions`);
        }
      }
    }
    const seen = new Set();
    for (const provider of providers) {
      if (seen.has(provider.id)) add("E_PROVIDER_MULTI_URL", PATHS.providers, `duplicate provider id ${provider.id}`);
      seen.add(provider.id);
    }
  };

  /** I3 — env NAME shape; shared names declared with their exact provider set. */
  const checkI3 = () => {
    const declared = parsed.providers.shared_env ?? {};
    const byEnv = new Map();
    for (const provider of providers) {
      const env = provider.api_key_env;
      if (env === undefined || env === null) continue; // keyless
      if (typeof env !== "string" || !ENV_NAME.test(env)) {
        add("E_ENV_KEY_SHAPE", PATHS.providers, `provider ${provider.id}: api_key_env must be an env NAME or null`);
        continue;
      }
      byEnv.set(env, [...(byEnv.get(env) ?? []), provider.id]);
    }
    for (const [env, ids] of byEnv) {
      if (ids.length < 2) continue;
      const declaration = declared[env];
      if (
        !Array.isArray(declaration) ||
        declaration.length !== ids.length ||
        ids.some((id) => !declaration.includes(id))
      ) {
        add(
          "E_ENV_KEY_SHAPE",
          PATHS.providers,
          `shared env ${env} (${ids.join(", ")}) needs a [shared_env] declaration with the exact provider set`,
        );
      }
    }
  };

  /** I4 — one default_model per profile; eval/judge resolve inside the profile. */
  const checkI4 = () => {
    for (const [name, lines] of profileDefaultLines(raw.operator)) {
      if (lines.length !== 1) {
        add("E_DEFAULT_UNRESOLVED", PATHS.operator, `profile ${name} has ${lines.length} default_model assignments (expected 1)`);
      }
    }
    const aliasSet = new Set(Object.keys(aliases));
    for (const [name, profile] of Object.entries(profiles)) {
      if (!profile || typeof profile !== "object" || Array.isArray(profile)) continue;
      if (typeof profile.default_model !== "string" || !profile.default_model) {
        add("E_DEFAULT_UNRESOLVED", PATHS.operator, `profile ${name} has no resolvable default_model`);
      }
      const localModels = new Set(Object.keys(profile.models ?? {}));
      for (const field of ["default_model", "eval_model", "judge_model"]) {
        const value = profile[field];
        if (value === undefined || value === null) continue;
        if (!aliasSet.has(value) && !canonicalSet.has(value) && !localModels.has(value)) {
          add("E_DEFAULT_UNRESOLVED", PATHS.operator, `profile ${name}.${field} = ${value} does not resolve inside the profile`);
        }
      }
    }
  };

  /** I5 — env-only secrets: no secret-looking values; tracked .env* blank only. */
  const checkI5 = () => {
    // Match whole key segments so `max_output_tokens` is not read as a token.
    const secretKey = /(?:^|[_-])(?:api[_-]?key|secret|token|password|credential|authorization)(?:$|[_-])/i;
    const allowed = new Set(["", "none", "null", "api_key", "oauth_device_code", "oauth_external", "aws_sdk"]);
    const leaked = /\b(?:sk-[A-Za-z0-9]{12,}|ghp_[A-Za-z0-9]{20,}|gho_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AIza[0-9A-Za-z_-]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|Bearer\s+[A-Za-z0-9._-]{12,})/;
    const scanTargets = [
      PATHS.models,
      PATHS.providers,
      PATHS.operator,
      ...walkFiles(path.join(root, "config/generated"), [".json"], 2).map(display),
      ...walkFiles(path.join(root, "config/schema"), [".json"], 2).map(display),
    ];
    for (const rel of scanTargets) {
      const text = read(rel);
      if (text === null) continue;
      for (const physical of text.split(/\r?\n/)) {
        const line = withoutComment(physical);
        if (leaked.test(line)) add("E_ENV_VALUE", rel, "secret-looking literal in tracked config");
        const assignment = line.match(/^\s*([A-Za-z0-9_.-]+)\s*=\s*(.+)$/);
        const jsonAssignment = line.match(/^\s*"([A-Za-z0-9_.-]+)"\s*:\s*"(.*)"\s*,?\s*$/);
        const key = assignment?.[1] ?? jsonAssignment?.[1];
        const value = (assignment?.[2] ?? jsonAssignment?.[2] ?? "").trim().replace(/,$/, "").replace(/^["']|["']$/g, "");
        if (
          !key ||
          ENV_NAME.test(key) || // uppercase key IS an env name, e.g. [shared_env]
          !secretKey.test(key) ||
          /_env$/i.test(key) ||
          /\benv\b/i.test(key)
        ) {
          continue;
        }
        if (!allowed.has(value.toLowerCase()) && !ENV_NAME.test(value)) {
          add("E_ENV_VALUE", rel, `${key} must be an env NAME or null/empty, never a value`);
        }
      }
    }
    for (const rel of [".env.example", "config/secrets.example.env"]) {
      const text = read(rel);
      if (text === null) continue;
      for (const physical of text.split(/\r?\n/)) {
        const line = physical.trim();
        if (!line || line.startsWith("#")) continue;
        if (!/^[A-Z][A-Z0-9_]*=\s*(?:"")?\s*$/.test(line)) {
          add("E_ENV_VALUE", rel, "tracked .env* templates must contain names with blank values only");
        }
      }
    }
  };

  /** I6 — manifest source hashes and byte-identical regeneration. */
  const checkI6 = () => {
    let artifacts;
    try {
      artifacts = computeArtifacts(root);
    } catch (error) {
      add("E_HASH_MISMATCH", "", `cannot recompute generated artifacts: ${error.message}`);
      return;
    }
    for (const [rel, expected] of artifacts.files) {
      const file = path.join(root, rel);
      if (!fs.existsSync(file)) {
        add("E_HASH_MISMATCH", rel, "generated artifact is missing; run node scripts/generate-model-config.mjs");
        continue;
      }
      if (!fs.readFileSync(file).equals(Buffer.from(expected, "utf8"))) {
        add("E_HASH_MISMATCH", rel, "generated bytes differ; run node scripts/generate-model-config.mjs");
      }
    }
    const manifestText = read(PATHS.manifest);
    if (manifestText === null) return;
    let manifest;
    try {
      manifest = JSON.parse(manifestText.replace(/^\uFEFF/, ""));
    } catch (error) {
      add("E_HASH_MISMATCH", PATHS.manifest, `invalid JSON: ${error.message}`);
      return;
    }
    for (const [rel, info] of Object.entries(manifest.sources ?? {})) {
      const file = path.join(root, rel);
      if (!fs.existsSync(file)) {
        add("E_HASH_MISMATCH", rel, "manifest source is missing");
        continue;
      }
      const bytes = fs.readFileSync(file);
      if (bytes.length !== info.bytes || sha256Hex(bytes) !== info.sha256) {
        add("E_HASH_MISMATCH", rel, "manifest source hash mismatch");
      }
    }
    for (const [rel, info] of Object.entries(manifest.outputs ?? {})) {
      const expected = artifacts.files.get(rel);
      if (!expected || info.sha256 !== sha256Hex(expected) || info.bytes !== Buffer.byteLength(expected)) {
        add("E_HASH_MISMATCH", PATHS.manifest, `manifest output entry for ${rel} is stale`);
      }
    }
  };

  /** I7 — no compile-time embedding of editable config or generated caches. */
  const checkI7 = () => {
    const embedded = /include_(?:str|bytes)!\s*\(\s*"[^"]*(?:config\/models\.toml|config\/providers\.toml|operator\.toml|config\/generated\/)/;
    for (const file of walkFiles(root, [".rs", ".mjs", ".js", ".ps1", ".sh", ".toml"])) {
      const rel = display(file);
      const text = fs.readFileSync(file, "utf8");
      if (embedded.test(text)) {
        add("E_EMBEDDED_CONFIG", rel, "editable model config is embedded with include_str!/include_bytes!");
      }
      if (path.basename(file) === "build.rs" && /config\/(?:models\.toml|providers\.toml|generated\/)/.test(text)) {
        add("E_EMBEDDED_CONFIG", rel, "build.rs must not generate or compile model config");
      }
    }
  };

  /** I8 — FK/cap/alias/schema integrity; operator caps never exceed canonical limits. */
  const checkI8 = () => {
    for (const model of models) {
      // The canonical catalog is the authority for provider identity: 27
      // canonical prefixes have no endpoint metadata, so `provider` must match
      // the canonical id prefix rather than requiring a providers.toml FK.
      const prefix = typeof model.canonical_id === "string" ? model.canonical_id.split("/")[0] : null;
      if (!PROVIDER_ID.test(model.provider ?? "") || model.provider !== prefix) {
        add(
          "E_CAP_OVER_CAP",
          PATHS.models,
          `${model.canonical_id}.provider must be its canonical prefix (${prefix})`,
        );
      }
      for (const capability of model.capabilities ?? []) {
        for (const [name, state] of Object.entries(capability)) {
          if (!CAPABILITY_STATE.has(state)) {
            add("E_CAP_OVER_CAP", PATHS.models, `${model.canonical_id}.${name} has invalid state ${state}`);
          }
        }
      }
    }
    const providerAliases = new Set(providers.flatMap((provider) => provider.aliases ?? []));
    const seenAliases = new Set();
    for (const [alias, target] of Object.entries(aliases)) {
      if (seenAliases.has(alias)) add("E_ALIAS_COLLISION", PATHS.models, `duplicate alias ${alias}`);
      seenAliases.add(alias);
      if (canonicalSet.has(alias) || providerSet.has(alias) || providerAliases.has(alias)) {
        add("E_ALIAS_COLLISION", PATHS.models, `alias ${alias} collides with a canonical id or provider id`);
      }
      if (!canonicalSet.has(target)) {
        add("E_ALIAS_COLLISION", PATHS.models, `alias ${alias} points at unknown canonical id ${target}`);
      }
    }
    for (const [name, profile] of Object.entries(profiles)) {
      for (const [localId, operatorModel] of Object.entries(profile?.models ?? {})) {
        // Operator selections may point at an alias as well as a canonical id;
        // this bridges the tracked local template after the canonical migration.
        const bridged = typeof aliases[operatorModel.canonical_id] === "string"
          ? aliases[operatorModel.canonical_id]
          : operatorModel.canonical_id;
        const canonical = modelById.get(bridged);
        if (!canonical) {
          add("E_CAP_OVER_CAP", PATHS.operator, `profile ${name}.${localId} points at unknown canonical id ${operatorModel.canonical_id}`);
          continue;
        }
        if (
          operatorModel.provider !== undefined &&
          !providerSet.has(operatorModel.provider) &&
          !providerAliases.has(operatorModel.provider)
        ) {
          add("E_CAP_OVER_CAP", PATHS.operator, `profile ${name}.${localId} references unknown provider ${operatorModel.provider}`);
        }
        if (
          typeof operatorModel.max_output_tokens_cap === "number" &&
          operatorModel.max_output_tokens_cap > canonical.max_output_tokens
        ) {
          add(
            "E_CAP_OVER_CAP",
            PATHS.operator,
            `profile ${name}.${localId} cap ${operatorModel.max_output_tokens_cap} exceeds canonical ${canonical.max_output_tokens}`,
          );
        }
        for (const forbidden of ["context_window", "max_output_tokens"]) {
          if (Object.prototype.hasOwnProperty.call(operatorModel, forbidden)) {
            add("E_CAP_OVER_CAP", PATHS.operator, `profile ${name}.${localId} must not define authoritative ${forbidden}`);
          }
        }
      }
    }
  };

  /** I9 — exact-id prices only; no family/contains rules; no prices in operator config. */
  const checkI9 = () => {
    const priceKey = /(^|_)(input|output|cache_read|cache_write)(_per_million)?$|(^|_)cost_per_million$|(^|_)pric(e|ing)$|(^|_)cost$/;
    for (const physical of raw.operator.split(/\r?\n/)) {
      const line = withoutComment(physical);
      const match = line.match(/^\s*([A-Za-z0-9_.-]+)\s*=/);
      if (match && match[1] !== "max_cost_usd" && priceKey.test(match[1])) {
        add("E_SUBSTRING_PRICING", PATHS.operator, `${match[1]} is a price; operator config may only select and cap`);
      }
    }
    const pricingText = read(PATHS.pricing) ?? "";
    if (/"(?:families|contains|fallback|free_markers)"\s*:/.test(pricingText)) {
      add("E_SUBSTRING_PRICING", PATHS.pricing, "generated pricing must be exact-id only (no families/contains rules)");
    }
    for (const rel of [PATHS.models, PATHS.providers]) {
      if (/\b(?:families|contains)\s*=/.test(read(rel) ?? "")) {
        add("E_SUBSTRING_PRICING", rel, "authorities must not contain family/contains price rules");
      }
    }
  };

  /** I10 — plugin-format ledger has no unexplained removals or failures. */
  const checkI10 = () => {
    const ledgerText = read(PATHS.ledger);
    if (ledgerText === null) {
      log(`  [SKIP] ${PATHS.ledger} - ledger not present in this tree`);
      return;
    }
    let ledger;
    try {
      ledger = JSON.parse(ledgerText.replace(/^\uFEFF/, ""));
    } catch (error) {
      add("E_PLUGIN_FORMAT", PATHS.ledger, `invalid JSON: ${error.message}`);
      return;
    }
    const removed = Array.isArray(ledger.removed) ? ledger.removed : [];
    const failures = Array.isArray(ledger.failures) ? ledger.failures : [];
    if (failures.length) add("E_PLUGIN_FORMAT", PATHS.ledger, `ledger records ${failures.length} failure(s)`);
    const migrations = read("docs/PLUGIN_MIGRATIONS.md") ?? "";
    for (const item of removed) {
      const value = typeof item === "string" ? item : item?.value ?? item?.id ?? JSON.stringify(item);
      if (!migrations.includes(value)) {
        add("E_PLUGIN_FORMAT", PATHS.ledger, `removed item ${value} has no docs/PLUGIN_MIGRATIONS.md entry`);
      }
    }
    if (ledger.summary && typeof ledger.summary === "object") {
      if (ledger.summary.removed_items !== removed.length) {
        add("E_PLUGIN_FORMAT", PATHS.ledger, "summary.removed_items does not match removed[]");
      }
      if (ledger.summary.failures !== failures.length) {
        add("E_PLUGIN_FORMAT", PATHS.ledger, "summary.failures does not match failures[]");
      }
      if (ledger.summary.snapshot_items !== ledger.summary.baseline_items) {
        add("E_PLUGIN_FORMAT", PATHS.ledger, "ledger dropped snapshot items without a documented baseline change");
      }
    }
  };

  let passed = 0;
  let failed = 0;
  for (const [id, description, check] of [
    ["I1", "unique canonical ids and exact generated price keys", checkI1],
    ["I2", "one base URL per provider and distinct protocol ids", checkI2],
    ["I3", "env NAME shape and shared-env declarations", checkI3],
    ["I4", "resolvable default/eval/judge models", checkI4],
    ["I5", "env-only secrets and blank .env templates", checkI5],
    ["I6", "manifest hashes and byte-identical regeneration", checkI6],
    ["I7", "no embedded editable config or build.rs catalogs", checkI7],
    ["I8", "FK/cap/alias integrity and operator caps", checkI8],
    ["I9", "exact-id pricing and no operator prices", checkI9],
    ["I10", "plugin-format ledger has no unexplained removals", checkI10],
  ]) {
    const before = issues.length;
    try {
      check();
    } catch (error) {
      add("E_SCHEMA", "", `${id} check failed unexpectedly: ${error.message}`);
    }
    const found = issues.slice(before);
    if (found.length) {
      failed++;
      log(`  [FAIL] ${id} ${description}: ${[...new Set(found.map((issue) => issue.code))].join(", ")}`);
    } else {
      passed++;
      log(`  [PASS] ${id} ${description}`);
    }
  }
  log(`Model-config gates: ${passed} passed, ${failed} failed, ${issues.length} issue(s)`);
  return { passed, failed, issues };
}

const invokedDirectly =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) {
  const positional = process.argv.slice(2).find((arg) => !arg.startsWith("--"));
  const root = positional ? path.resolve(positional) : SCRIPT_ROOT;
  const result = checkModelConfig(root);
  for (const issue of result.issues) console.error(`  [ERROR] ${issue.code} ${issue.file}: ${issue.message}`);
  process.exit(result.issues.length ? 1 : 0);
}
