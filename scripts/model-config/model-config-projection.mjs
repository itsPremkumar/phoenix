/**
 * Real-module form of the authority-file projection inlined as `PROJECT_SCRIPT`
 * in crates/hosts/phoenix-cli/src/commands/config/models.rs:304-457.
 *
 *   node scripts/model-config-projection.mjs <root> [generator.mjs] [light|full]
 *
 * Output is byte-identical to the old inline script: one JSON object written to
 * stdout with no trailing newline. No actual secret value is ever read or
 * emitted; only env NAMES are collected from the tracked templates.
 *
 * Shared helpers: `sha256Hex` comes from scripts/lib/digest.mjs; PATHS,
 * parseToml and computeArtifacts stay in scripts/generate-model-config.mjs
 * (the single TOML parser, owned by another agent) and are imported here.
 *
 * Cannot be shared: the two provenance line scans and `fileFact` are unique to
 * this projection, so they remain local. `scripts/qa-plugin-format.ps1` /
 * `qa-plugin-reachability.ps1` have their own shared library in
 * scripts/lib/qa-source-scan.ps1; wiring that into the gates is pending.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { PATHS, canonicalSourceBytes, parseToml, computeArtifacts, SCRIPT_ROOT } from "./generate-model-config.mjs";
import { sha256Hex } from "../lib/digest.mjs";

/**
 * Project the three authority files into the CLI's catalog shape.
 *
 * Accepts `project(root, generatorPath, "light" | "full")`,
 * `project(root, { generator, light })` or `project({ root, generator, light })`.
 * When no generator path is supplied the checked-in generator is used.
 */
export async function project(root, generatorOrOptions, mode) {
  let options;
  if (root && typeof root === "object") {
    options = root;
  } else if (typeof generatorOrOptions === "string") {
    options = { generator: generatorOrOptions, light: mode === "light" };
  } else {
    options = generatorOrOptions ?? {};
  }
  const authorityRoot = options.root ?? root ?? SCRIPT_ROOT;
  const light = options.light ?? (mode === "light");
  const generator = options.generator ?? null;
  // The Rust caller passes the generator path it discovered in ancestor dirs.
  // Preserve that import contract; default to the local checked-in generator.
  const api = generator
    ? await import(pathToFileURL(path.resolve(generator)).href)
    : { PATHS, parseToml, computeArtifacts };
  const sourcePaths = api.PATHS;
  const parse = api.parseToml;
  const artifactsFor = api.computeArtifacts;

  const full = (rel) => path.join(authorityRoot, rel);
  const read = (rel) => fs.readFileSync(full(rel), "utf8");
  const exists = (rel) => fs.existsSync(full(rel));

  const modelsText = read(sourcePaths.models);
  const providersText = read(sourcePaths.providers);
  const operatorText = exists(sourcePaths.operator) ? read(sourcePaths.operator) : "";
  // `list`/`show` only need the authorities; `status`/`doctor` also need the
  // generated-cache and manifest checks, which are the expensive part.
  const artifacts = light ? null : artifactsFor(authorityRoot);
  const models = light ? parse(modelsText, sourcePaths.models) : artifacts.documents.models;
  const providers = light ? parse(providersText, sourcePaths.providers) : artifacts.documents.providers;
  const operator = operatorText ? parse(operatorText, sourcePaths.operator) : {};

  const lines = (text) => text.split(/\r?\n/);
  // Single pass over the (large) authority file: a per-model scan would be O(n²).
  const modelLineNumbers = {};
  const aliasLineNumbers = {};
  const knownModels = new Set((models.models ?? [])
    .map((model) => model?.canonical_id).filter((id) => typeof id === "string"));
  const knownAliases = new Set(Object.keys(models.aliases ?? {}));
  let inAliases = false;
  for (const [index, physical] of lines(modelsText).entries()) {
    const line = physical.replace(/#.*$/, "").trim();
    if (/^\[aliases\]/.test(line)) { inAliases = true; continue; }
    if (line.startsWith("[")) { inAliases = false; continue; }
    if (inAliases) {
      const match = line.match(/^["']?([^"'\s=]+)["']?\s*=/);
      if (match && knownAliases.has(match[1]) && aliasLineNumbers[match[1]] === undefined) {
        aliasLineNumbers[match[1]] = index + 1;
      }
      continue;
    }
    const match = line.match(/^canonical_id\s*=\s*["']([^"']+)["']/);
    if (match && knownModels.has(match[1]) && modelLineNumbers[match[1]] === undefined) {
      modelLineNumbers[match[1]] = index + 1;
    }
  }
  const providerLines = {};
  let currentBlock = null;
  for (const [index, physical] of lines(providersText).entries()) {
    const line = physical.replace(/#.*$/, "").trim();
    if (line === "[[providers]]") { currentBlock = {}; continue; }
    if (line.startsWith("[")) { currentBlock = null; continue; }
    if (!currentBlock) continue;
    const match = line.match(/^([A-Za-z0-9_]+)\s*=\s*(.*)$/);
    if (!match) continue;
    currentBlock[match[1]] = index + 1;
    if (match[1] === "id") {
      const id = match[2].trim().replace(/^["']|["']$/g, "");
      if (id) providerLines[id] = currentBlock;
    }
  }

  const profiles = {};
  for (const [name, profile] of Object.entries(operator.profiles ?? {})) {
    if (!profile || typeof profile !== "object" || Array.isArray(profile)) continue;
    const localModels = {};
    for (const [localId, model] of Object.entries(profile.models ?? {})) {
      if (!model || typeof model !== "object") continue;
      localModels[localId] = {
        canonical_id: typeof model.canonical_id === "string" ? model.canonical_id : "",
        provider: typeof model.provider === "string" ? model.provider : null,
        max_output_tokens_cap: typeof model.max_output_tokens_cap === "number"
          ? model.max_output_tokens_cap : null,
      };
    }
    profiles[name] = {
      default_model: typeof profile.default_model === "string" ? profile.default_model : null,
      eval_model: typeof profile.eval_model === "string" ? profile.eval_model : null,
      judge_model: typeof profile.judge_model === "string" ? profile.judge_model : null,
      local_models: localModels,
    };
  }

  const envNames = [...new Set((providers.providers ?? [])
    .map((provider) => provider?.api_key_env)
    .filter((name) => typeof name === "string" && name))];
  // Tracked templates declare NAMES with blank values. Read names only; never
  // read or emit an actual .env value.
  const templateNames = new Set();
  for (const rel of [".env.example", "config/secrets.example.env"]) {
    if (!exists(rel)) continue;
    for (const physical of lines(read(rel))) {
      const line = physical.trim();
      if (!line || line.startsWith("#")) continue;
      const match = line.match(/^([A-Z][A-Z0-9_]*)\s*=/);
      if (match) templateNames.add(match[1]);
    }
  }

  const fileFact = (rel) => {
    if (!exists(rel)) return { path: rel, bytes: 0, sha256: "", exists: false };
    const bytes = fs.readFileSync(full(rel));
    const canonicalBytes = [sourcePaths.models, sourcePaths.providers].includes(rel)
      ? canonicalSourceBytes(bytes)
      : bytes;
    return { path: rel, bytes: canonicalBytes.length, sha256: sha256Hex(canonicalBytes), exists: true };
  };
  const sources = {};
  if (!light) {
    for (const rel of [sourcePaths.models, sourcePaths.providers, sourcePaths.operator,
                       sourcePaths.catalog, sourcePaths.pricing, sourcePaths.manifest]) {
      sources[rel] = fileFact(rel);
    }
  }

  const cacheDrift = [];
  if (!light) {
    for (const [rel, expected] of artifacts.files) {
      if (!exists(rel)) { cacheDrift.push(rel + ": missing"); continue; }
      if (read(rel) !== expected) {
        cacheDrift.push(rel + ": content differs from generated bytes");
      }
    }
  }
  const manifestDrift = [];
  if (!light && exists(sourcePaths.manifest)) {
    let manifest = null;
    try { manifest = JSON.parse(read(sourcePaths.manifest).replace(/^\uFEFF/, "")); }
    catch (error) { manifestDrift.push("invalid manifest JSON: " + error.message); }
    if (manifest) {
      for (const [rel, info] of Object.entries(manifest.sources ?? {})) {
        if (!exists(rel)) { manifestDrift.push(rel + ": source missing"); continue; }
        const bytes = canonicalSourceBytes(fs.readFileSync(full(rel)));
        if (bytes.length !== info.bytes || sha256Hex(bytes) !== info.sha256) {
          manifestDrift.push(rel + ": source hash mismatch");
        }
      }
    }
  }

  return {
    models: models.models ?? [],
    aliases: models.aliases ?? {},
    providers: providers.providers ?? [],
    profiles,
    default_profile: typeof operator.profile === "string" ? operator.profile : "default",
    defaults: {
      default_provider: typeof operator.defaults?.default_provider === "string"
        ? operator.defaults.default_provider : "",
      retry_base_delay_ms: typeof operator.defaults?.retry_base_delay_ms === "number"
        ? operator.defaults.retry_base_delay_ms : null,
      retry_max_delay_ms: typeof operator.defaults?.retry_max_delay_ms === "number"
        ? operator.defaults.retry_max_delay_ms : null,
    },
    env_names: envNames,
    template_env_names: [...templateNames].sort(),
    sources,
    cache_drift: cacheDrift,
    manifest_drift: manifestDrift,
    model_lines: modelLineNumbers,
    alias_lines: aliasLineNumbers,
    provider_lines: providerLines,
  };
}

const invokedDirectly =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) {
  const root = process.argv[2] ?? SCRIPT_ROOT;
  const generator = process.argv[3] ?? null;
  const mode = process.argv[4] ?? "full";
  const result = await project(root, generator, mode);
  process.stdout.write(JSON.stringify(result));
}
