//! `phoenix config models ...` — operator surface for the editable runtime
//! model configuration (architecture plan §11).
//!
//! There is exactly one TOML parser in this command: the checked-in generator
//! script `scripts/generate-model-config.mjs`. This module asks `node` for a
//! JSON projection of the three authority files (models, providers, operator)
//! and never parses TOML itself. `validate` and `build` keep delegating to the
//! same scripts, unchanged from Wave 1.
//!
//! Host-facing operations (`status`, `reload`) use a bounded, synchronous HTTP
//! request against the running host, carrying the CLI's resolved bearer
//! credential. When no host answers they say so plainly and fall back to local
//! file inspection; a host that answers is never silently downgraded to local
//! validation, and `reload` only claims "applied" after reading the effective
//! generation back and seeing it advance.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

// `Check` and `record` are inherited from the parent module
// (`commands::config`); the former copies were identical mirrors and
// importing them keeps the reporter style in exactly one place.
use super::{record, Check};

use anyhow::{Context, Result};
use phoenix_model_config::rules_generated::CODES;
use phoenix_model_config::schema::{ModelsConfig, OperatorConfig, PriceTier, ProvidersConfig};
use phoenix_model_config::validate::{validate_all, ConfigIssue};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::cli::{
    ConfigModelsArgs, ConfigModelsBuildArgs, ConfigModelsJsonArgs, ConfigModelsListArgs,
    ConfigModelsReloadArgs, ConfigModelsSubcommand, ConfigModelsTargetArgs,
    ConfigModelsValidateArgs,
};

const CHECK_SCRIPT: &str = "scripts/check-model-config.mjs";
const GENERATOR: &str = "scripts/generate-model-config.mjs";

/// SDK-bound namespace published by `phoenix.config.models`, plus the canonical
/// operator-facing alias documented in the architecture plan.
const HEALTH_ROUTES: [&str; 2] = [
    "/api/plugins/phoenix.config.models/v1/health",
    "/api/config/models",
];
const RELOAD_ROUTES: [&str; 2] = [
    "/api/plugins/phoenix.config.models/v1/reload",
    "/api/config/models/reload",
];
const MODELS_FILE: &str = "config/models.toml";
const PROVIDERS_FILE: &str = "config/providers.toml";
const OPERATOR_FILE: &str = "config/operator/models.example.toml";

/// Mirrors `commands::config::record` so output stays in the existing reporter
/// style without importing private helpers across modules.
pub fn run(args: ConfigModelsArgs) -> Result<i32> {
    match args.command {
        ConfigModelsSubcommand::List(args) => list(args),
        ConfigModelsSubcommand::Show(args) => show(args, "show"),
        ConfigModelsSubcommand::Explain(args) => show(args, "explain"),
        ConfigModelsSubcommand::Validate(args) => validate(args),
        ConfigModelsSubcommand::Status(args) => status(args),
        ConfigModelsSubcommand::Reload(args) => reload(args),
        ConfigModelsSubcommand::Build(args) => build(args),
        ConfigModelsSubcommand::Doctor(args) => doctor(args),
    }
}

/// Walk ancestor directories so the command works from any workspace member.
fn script_path(relative: &str) -> Option<PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    loop {
        let candidate = dir.join(relative);
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Root that owns the authority files. An explicit override wins; otherwise we
/// walk ancestors looking for `config/models.toml` (same shape as the generator
/// script's own root discovery).
fn authority_root() -> PathBuf {
    if let Ok(root) = std::env::var("PHOENIX_MODEL_CONFIG_ROOT") {
        if !root.trim().is_empty() {
            return PathBuf::from(root);
        }
    }
    if let Ok(dir) = std::env::var("PHOENIX_CONFIG_DIR") {
        let dir = PathBuf::from(dir);
        if dir.join("models.toml").is_file() {
            if let Some(parent) = dir.parent() {
                return parent.to_path_buf();
            }
        }
    }
    let mut dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        if dir.join(MODELS_FILE).is_file() {
            return dir;
        }
        if !dir.pop() {
            return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        }
    }
}

fn delegate(
    script_relative: &str,
    args: &[&str],
    counts: &mut (usize, usize, usize),
) -> Result<i32> {
    let Some(script) = script_path(script_relative) else {
        record(
            script_relative,
            Check::Fail("required script not found from the current directory".into()),
            counts,
        );
        eprintln!(
            "error: required script `{script_relative}` was not found; the mandatory check could not run"
        );
        return Ok(1);
    };
    let output = match std::process::Command::new("node")
        .arg(&script)
        .args(args)
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            record("node", Check::Fail(format!("unavailable: {error}")), counts);
            eprintln!("error: `node` is unavailable; the mandatory check could not run: {error}");
            return Ok(1);
        }
    };
    if !output.stdout.is_empty() {
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    let result = if output.status.success() {
        Check::Pass("script completed".into())
    } else {
        Check::Fail(format!("script exited with {}", output.status))
    };
    record(script_relative, result, counts);
    Ok(if output.status.success() { 0 } else { 1 })
}

/// Count a check without printing a human line. Used under `--json`, where the
/// counters still drive the exit code but only the JSON object may own stdout.
fn count_check(counts: &mut (usize, usize, usize), result: &Check) {
    match result {
        Check::Pass(_) => counts.0 += 1,
        Check::Fail(_) => counts.1 += 1,
        Check::Skip(_) => counts.2 += 1,
    }
}

/// Emit a check line only for human output. Under `--json` the counters advance
/// silently so `[PASS]`/`[FAIL]`/`[SKIP]` lines cannot surround the JSON object.
fn emit_check(label: &str, result: Check, json: bool, counts: &mut (usize, usize, usize)) {
    if json {
        count_check(counts, &result);
    } else {
        record(label, result, counts);
    }
}

fn validate(args: ConfigModelsValidateArgs) -> Result<i32> {
    // `--strict` and `--check-env` are hidden from `--help` and rejected here:
    // neither is wired into any validator, so accepting them would silently
    // claim a check that never ran. Never report [SKIP] for a requested check.
    if args.strict || args.check_env {
        let flags = [("--strict", args.strict), ("--check-env", args.check_env)]
            .into_iter()
            .filter(|(_, enabled)| *enabled)
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
            .join(", ");
        anyhow::bail!("unsupported flags: {flags} are not implemented; they are rejected instead of being silently skipped");
    }
    // `--json` switches to the pure Rust validator, which does honour --file.
    if args.json {
        return validate_with_rust(args.file.as_deref());
    }
    // The legacy generator path has no single-file mode: fail closed instead
    // of reporting a [SKIP] that looks like a completed check.
    if args.file.is_some() {
        anyhow::bail!("unsupported: --file is only supported with `--json`; the legacy validator always checks the discovered authority files");
    }
    println!("Phoenix model configuration validation");
    let mut counts = (0usize, 0usize, 0usize);
    let code = delegate(CHECK_SCRIPT, &[], &mut counts)?;
    println!(
        "Summary: {} passed, {} failed, {} skipped",
        counts.0, counts.1, counts.2
    );
    Ok(code)
}

fn build(args: ConfigModelsBuildArgs) -> Result<i32> {
    println!("Phoenix model configuration artifact build");
    let mut counts = (0usize, 0usize, 0usize);
    let check_args = ["--check"];
    let no_args: [&str; 0] = [];
    let script_args: &[&str] = if args.check { &check_args } else { &no_args };
    let code = delegate(GENERATOR, script_args, &mut counts)?;
    println!(
        "Summary: {} passed, {} failed, {} skipped",
        counts.0, counts.1, counts.2
    );
    Ok(code)
}

// ---------------------------------------------------------------------------
// One projection of the authority files (parsed by the generator script).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
struct Cost {
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
    tiers: Vec<PriceTier>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ModelFact {
    canonical_id: String,
    provider: String,
    upstream_name: String,
    display_name: String,
    context_window: u64,
    max_output_tokens: u64,
    enabled: bool,
    cost_per_million: Cost,
    /// The authority's single `[models.capabilities]` table for this model.
    capabilities: BTreeMap<String, String>,
    tags: Vec<String>,
    tiers: Vec<PriceTier>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ProviderFact {
    id: String,
    display_name: String,
    api: String,
    base_url: String,
    api_key_env: Option<String>,
    auth_type: Option<String>,
    aliases: Vec<String>,
    wire_protocol: Option<String>,
    models_url: Option<String>,
    timeout_ms: Option<u64>,
    enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct LocalModel {
    canonical_id: String,
    provider: Option<String>,
    max_output_tokens_cap: Option<u64>,
    context_window_cap: Option<u64>,
    tags: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct OperatorProfile {
    default_model: Option<String>,
    eval_model: Option<String>,
    judge_model: Option<String>,
    local_models: BTreeMap<String, LocalModel>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct OperatorDefaultsFact {
    default_provider: String,
    timeout_ms: Option<u64>,
    max_retries: Option<u32>,
    retry_base_delay_ms: Option<u64>,
    retry_max_delay_ms: Option<u64>,
    budget: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FileFact {
    path: String,
    bytes: u64,
    sha256: String,
    exists: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ProviderLines {
    base_url: Option<usize>,
    api_key_env: Option<usize>,
}

fn default_schema_version() -> u32 {
    1
}

/// Real `schema_version` of each authority, carried from the projection so the
/// validator can enforce it instead of seeing a hardcoded `1`.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
struct SchemaVersions {
    #[serde(default = "default_schema_version")]
    models: u32,
    #[serde(default = "default_schema_version")]
    providers: u32,
    #[serde(default = "default_schema_version")]
    operator: u32,
}

impl Default for SchemaVersions {
    fn default() -> Self {
        Self {
            models: 1,
            providers: 1,
            operator: 1,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Catalog {
    schema_versions: SchemaVersions,
    models: Vec<ModelFact>,
    aliases: BTreeMap<String, String>,
    providers: Vec<ProviderFact>,
    profiles: BTreeMap<String, OperatorProfile>,
    default_profile: String,
    defaults: OperatorDefaultsFact,
    env_names: Vec<String>,
    template_env_names: Vec<String>,
    sources: BTreeMap<String, FileFact>,
    cache_drift: Vec<String>,
    manifest_drift: Vec<String>,
    model_lines: BTreeMap<String, usize>,
    alias_lines: BTreeMap<String, usize>,
    provider_lines: BTreeMap<String, ProviderLines>,
}

/// The projection script. It imports the checked-in generator and uses its
/// `parseToml`; the only line scans here are for `file:line` provenance.
const PROJECT_SCRIPT: &str = r###"
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = process.argv[1];
const { PATHS, canonicalSourceBytes, parseToml, sha256Hex, computeArtifacts } =
  await import(pathToFileURL(process.argv[2]).href);
const full = (rel) => path.join(root, rel);
const read = (rel) => fs.readFileSync(full(rel), "utf8");
const exists = (rel) => fs.existsSync(full(rel));

// An explicit `--file` replaces the authority whose SHAPE it has, regardless
// of filename: `[[providers]]`, `[defaults]`/`[profiles.*]` (operator), or
// `[[models]]`/`[aliases]`. The remaining authorities come from discovery so
// cross-file checks keep their context. An unrecognised shape fails closed.
const override = process.argv[4] ? path.resolve(process.cwd(), process.argv[4]) : null;
const overrideText = override ? fs.readFileSync(override, "utf8") : null;
const candidate = overrideText ? parseToml(overrideText, "candidate") : null;
const candidateKind = !candidate ? null
  : Array.isArray(candidate.providers) ? "providers"
  : (candidate.defaults && typeof candidate.defaults === "object") ||
    (candidate.profiles && typeof candidate.profiles === "object") ? "operator"
  : Array.isArray(candidate.models) || candidate.aliases ? "models"
  : "unknown";
if (override && candidateKind === "unknown") {
  throw new Error("--file candidate has no models, providers or operator shape");
}
const modelsText = candidateKind === "models" ? overrideText : read(PATHS.models);
const providersText = candidateKind === "providers" ? overrideText : read(PATHS.providers);
const operatorText = candidateKind === "operator"
  ? overrideText : (exists(PATHS.operator) ? read(PATHS.operator) : "");
// `list`/`show` only need the authorities; `status`/`doctor` also need the
// generated-cache and manifest checks, which are the expensive part.
const light = process.argv[3] === "light";
const artifacts = light ? null : computeArtifacts(root);
const models = light ? parseToml(modelsText, PATHS.models) : artifacts.documents.models;
const providers = light ? parseToml(providersText, PATHS.providers) : artifacts.documents.providers;
const operator = operatorText ? parseToml(operatorText, PATHS.operator) : {};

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
      context_window_cap: typeof model.context_window_cap === "number"
        ? model.context_window_cap : null,
      tags: Array.isArray(model.tags)
        ? model.tags.filter((tag) => typeof tag === "string") : [],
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
  const rawBytes = fs.readFileSync(full(rel));
  const bytes = [PATHS.models, PATHS.providers].includes(rel)
    ? canonicalSourceBytes(rawBytes)
    : rawBytes;
  return { path: rel, bytes: bytes.length, sha256: sha256Hex(bytes), exists: true };
};
const sources = {};
if (!light) {
  for (const rel of [PATHS.models, PATHS.providers, PATHS.operator,
                     PATHS.catalog, PATHS.pricing, PATHS.manifest]) {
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
if (!light && exists(PATHS.manifest)) {
  let manifest = null;
  try { manifest = JSON.parse(read(PATHS.manifest).replace(/^\uFEFF/, "")); }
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

process.stdout.write(JSON.stringify({
  schema_versions: {
    models: typeof models.schema_version === "number" ? models.schema_version : 1,
    providers: typeof providers.schema_version === "number" ? providers.schema_version : 1,
    operator: typeof operator.schema_version === "number" ? operator.schema_version : 1,
  },
  models: models.models ?? [],
  aliases: models.aliases ?? {},
  providers: providers.providers ?? [],
  profiles,
  default_profile: typeof operator.profile === "string" ? operator.profile : "default",
  defaults: {
    default_provider: typeof operator.defaults?.default_provider === "string"
      ? operator.defaults.default_provider : "",
    timeout_ms: typeof operator.defaults?.timeout_ms === "number"
      ? operator.defaults.timeout_ms : null,
    max_retries: typeof operator.defaults?.max_retries === "number"
      ? operator.defaults.max_retries : null,
    retry_base_delay_ms: typeof operator.defaults?.retry_base_delay_ms === "number"
      ? operator.defaults.retry_base_delay_ms : null,
    retry_max_delay_ms: typeof operator.defaults?.retry_max_delay_ms === "number"
      ? operator.defaults.retry_max_delay_ms : null,
    budget: operator.defaults?.budget && typeof operator.defaults.budget === "object"
      ? operator.defaults.budget : null,
  },
  env_names: envNames,
  template_env_names: [...templateNames].sort(),
  sources,
  cache_drift: cacheDrift,
  manifest_drift: manifestDrift,
  model_lines: modelLineNumbers,
  alias_lines: aliasLineNumbers,
  provider_lines: providerLines,
}));
"###;

/// `light` skips generated-artifact hashing for read-only commands.
fn load_catalog(light: bool) -> Result<Catalog> {
    load_catalog_with_file(light, None)
}

/// Same projection as `load_catalog`, with an optional explicit authority file
/// supplied by `--file`. No second TOML parser and no new config file reads.
fn load_catalog_with_file(light: bool, file: Option<&Path>) -> Result<Catalog> {
    let generator = script_path(GENERATOR).context(
        "scripts/generate-model-config.mjs was not found; run this command from the repository",
    )?;
    let mode = if light { "light" } else { "full" };
    let mut command = std::process::Command::new("node");
    command
        .arg("--input-type=module")
        .arg("-e")
        .arg(PROJECT_SCRIPT)
        .arg(authority_root())
        .arg(&generator)
        .arg(mode);
    if let Some(file) = file {
        command.arg(file);
    }
    let output = command
        .output()
        .context("node is unavailable; the model configuration projection requires node")?;
    if !output.status.success() {
        anyhow::bail!(
            "model config projection failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    serde_json::from_slice(&output.stdout).context("invalid model config projection from node")
}

// ---------------------------------------------------------------------------
// `validate --json`: the same authority projection, interpreted by the pure
// Rust validator. No second TOML parser is introduced here.
// ---------------------------------------------------------------------------

/// Re-type the existing authority projection into the typed contracts so the
/// shared `validate_all` can run without re-reading or re-parsing any file.
fn authority_configs(catalog: &Catalog) -> Result<(ModelsConfig, ProvidersConfig, OperatorConfig)> {
    let model_rows: Vec<Value> = catalog
        .models
        .iter()
        .map(|model| {
            let capabilities = model
                .capabilities
                .iter()
                .map(|(key, state)| (key.clone(), Value::String(state.clone())))
                .collect::<Map<_, _>>();
            json!({
                "canonical_id": model.canonical_id,
                "provider": model.provider,
                "upstream_name": model.upstream_name,
                "display_name": model.display_name,
                "context_window": model.context_window,
                "max_output_tokens": model.max_output_tokens,
                "cost_per_million": model.cost_per_million,
                "capabilities": Value::Object(capabilities),
                "tags": model.tags,
                "tiers": model.tiers,
                "enabled": model.enabled,
            })
        })
        .collect();
    let models: ModelsConfig = serde_json::from_value(json!({
        "schema_version": catalog.schema_versions.models,
        "models": model_rows,
        "aliases": &catalog.aliases,
    }))
    .context("models authority does not fit the typed model schema")?;

    let provider_rows: Vec<Value> = catalog
        .providers
        .iter()
        .map(|provider| {
            let mut row = json!({
                "id": provider.id,
                "display_name": provider.display_name,
                "api": provider.api,
                "base_url": provider.base_url,
                "api_key_env": provider.api_key_env,
                "aliases": provider.aliases,
            });
            if let Some(protocol) = provider.wire_protocol.as_deref() {
                row["wire_protocol"] = json!(protocol);
            }
            if let Some(auth) = provider.auth_type.as_deref() {
                row["auth_type"] = json!(auth);
            }
            if let Some(url) = provider.models_url.as_deref() {
                row["models_url"] = json!(url);
            }
            if let Some(timeout) = provider.timeout_ms {
                row["timeout_ms"] = json!(timeout);
            }
            if let Some(enabled) = provider.enabled {
                row["enabled"] = json!(enabled);
            }
            row
        })
        .collect();
    let providers: ProvidersConfig = serde_json::from_value(json!({
        "schema_version": catalog.schema_versions.providers,
        "providers": provider_rows,
    }))
    .context("providers authority does not fit the typed provider schema")?;

    let profiles: Map<String, Value> = catalog
        .profiles
        .iter()
        .map(|(name, profile)| {
            let models: Map<String, Value> = profile
                .local_models
                .iter()
                .map(|(local_id, cap)| {
                    let mut row = json!({ "canonical_id": cap.canonical_id });
                    if let Some(provider) = cap.provider.as_deref() {
                        row["provider"] = json!(provider);
                    }
                    if let Some(limit) = cap.max_output_tokens_cap {
                        row["max_output_tokens_cap"] = json!(limit);
                    }
                    if let Some(limit) = cap.context_window_cap {
                        row["context_window_cap"] = json!(limit);
                    }
                    row["tags"] = json!(cap.tags);
                    (local_id.clone(), row)
                })
                .collect();
            let mut row = json!({
                "default_model": profile.default_model.clone().unwrap_or_default(),
                "models": Value::Object(models),
            });
            if let Some(eval) = profile.eval_model.as_deref() {
                row["eval_model"] = json!(eval);
            }
            if let Some(judge) = profile.judge_model.as_deref() {
                row["judge_model"] = json!(judge);
            }
            (name.clone(), row)
        })
        .collect();
    let mut defaults = json!({
        "default_provider": catalog.defaults.default_provider,
        "retry_base_delay_ms": catalog.defaults.retry_base_delay_ms,
        "retry_max_delay_ms": catalog.defaults.retry_max_delay_ms,
    });
    if let Some(timeout) = catalog.defaults.timeout_ms {
        defaults["timeout_ms"] = json!(timeout);
    }
    if let Some(retries) = catalog.defaults.max_retries {
        defaults["max_retries"] = json!(retries);
    }
    if let Some(budget) = catalog.defaults.budget.as_ref() {
        defaults["budget"] = budget.clone();
    }
    let operator: OperatorConfig = serde_json::from_value(json!({
        "schema_version": catalog.schema_versions.operator,
        "profile": catalog.default_profile,
        "defaults": defaults,
        "profiles": Value::Object(profiles),
    }))
    .context("operator authority does not fit the typed operator schema")?;

    Ok((models, providers, operator))
}

/// Best-effort source line for an issue, using the provenance already collected
/// by the projection script. Zero means "no line was recorded".
fn issue_line(issue: &ConfigIssue, catalog: &Catalog, models: &ModelsConfig) -> usize {
    let path = issue.path.as_str();
    if let Some(text) = path.strip_prefix("models[") {
        let index = text
            .split(']')
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let id = models
            .models
            .get(index)
            .map(|model| model.canonical_id.as_str())
            .unwrap_or("");
        return catalog.model_lines.get(id).copied().unwrap_or(0);
    }
    if let Some(alias) = path.strip_prefix("aliases.") {
        let name = alias.split('.').next().unwrap_or(alias);
        return catalog.alias_lines.get(name).copied().unwrap_or(0);
    }
    if let Some(text) = path.strip_prefix("providers[") {
        let index = text
            .split(']')
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let provider = catalog.providers.get(index);
        let line = if path.ends_with(".base_url") {
            provider
                .and_then(|item| catalog.provider_lines.get(&item.id))
                .and_then(|lines| lines.base_url)
        } else if path.ends_with(".api_key_env") {
            provider
                .and_then(|item| catalog.provider_lines.get(&item.id))
                .and_then(|lines| lines.api_key_env)
        } else {
            None
        };
        return line.unwrap_or(0);
    }
    if let Some(rest) = path.strip_prefix("providers.") {
        let id = rest.split('.').next().unwrap_or(rest);
        return catalog
            .provider_lines
            .get(id)
            .and_then(|lines| lines.base_url)
            .unwrap_or(0);
    }
    if path.starts_with("profiles.") || path.starts_with("defaults") || path == "profile" {
        // Operator provenance is not part of the authority projection.
        return 0;
    }
    if path == "schema_version" {
        return 1;
    }
    0
}

fn validation_json(issues: &[ConfigIssue], catalog: &Catalog, models: &ModelsConfig) -> String {
    let rows: Vec<Value> = issues
        .iter()
        .map(|issue| {
            let severity = CODES
                .iter()
                .find(|rule| rule.code == issue.code)
                .map(|rule| rule.severity)
                .unwrap_or("error");
            json!({
                "code": issue.code,
                "severity": severity,
                "message": issue.message,
                "path": issue.path,
                "line": issue_line(issue, catalog, models),
            })
        })
        .collect();
    serde_json::to_string_pretty(&Value::Array(rows)).unwrap_or_else(|_| "[]".into())
}

/// `validate --json`: parse via the existing projection, validate with the
/// shared pure crate, and emit one machine-readable row per issue.
fn validate_with_rust(file: Option<&Path>) -> Result<i32> {
    let catalog = load_catalog_with_file(true, file)?;
    let (models, providers, operator) = authority_configs(&catalog)?;
    let issues = validate_all(&models, &providers, &operator);
    println!("{}", validation_json(&issues, &catalog, &models));
    Ok(if issues.is_empty() { 0 } else { 1 })
}

// ---------------------------------------------------------------------------
// Pure rendering helpers (also exercised by the fixture tests below).
// ---------------------------------------------------------------------------

fn money(value: f64) -> String {
    let rendered = format!("{value:.4}");
    let trimmed = rendered.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn aliases_for(catalog: &Catalog, canonical_id: &str) -> String {
    let names: Vec<&str> = catalog
        .aliases
        .iter()
        .filter(|(_, target)| target.as_str() == canonical_id)
        .map(|(alias, _)| alias.as_str())
        .collect();
    if names.is_empty() {
        "-".to_string()
    } else {
        names.join(", ")
    }
}

fn provider_for<'a>(catalog: &'a Catalog, id_or_alias: &str) -> Option<&'a ProviderFact> {
    let id = catalog
        .providers
        .iter()
        .find(|provider| provider.aliases.iter().any(|alias| alias == id_or_alias))
        .map(|provider| provider.id.as_str())
        .unwrap_or(id_or_alias);
    catalog.providers.iter().find(|provider| provider.id == id)
}

fn source_line(label: &str, lines: &BTreeMap<String, usize>, key: &str) -> String {
    match lines.get(key) {
        Some(line) => format!("{label}:{line}"),
        None => format!("{label}:-"),
    }
}

/// Canonical ids referenced by a named profile, so `--profile` is a real
/// filter rather than a header label. `None` means the name is not a configured
/// profile; callers then leave the catalog unfiltered (and say so in the
/// output) instead of silently showing rows the profile never selected.
fn profile_canonical_ids(catalog: &Catalog, profile: &str) -> Option<BTreeSet<String>> {
    let profile = catalog.profiles.get(profile)?;
    let mut ids: BTreeSet<String> = profile
        .local_models
        .values()
        .map(|model| model.canonical_id.clone())
        .collect();
    for target in [
        &profile.default_model,
        &profile.eval_model,
        &profile.judge_model,
    ]
    .into_iter()
    .flatten()
    {
        let canonical = catalog.aliases.get(target.as_str()).unwrap_or(target);
        if catalog
            .models
            .iter()
            .any(|model| &model.canonical_id == canonical)
        {
            ids.insert(canonical.clone());
        }
    }
    Some(ids)
}

fn list_rows(
    catalog: &Catalog,
    include_source: bool,
    allowed: Option<&BTreeSet<String>>,
) -> Vec<Value> {
    catalog
        .models
        .iter()
        .filter(|model| allowed.map_or(true, |ids| ids.contains(&model.canonical_id)))
        .map(|model| {
            let aliases = aliases_for(catalog, &model.canonical_id);
            let mut row = json!({
                "canonical_id": model.canonical_id,
                "aliases": aliases,
                "provider": model.provider,
                "price_per_million": {
                    "input": model.cost_per_million.input,
                    "output": model.cost_per_million.output,
                    "cache_read": model.cost_per_million.cache_read,
                    "cache_write": model.cost_per_million.cache_write,
                },
                "context_window": model.context_window,
                "max_output_tokens": model.max_output_tokens,
                "enabled": model.enabled,
            });
            if include_source {
                row["source"] = json!(source_line(
                    MODELS_FILE,
                    &catalog.model_lines,
                    &model.canonical_id
                ));
                row["alias_sources"] = json!(catalog
                    .aliases
                    .iter()
                    .filter(|(_, target)| target.as_str() == model.canonical_id.as_str())
                    .map(|(alias, _)| json!({
                        "alias": alias,
                        "source": source_line(MODELS_FILE, &catalog.alias_lines, alias),
                    }))
                    .collect::<Vec<_>>());
            }
            row
        })
        .collect()
}

fn list_text(catalog: &Catalog, profile: &str, json: bool, include_source: bool) -> String {
    let allowed = profile_canonical_ids(catalog, profile);
    let models: Vec<&ModelFact> = catalog
        .models
        .iter()
        .filter(|model| {
            allowed
                .as_ref()
                .map_or(true, |ids| ids.contains(&model.canonical_id))
        })
        .collect();
    let alias_count = catalog
        .aliases
        .iter()
        .filter(|(_, target)| {
            models
                .iter()
                .any(|model| model.canonical_id.as_str() == target.as_str())
        })
        .count();
    if json {
        return serde_json::to_string_pretty(&json!({
            "profile": profile,
            "profile_found": allowed.is_some(),
            "models": list_rows(catalog, include_source, allowed.as_ref()),
            "alias_count": alias_count,
        }))
        .unwrap_or_else(|_| "{}".to_string());
    }
    let mut out = format!("Phoenix model configuration (profile: {profile})\n");
    if allowed.is_none() {
        out.push_str("  [INFO] profile not found in the catalog; showing all models\n");
    }
    let id_width = models
        .iter()
        .map(|model| model.canonical_id.len())
        .max()
        .unwrap_or(15)
        .max(15);
    let alias_width = models
        .iter()
        .map(|model| aliases_for(catalog, &model.canonical_id).len())
        .max()
        .unwrap_or(7)
        .max(7);
    let provider_width = catalog
        .providers
        .iter()
        .map(|provider| provider.id.len())
        .max()
        .unwrap_or(8)
        .max(8);
    out.push_str(&format!(
        "  {:<id_width$}  {:<alias_width$}  {:<provider_width$}  {:<14}  {:<18}",
        "canonical id",
        "aliases",
        "provider",
        "in/out $/M",
        "ctx/max",
        id_width = id_width,
        alias_width = alias_width,
        provider_width = provider_width,
    ));
    if include_source {
        out.push_str("  source");
    }
    out.push('\n');
    for model in &models {
        let cost = format!(
            "{}/{}",
            money(model.cost_per_million.input),
            money(model.cost_per_million.output)
        );
        out.push_str(&format!(
            "  {:<id_width$}  {:<alias_width$}  {:<provider_width$}  {:<14}  {:<18}",
            model.canonical_id,
            aliases_for(catalog, &model.canonical_id),
            model.provider,
            cost,
            format!("{}/{}", model.context_window, model.max_output_tokens),
            id_width = id_width,
            alias_width = alias_width,
            provider_width = provider_width,
        ));
        if include_source {
            out.push_str(&format!(
                "  {}",
                source_line(MODELS_FILE, &catalog.model_lines, &model.canonical_id)
            ));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "Summary: {} model(s), {} alias(es)\n",
        models.len(),
        alias_count
    ));
    out
}

fn resolve_target<'a>(
    catalog: &'a Catalog,
    target: &str,
) -> Option<(&'a ModelFact, Option<&'a ProviderFact>, Option<&'a String>)> {
    // A canonical id always wins over an alias of the same spelling.
    let model = catalog
        .models
        .iter()
        .find(|model| model.canonical_id == target)
        .or_else(|| {
            catalog
                .aliases
                .get(target)
                .and_then(|canonical| catalog.models.iter().find(|m| &m.canonical_id == canonical))
        })?;
    let alias = catalog
        .aliases
        .iter()
        .find(|(_, canonical)| canonical.as_str() == model.canonical_id.as_str())
        .map(|(name, _)| name);
    Some((model, provider_for(catalog, &model.provider), alias))
}

fn show_text(catalog: &Catalog, target: &str, explain: bool, json: bool) -> Result<String> {
    let (model, provider, alias) = resolve_target(catalog, target)
        .with_context(|| format!("`{target}` does not resolve to a configured model or alias"))?;
    let base_url = provider.map(|provider| provider.base_url.clone());
    let api_key_env = provider.and_then(|provider| provider.api_key_env.clone());
    let model_source = source_line(MODELS_FILE, &catalog.model_lines, &model.canonical_id);
    let alias_source = alias.map(|alias| source_line(MODELS_FILE, &catalog.alias_lines, alias));
    let provider_source = provider.and_then(|provider| catalog.provider_lines.get(&provider.id));
    let provider_line = provider_source.and_then(|lines| lines.base_url);
    let env_line = provider_source.and_then(|lines| lines.api_key_env);
    let provider_source_text = provider
        .map(|_| match provider_line {
            Some(line) => format!("{PROVIDERS_FILE}:{line}"),
            None => PROVIDERS_FILE.to_string(),
        })
        .unwrap_or_default();
    let env_source_text = match env_line {
        Some(line) => format!("{PROVIDERS_FILE}:{line}"),
        None => PROVIDERS_FILE.to_string(),
    };

    if json {
        return Ok(serde_json::to_string_pretty(&json!({
            "target": target,
            "canonical_id": model.canonical_id,
            "aliases": aliases_for(catalog, &model.canonical_id),
            "provider": model.provider,
            "base_url": base_url,
            "api_key_env": api_key_env,
            "price_per_million": model.cost_per_million,
            "context_window": model.context_window,
            "max_output_tokens": model.max_output_tokens,
            "source": {
                "model": model_source,
                "alias": alias_source,
                "provider": provider_source_text,
                "api_key_env": env_source_text,
            },
        }))
        .unwrap_or_else(|_| "{}".to_string()));
    }

    let mut out = format!(
        "Phoenix model config: {}\n",
        if explain { "explain" } else { "show" }
    );
    out.push_str(&format!("Resolution trace for \"{target}\":\n"));
    if let Some(alias) = alias {
        out.push_str(&format!(
            "  1. input \"{target}\" -> alias in {}\n",
            alias_source.unwrap_or_else(|| MODELS_FILE.to_string())
        ));
        out.push_str(&format!(
            "  2. alias \"{alias}\" -> canonical id \"{}\"\n",
            model.canonical_id
        ));
        out.push_str(&format!(
            "  3. model \"{}\" -> provider \"{}\" ({})\n",
            model.canonical_id, model.provider, model_source
        ));
    } else {
        out.push_str(&format!(
            "  1. input \"{target}\" -> canonical id \"{}\" ({})\n",
            model.canonical_id, model_source
        ));
        out.push_str(&format!(
            "  2. model \"{}\" -> provider \"{}\"\n",
            model.canonical_id, model.provider
        ));
    }
    match provider {
        Some(provider) => {
            out.push_str(&format!(
                "  {}. provider \"{}\" -> base_url \"{}\" ({})\n",
                if alias.is_some() { 4 } else { 3 },
                provider.id,
                provider.base_url,
                provider_source_text
            ));
            match &provider.api_key_env {
                Some(name) => out.push_str(&format!(
                    "  {}. provider \"{}\" -> api_key_env \"{}\" ({}) — NAME only, value never read\n",
                    if alias.is_some() { 5 } else { 4 },
                    provider.id,
                    name,
                    env_source_text
                )),
                None => out.push_str(&format!(
                    "  {}. provider \"{}\" -> keyless (no api_key_env)\n",
                    if alias.is_some() { 5 } else { 4 },
                    provider.id
                )),
            }
        }
        None => out.push_str(&format!(
            "  {}. provider \"{}\" is not declared in {}\n",
            if alias.is_some() { 4 } else { 3 },
            model.provider,
            PROVIDERS_FILE
        )),
    }
    out.push_str(&format!(
        "  resolved: {} ({} in / {} out $/M; ctx {} / max {})\n",
        model.canonical_id,
        money(model.cost_per_million.input),
        money(model.cost_per_million.output),
        model.context_window,
        model.max_output_tokens
    ));
    if explain {
        out.push_str(&format!(
            "  aliases: {}\n  upstream_name: {}\n  display_name: {}\n",
            aliases_for(catalog, &model.canonical_id),
            model.upstream_name,
            model.display_name
        ));
        if let Some(profile) = catalog.profiles.get(&catalog.default_profile) {
            out.push_str(&format!(
                "  default profile \"{}\": default_model={}, eval_model={}, judge_model={}\n",
                catalog.default_profile,
                profile.default_model.as_deref().unwrap_or("-"),
                profile.eval_model.as_deref().unwrap_or("-"),
                profile.judge_model.as_deref().unwrap_or("-"),
            ));
        }
    }
    Ok(out)
}

fn list(args: ConfigModelsListArgs) -> Result<i32> {
    let profile = args
        .profile
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("default")
        .to_string();
    let catalog = load_catalog(true)?;
    print!("{}", list_text(&catalog, &profile, args.json, args.source));
    Ok(0)
}

fn show(args: ConfigModelsTargetArgs, operation: &str) -> Result<i32> {
    let catalog = load_catalog(true)?;
    let explain = operation == "explain";
    match show_text(&catalog, &args.target, explain, args.json) {
        Ok(rendered) => {
            print!("{rendered}");
            Ok(0)
        }
        Err(error) => {
            eprintln!("error: {error:#}");
            Ok(1)
        }
    }
}

// ---------------------------------------------------------------------------
// Bounded synchronous HTTP: the CLI is called from an async command worker, so
// it cannot start (or block inside) a tokio runtime here.
// ---------------------------------------------------------------------------

fn decode_chunked(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let Some(end) = rest.windows(2).position(|pair| pair == b"\r\n") else {
            break;
        };
        let size_text = String::from_utf8_lossy(&rest[..end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("0").trim(), 16)
            .unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = end + 2;
        if rest.len() < start + size + 2 {
            break;
        }
        out.extend_from_slice(&rest[start..start + size]);
        rest = &rest[start + size + 2..];
    }
    out
}

/// Authority (`host:port`) of the local Phoenix API, read from the same
/// endpoint configuration the service uses.
fn host_authority() -> String {
    let host = phoenix_config::ports::host();
    let host = if host == "0.0.0.0" || host == "::" {
        "127.0.0.1"
    } else {
        host
    };
    format!("{host}:{}", phoenix_config::ports::phoenix_port())
}

/// A bearer token is written into a raw HTTP header, so control characters
/// (which could inject another header) disqualify it.
fn header_safe(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|ch| ch.is_ascii_graphic() || ch == ' ')
}

fn http_json_with(
    authority: &str,
    credential: Option<&str>,
    method: &str,
    route: &str,
    body: &str,
    timeout: Duration,
) -> Option<(u16, Value)> {
    let address = authority.parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&address, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let authorization = credential
        .filter(|token| header_safe(token))
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "{method} {route} HTTP/1.1\r\nHost: {authority}\r\n{authorization}Connection: close\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).ok()?;
    stream.flush().ok()?;
    let mut raw = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buffer[..n]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                break;
            }
            Err(_) => return None,
        }
    }
    let split = raw.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())?;
    let mut payload = &raw[split + 4..];
    if head.lines().skip(1).any(|line| {
        line.to_ascii_lowercase()
            .contains("transfer-encoding: chunked")
    }) {
        let decoded = decode_chunked(payload);
        // Keep the decoded bytes alive for the borrow below.
        return Some((
            status,
            serde_json::from_slice(&decoded).unwrap_or(Value::Null),
        ));
    }
    if let Some(start) = payload
        .iter()
        .position(|byte| *byte != b' ' && *byte != b'\r' && *byte != b'\n')
    {
        payload = &payload[start..];
    }
    // A non-JSON error page still proves the host answered: keep the status and
    // report a null body instead of pretending no host was reached.
    let value = serde_json::from_slice(payload).unwrap_or(Value::Null);
    Some((status, value))
}

/// Look for a scalar field by any of its known names, including one level of
/// nesting (hosts may wrap the report in a `model_config` object).
fn field_text(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(text) = value.get(*key).and_then(Value::as_str) {
            return Some(text.to_string());
        }
    }
    for nested in value.as_object()?.values() {
        if nested.is_object() {
            if let Some(text) = field_text(nested, keys) {
                return Some(text);
            }
        }
    }
    None
}

fn field_u64(value: &Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(number) = value.get(*key).and_then(Value::as_u64) {
            return Some(number);
        }
    }
    for nested in value.as_object()?.values() {
        if nested.is_object() {
            if let Some(number) = field_u64(nested, keys) {
                return Some(number);
            }
        }
    }
    None
}

fn field_bool(value: &Value, keys: &[&str]) -> Option<bool> {
    for key in keys {
        if let Some(flag) = value.get(*key).and_then(Value::as_bool) {
            return Some(flag);
        }
    }
    for nested in value.as_object()?.values() {
        if nested.is_object() {
            if let Some(flag) = field_bool(nested, keys) {
                return Some(flag);
            }
        }
    }
    None
}

fn host_report_at(authority: &str, credential: Option<&str>) -> Option<(String, Value)> {
    for route in HEALTH_ROUTES {
        if let Some((status, value)) = http_json_with(
            authority,
            credential,
            "GET",
            route,
            "",
            Duration::from_millis(900),
        ) {
            if (200..300).contains(&status) && value.is_object() {
                return Some((route.to_string(), value));
            }
        }
    }
    None
}

fn status_label(status: &str) -> String {
    match status.to_ascii_lowercase().as_str() {
        "applied" | "ok" | "healthy" => "Applied".to_string(),
        "rejected" | "error" => "Rejected".to_string(),
        "degraded" => "Degraded (last-good still applied)".to_string(),
        "no_config" | "noconfig" => "NoConfig".to_string(),
        other => other.to_string(),
    }
}

fn status(args: ConfigModelsJsonArgs) -> Result<i32> {
    let base = phoenix_config::ports::phoenix_base_url();
    let credential = crate::login::api_credential();
    match host_report_at(&host_authority(), credential.as_deref()) {
        Some((route, report)) => {
            let status = field_text(&report, &["status", "state", "health", "load_status"])
                .unwrap_or_else(|| "unknown".to_string());
            let generation = field_u64(&report, &["generation", "config_generation"]);
            let sha = field_text(
                &report,
                &["sha256", "hash", "source_sha256", "config_sha256"],
            );
            let last_good = field_u64(&report, &["last_good_generation", "last_good"]);
            let last_error = field_text(&report, &["last_error", "error", "last_rejection"]);
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "live": true,
                        "base_url": base,
                        "route": route,
                        "status": status_label(&status),
                        "generation": generation,
                        "sha256": sha,
                        "last_good_generation": last_good,
                        "last_error": last_error,
                    }))
                    .unwrap_or_else(|_| "{}".to_string())
                );
            } else {
                println!("Phoenix model config: status");
                println!("  live host: {base} ({route})");
                println!("  status: {}", status_label(&status));
                println!(
                    "  generation: {}",
                    generation.map_or_else(|| "n/a".to_string(), |g| g.to_string())
                );
                println!("  sha256: {}", sha.unwrap_or_else(|| "n/a".to_string()));
                println!(
                    "  last good generation: {}",
                    last_good.map_or_else(|| "n/a".to_string(), |g| g.to_string())
                );
                println!(
                    "  last error: {}",
                    last_error.unwrap_or_else(|| "none".to_string())
                );
            }
            Ok(if status.eq_ignore_ascii_case("rejected") {
                1
            } else {
                0
            })
        }
        None => {
            // Under `--json` the machine-readable object must be the only thing
            // on stdout: no banner, no [PASS] lines, no human Summary. The
            // checks still run so their counts keep driving the exit code.
            if !args.json {
                println!("Phoenix model config: status");
                println!("  [INFO] no running host at {base}; local files only (no service is claimed live)");
            }
            let catalog = load_catalog(false).ok();
            let mut counts = (0usize, 0usize, 0usize);
            if let Some(catalog) = catalog.as_ref() {
                for rel in [MODELS_FILE, PROVIDERS_FILE, OPERATOR_FILE] {
                    let result = match catalog.sources.get(rel) {
                        Some(file) if file.exists => {
                            Check::Pass(format!("{} bytes, sha256 {}", file.bytes, file.sha256))
                        }
                        _ => Check::Fail("file not found".into()),
                    };
                    emit_check(rel, result, args.json, &mut counts);
                }
                if catalog.cache_drift.is_empty() && catalog.manifest_drift.is_empty() {
                    emit_check(
                        "generated cache",
                        Check::Pass("fresh".into()),
                        args.json,
                        &mut counts,
                    );
                } else {
                    for drift in catalog
                        .cache_drift
                        .iter()
                        .chain(catalog.manifest_drift.iter())
                    {
                        emit_check(
                            "generated cache",
                            Check::Fail(drift.clone()),
                            args.json,
                            &mut counts,
                        );
                    }
                }
                emit_check(
                    "live generation",
                    Check::Skip("requires a running host".into()),
                    args.json,
                    &mut counts,
                );
            } else {
                emit_check(
                    "authority files",
                    Check::Skip("could not project local files (node unavailable)".into()),
                    args.json,
                    &mut counts,
                );
            }
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "live": false,
                        "base_url": base,
                        "note": "no host; validated locally only",
                    }))
                    .unwrap_or_else(|_| "{}".to_string())
                );
            } else {
                println!(
                    "Summary: {} passed, {} failed, {} skipped (local files only)",
                    counts.0, counts.1, counts.2
                );
            }
            Ok(if counts.1 == 0 { 0 } else { 1 })
        }
    }
}

/// The generation the host currently serves, read from the model-config read
/// routes. The plugin health route and the canonical `/api/config/models`
/// alias report the same handle generation, so either answer is accepted.
fn host_generation(authority: &str, credential: Option<&str>) -> Option<u64> {
    for route in HEALTH_ROUTES {
        if let Some((status, value)) = http_json_with(
            authority,
            credential,
            "GET",
            route,
            "",
            Duration::from_millis(900),
        ) {
            if (200..300).contains(&status) {
                if let Some(generation) = field_u64(&value, &["generation", "config_generation"]) {
                    return Some(generation);
                }
            }
        }
    }
    None
}

/// What a reload attempt actually achieved, in operator terms. A transport
/// 200 alone is never `AppliedLive`: the effective generation must be read
/// back and compared with the pre-reload generation.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ReloadOutcome {
    /// The generation read back from the host advanced past the pre-reload one.
    AppliedLive { previous: u64, generation: u64 },
    /// The host accepted the request but the effective generation did not
    /// advance (or could not be read back), so "applied" is not claimed.
    AcceptedNotApplied { status: u16, detail: String },
    /// The host refused the candidate; the issues say why. A `pending`
    /// response belongs here: the last-good snapshot keeps serving.
    Rejected { status: u16, issues: Vec<String> },
    /// The candidate was not installed and no last-good snapshot exists, so a
    /// restart after fixing the authority is the reliable recovery.
    RestartRequired { status: u16, issues: Vec<String> },
    /// The host refused the caller itself (authentication or permission), so
    /// no reload was attempted.
    Denied { status: u16, detail: String },
    /// The host serves the read route but no reload route answered.
    Unavailable { detail: String },
    /// No host answered the model-config routes.
    NoHost,
}

impl ReloadOutcome {
    fn exit_code(&self) -> i32 {
        match self {
            Self::AppliedLive { .. } => 0,
            Self::AcceptedNotApplied { .. }
            | Self::Rejected { .. }
            | Self::RestartRequired { .. }
            | Self::Denied { .. }
            | Self::Unavailable { .. }
            | Self::NoHost => 1,
        }
    }
}

fn reload_issues(status: u16, value: &Value) -> Vec<String> {
    let mut issues = Vec::new();
    for key in ["issues", "errors"] {
        if let Some(items) = value.get(key).and_then(Value::as_array) {
            for item in items {
                issues.push(match item {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                });
            }
        }
    }
    for key in ["detail", "error", "message", "last_error"] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            if !text.trim().is_empty() {
                issues.push(text.to_string());
            }
        }
    }
    if issues.is_empty() {
        issues.push(format!(
            "the host answered HTTP {status} without an issue list"
        ));
    }
    issues
}

/// One-line reason from a host response, used when the caller (not the
/// candidate) was refused.
fn reload_reason(status: u16, value: &Value) -> String {
    for key in ["detail", "error", "message"] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            if !text.trim().is_empty() {
                return text.to_string();
            }
        }
    }
    format!("the host answered HTTP {status} without a reason")
}

fn reload_outcome(
    previous: Option<u64>,
    status: u16,
    response: &Value,
    effective: Option<u64>,
) -> ReloadOutcome {
    let state = field_text(response, &["state"]).unwrap_or_default();
    let reported = field_text(response, &["status"]).unwrap_or_default();
    // The caller was refused, not the candidate: nothing was reloaded.
    if matches!(status, 401 | 403) {
        return ReloadOutcome::Denied {
            status,
            detail: reload_reason(status, response),
        };
    }
    let restart_required = field_bool(response, &["restart_required"]).unwrap_or(false)
        || state.eq_ignore_ascii_case("restart_required")
        || reported.eq_ignore_ascii_case("restart_required");
    if restart_required {
        return ReloadOutcome::RestartRequired {
            status,
            issues: reload_issues(status, response),
        };
    }
    let refused = !(200..300).contains(&status)
        || state.eq_ignore_ascii_case("rejected")
        || reported.eq_ignore_ascii_case("rejected")
        || reported.eq_ignore_ascii_case("error")
        || reported.eq_ignore_ascii_case("no_config");
    if refused {
        return ReloadOutcome::Rejected {
            status,
            issues: reload_issues(status, response),
        };
    }
    let applied = state.eq_ignore_ascii_case("applied") || reported.eq_ignore_ascii_case("applied");
    let state_text = if state.is_empty() { reported } else { state };
    match (previous, effective) {
        (Some(previous), Some(effective)) if applied && effective > previous => {
            ReloadOutcome::AppliedLive {
                previous,
                generation: effective,
            }
        }
        (Some(previous), Some(effective)) if effective > previous => {
            ReloadOutcome::AcceptedNotApplied {
                status,
                detail: format!(
                    "the host reported `{state_text}` although the generation advanced ({previous} -> {effective}); applied is not claimed"
                ),
            }
        }
        (Some(previous), Some(effective)) => ReloadOutcome::AcceptedNotApplied {
            status,
            detail: format!(
                "the host reported `{state_text}`; the effective generation did not advance (was {previous}, still {effective})"
            ),
        },
        (None, Some(effective)) => ReloadOutcome::AcceptedNotApplied {
            status,
            detail: format!(
                "the pre-reload generation could not be read, so the advance to {effective} cannot be asserted"
            ),
        },
        (_, None) => ReloadOutcome::AcceptedNotApplied {
            status,
            detail: "the effective generation could not be read back from the host".to_string(),
        },
    }
}

fn reload_host(authority: &str, credential: Option<&str>, timeout: Duration) -> ReloadOutcome {
    let previous = host_generation(authority, credential);
    let host_seen = previous.is_some();

    let mut answered: Option<(u16, Value)> = None;
    for route in RELOAD_ROUTES {
        if let Some((status, value)) = http_json_with(
            authority,
            credential,
            "POST",
            route,
            r#"{"dry_run":false}"#,
            timeout,
        ) {
            // Only a missing route justifies trying the alias; retrying after a
            // 5xx could apply the candidate twice.
            let missing_route = matches!(status, 404 | 405);
            answered = Some((status, value));
            if !missing_route {
                break;
            }
        }
    }
    let Some((status, response)) = answered else {
        return if host_seen {
            ReloadOutcome::Unavailable {
                detail: "the host serves the model-config read route but no reload route answered"
                    .to_string(),
            }
        } else {
            ReloadOutcome::NoHost
        };
    };
    // A refusal of the caller cannot have changed anything, so skip the
    // read-back (which would just be denied again).
    if matches!(status, 401 | 403) {
        return reload_outcome(previous, status, &response, previous);
    }
    let effective = host_generation(authority, credential);
    reload_outcome(previous, status, &response, effective)
}

fn print_reload_outcome(base: &str, outcome: &ReloadOutcome) {
    println!("Phoenix model config: reload");
    println!("  live host: {base}");
    match outcome {
        ReloadOutcome::AppliedLive {
            previous,
            generation,
        } => println!("  outcome: applied live (generation {previous} -> {generation})"),
        ReloadOutcome::AcceptedNotApplied { status, detail } => {
            println!("  outcome: accepted by the server (HTTP {status}) but NOT applied: {detail}")
        }
        ReloadOutcome::Rejected { status, issues } => {
            println!("  outcome: rejected (HTTP {status})");
            for issue in issues {
                println!("    - {issue}");
            }
        }
        ReloadOutcome::RestartRequired { status, issues } => {
            println!("  outcome: restart required (HTTP {status}); the running process still serves its boot configuration");
            for issue in issues {
                println!("    - {issue}");
            }
        }
        ReloadOutcome::Denied { status, detail } => {
            println!("  outcome: denied by the host (HTTP {status}): {detail}");
        }
        ReloadOutcome::Unavailable { detail } => {
            println!("  outcome: not attempted: {detail}");
        }
        ReloadOutcome::NoHost => println!("  outcome: no host answered"),
    }
}

fn reload(args: ConfigModelsReloadArgs) -> Result<i32> {
    let base = phoenix_config::ports::phoenix_base_url();
    let authority = host_authority();
    let credential = crate::login::api_credential();
    let timeout = Duration::from_millis(args.wait_ms.max(1));
    let outcome = reload_host(&authority, credential.as_deref(), timeout);
    if outcome == ReloadOutcome::NoHost {
        println!("Phoenix model config: reload");
        println!("  [INFO] no running host at {base}; validating local authority files instead");
        let mut counts = (0usize, 0usize, 0usize);
        let code = delegate(CHECK_SCRIPT, &[], &mut counts)?;
        println!("  [INFO] no host; validated locally only");
        println!(
            "Summary: {} passed, {} failed, {} skipped",
            counts.0, counts.1, counts.2
        );
        return Ok(code);
    }
    print_reload_outcome(&base, &outcome);
    Ok(outcome.exit_code())
}

fn doctor(args: ConfigModelsJsonArgs) -> Result<i32> {
    let catalog = load_catalog(false)?;
    let mut counts = (0usize, 0usize, 0usize);
    let mut json_rows: Vec<Value> = Vec::new();
    let mut add = |label: &str, result: Check, json_rows: &mut Vec<Value>| {
        let row = match &result {
            Check::Pass(detail) => json!({"check": label, "status": "pass", "detail": detail}),
            Check::Fail(detail) => json!({"check": label, "status": "fail", "detail": detail}),
            Check::Skip(detail) => json!({"check": label, "status": "skip", "detail": detail}),
        };
        json_rows.push(row);
        emit_check(label, result, args.json, &mut counts);
    };

    // 1. Env NAME presence. Values are never read or printed.
    for name in &catalog.env_names {
        let present = std::env::var_os(name).is_some();
        let users: Vec<&str> = catalog
            .providers
            .iter()
            .filter(|provider| provider.api_key_env.as_deref() == Some(name.as_str()))
            .map(|provider| provider.id.as_str())
            .collect();
        add(
            &format!("env NAME {name}"),
            if present {
                Check::Pass(format!(
                    "set in process environment (used by {})",
                    users.join(", ")
                ))
            } else {
                Check::Fail(format!(
                    "not set in process environment (used by {})",
                    users.join(", ")
                ))
            },
            &mut json_rows,
        );
    }

    // 2. Drift between tracked templates and local config, by NAME only.
    let templates: std::collections::BTreeSet<&str> = catalog
        .template_env_names
        .iter()
        .map(String::as_str)
        .collect();
    let missing: Vec<&str> = catalog
        .env_names
        .iter()
        .map(String::as_str)
        .filter(|name| !templates.contains(name))
        .collect();
    if missing.is_empty() {
        add(
            "env template drift",
            Check::Pass("every required env NAME is declared in a tracked template".into()),
            &mut json_rows,
        );
    } else {
        add(
            "env template drift",
            Check::Fail(format!(
                "missing from tracked templates: {}",
                missing.join(", ")
            )),
            &mut json_rows,
        );
    }

    // 3. Generated cache freshness.
    let mut drift = catalog.cache_drift.clone();
    drift.extend(catalog.manifest_drift.iter().cloned());
    if drift.is_empty() {
        add(
            "generated cache",
            Check::Pass("catalog, pricing and manifest match the authorities".into()),
            &mut json_rows,
        );
    } else {
        for line in drift {
            add("generated cache", Check::Fail(line), &mut json_rows);
        }
    }

    // 4. Aliases and capability caps.
    let canonical: std::collections::BTreeSet<&str> = catalog
        .models
        .iter()
        .map(|model| model.canonical_id.as_str())
        .collect();
    let provider_ids: std::collections::BTreeSet<&str> = catalog
        .providers
        .iter()
        .map(|provider| provider.id.as_str())
        .collect();
    for (alias, target) in &catalog.aliases {
        let detail = if !canonical.contains(target.as_str()) {
            Check::Fail(format!("alias {alias} -> unknown canonical id {target}"))
        } else if canonical.contains(alias.as_str()) || provider_ids.contains(alias.as_str()) {
            Check::Fail(format!(
                "alias {alias} collides with a canonical id or provider id"
            ))
        } else {
            Check::Pass(format!("{alias} -> {target}"))
        };
        add(&format!("alias {alias}"), detail, &mut json_rows);
    }
    for (name, profile) in &catalog.profiles {
        for field in ["default_model", "eval_model", "judge_model"] {
            let value = match field {
                "default_model" => profile.default_model.as_deref(),
                "eval_model" => profile.eval_model.as_deref(),
                "judge_model" => profile.judge_model.as_deref(),
                _ => None,
            };
            if let Some(value) = value {
                let local = profile.local_models.contains_key(value);
                let resolves =
                    canonical.contains(value) || catalog.aliases.contains_key(value) || local;
                add(
                    &format!("profile {name}.{field}"),
                    if resolves {
                        Check::Pass(format!("{value} resolves inside the profile"))
                    } else {
                        Check::Fail(format!("{value} does not resolve inside the profile"))
                    },
                    &mut json_rows,
                );
            }
        }
        for (local_id, model) in &profile.local_models {
            let detail = match catalog
                .models
                .iter()
                .find(|candidate| candidate.canonical_id == model.canonical_id)
            {
                None => Check::Fail(format!(
                    "profile {name}.{local_id} -> unknown canonical id {}",
                    model.canonical_id
                )),
                Some(canonical_model) => {
                    let provider_ok = model
                        .provider
                        .as_deref()
                        .map(|provider| provider_ids.contains(provider))
                        .unwrap_or(true);
                    let cap_ok = model
                        .max_output_tokens_cap
                        .map(|cap| cap <= canonical_model.max_output_tokens)
                        .unwrap_or(true);
                    if !provider_ok {
                        Check::Fail(format!(
                            "profile {name}.{local_id} references an unknown provider"
                        ))
                    } else if !cap_ok {
                        Check::Fail(format!(
                            "profile {name}.{local_id} cap {} exceeds canonical {}",
                            model.max_output_tokens_cap.unwrap_or_default(),
                            canonical_model.max_output_tokens
                        ))
                    } else {
                        Check::Pass(format!(
                            "{} cap {} <= {}",
                            local_id,
                            model
                                .max_output_tokens_cap
                                .map_or_else(|| "n/a".to_string(), |cap| cap.to_string()),
                            canonical_model.max_output_tokens
                        ))
                    }
                }
            };
            add(
                &format!("profile {name}.models.{local_id}"),
                detail,
                &mut json_rows,
            );
        }
    }

    if args.json {
        // JSON owns stdout: no [PASS]/[FAIL]/[SKIP] rows and no human Summary.
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "passed": counts.0,
                "failed": counts.1,
                "skipped": counts.2,
                "checks": json_rows,
            }))
            .unwrap_or_else(|_| "{}".to_string())
        );
    } else {
        println!(
            "Summary: {} passed, {} failed, {} skipped",
            counts.0, counts.1, counts.2
        );
    }
    Ok(if counts.1 == 0 { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Cli, Command, ConfigSubcommand};
    use clap::Parser;

    fn parse_models(argv: &[&str]) -> ConfigModelsArgs {
        let cli = Cli::try_parse_from(argv).expect("arguments must parse");
        match cli.command.expect("a subcommand") {
            Command::Config(config) => match config.command {
                ConfigSubcommand::Models(models) => models,
                _ => panic!("expected `phoenix config models`"),
            },
            _ => panic!("expected `phoenix config`"),
        }
    }

    /// A small authority projection in the exact shape emitted by the node
    /// script. Tests stay hermetic: no node process and no live config edits.
    const FIXTURE: &str = r#"{
        "models": [{
            "canonical_id": "openai/gpt-4o-mini",
            "provider": "openrouter",
            "upstream_name": "openai/gpt-4o-mini",
            "display_name": "GPT-4o mini",
            "context_window": 128000,
            "max_output_tokens": 16384,
            "enabled": true,
            "cost_per_million": {"input": 0.15, "output": 0.6, "cache_read": 0.075, "cache_write": 0.0},
            "capabilities": {"text_input": "supported"},
            "tags": ["chat", "vision"]
        }],
        "aliases": {"chat": "openai/gpt-4o-mini"},
        "providers": [{
            "id": "openrouter",
            "base_url": "https://openrouter.ai/api/v1",
            "api_key_env": "OPENROUTER_API_KEY",
            "aliases": ["or"],
            "wire_protocol": "openai_compatible"
        }],
        "profiles": {"default": {"default_model": "chat", "eval_model": "chat", "judge_model": "chat",
            "local_models": {"fast": {"canonical_id": "openai/gpt-4o-mini", "provider": "openrouter",
                "max_output_tokens_cap": 512}}}},
        "default_profile": "default",
        "defaults": {"default_provider": "openrouter", "retry_base_delay_ms": 500,
            "retry_max_delay_ms": 8000},
        "env_names": ["OPENROUTER_API_KEY"],
        "template_env_names": ["OPENROUTER_API_KEY"],
        "sources": {"config/models.toml": {"path": "config/models.toml", "bytes": 100,
            "sha256": "abc", "exists": true}},
        "cache_drift": [],
        "manifest_drift": [],
        "model_lines": {"openai/gpt-4o-mini": 129},
        "alias_lines": {"chat": 216},
        "provider_lines": {"openrouter": {"base_url": 20, "api_key_env": 21}}
    }"#;

    fn fixture() -> Catalog {
        serde_json::from_str(FIXTURE).expect("fixture must deserialize")
    }

    #[test]
    fn model_fact_capabilities_are_one_table_per_model() {
        // The authority declares one `[models.capabilities]` table per model,
        // never an array of blocks, so the projection emits a JSON object.
        let fact: ModelFact = serde_json::from_value(json!({
            "canonical_id": "openai/gpt-4o-mini",
            "capabilities": {"text_input": "supported", "tool_calling": "supported"}
        }))
        .expect("a single capabilities table must deserialize");
        assert_eq!(
            fact.capabilities.get("text_input").map(String::as_str),
            Some("supported")
        );
        assert_eq!(
            fact.capabilities.get("tool_calling").map(String::as_str),
            Some("supported")
        );
    }

    #[test]
    fn config_models_parses_every_subcommand() {
        for tail in [
            vec!["list"],
            vec!["show", "chat"],
            vec!["explain", "chat"],
            vec!["validate"],
            vec!["status"],
            vec!["reload"],
            vec!["build"],
            vec!["doctor"],
        ] {
            let mut argv = vec!["phoenix", "config", "models"];
            argv.extend(tail.iter().copied());
            let _ = parse_models(&argv);
        }
    }

    #[test]
    fn list_flags_and_profile_parse() {
        let args = parse_models(&[
            "phoenix",
            "config",
            "models",
            "list",
            "--profile",
            "prod",
            "--json",
            "--source",
        ]);
        match args.command {
            ConfigModelsSubcommand::List(list) => {
                assert_eq!(list.profile.as_deref(), Some("prod"));
                assert!(list.json);
                assert!(list.source);
            }
            _ => panic!("expected list"),
        }
    }

    #[test]
    fn target_validate_reload_and_build_flags_parse() {
        let args = parse_models(&["phoenix", "config", "models", "show", "chat", "--json"]);
        match args.command {
            ConfigModelsSubcommand::Show(show) => {
                assert_eq!(show.target, "chat");
                assert!(show.json);
            }
            _ => panic!("expected show"),
        }

        let args = parse_models(&[
            "phoenix",
            "config",
            "models",
            "validate",
            "--file",
            "config/models.toml",
            "--strict",
            "--check-env",
        ]);
        match args.command {
            ConfigModelsSubcommand::Validate(validate) => {
                assert_eq!(validate.file, Some(PathBuf::from("config/models.toml")));
                assert!(validate.strict);
                assert!(validate.check_env);
            }
            _ => panic!("expected validate"),
        }

        let args = parse_models(&["phoenix", "config", "models", "reload", "--wait-ms", "750"]);
        match args.command {
            ConfigModelsSubcommand::Reload(reload) => assert_eq!(reload.wait_ms, 750),
            _ => panic!("expected reload"),
        }

        let args = parse_models(&["phoenix", "config", "models", "build", "--check"]);
        match args.command {
            ConfigModelsSubcommand::Build(build) => assert!(build.check),
            _ => panic!("expected build"),
        }
    }

    #[test]
    fn validate_json_reuses_the_projection_and_rust_validator() {
        let catalog = fixture();
        let (models, providers, operator) =
            authority_configs(&catalog).expect("fixture must retype into the typed contracts");
        let issues = validate_all(&models, &providers, &operator);
        assert!(issues.is_empty(), "unexpected issues: {issues:?}");
        let rendered = validation_json(&issues, &catalog, &models);
        let rows: Value = serde_json::from_str(&rendered).expect("validate JSON must parse");
        assert!(rows.as_array().expect("JSON array").is_empty());
    }

    #[test]
    fn validate_json_reports_secret_in_provider_display_name() {
        // The Node projection does not drop fields before the Rust validator
        // sees them. A credential-shaped provider display_name must be caught
        // by the same E_ENV_VALUE rule the direct Rust path applies.
        let catalog: Catalog = serde_json::from_str(&FIXTURE.replace(
            "\"wire_protocol\": \"openai_compatible\"",
            "\"wire_protocol\": \"openai_compatible\", \
             \"display_name\": \"sk-EXAMPLE-DO-NOT-USE-0123456789abcdef\"",
        ))
        .expect("fixture with provider display_name must deserialize");
        let (models, providers, operator) =
            authority_configs(&catalog).expect("fixture must retype into the typed contracts");
        let issues = validate_all(&models, &providers, &operator);
        assert!(
            issues.iter().any(|issue| issue.code == "E_ENV_VALUE"),
            "the Rust validator must see every projected field; got {issues:?}"
        );
    }

    #[test]
    fn validate_json_carries_the_real_schema_version() {
        // schema_version must come from the projection, not a hardcoded `1`.
        let catalog: Catalog = serde_json::from_str(&FIXTURE.replace(
            "\"models\": [{",
            "\"schema_versions\": {\"models\": 2, \"providers\": 1, \"operator\": 1}, \"models\": [{",
        ))
        .expect("fixture with schema_version override must deserialize");
        let (models, providers, operator) =
            authority_configs(&catalog).expect("fixture must retype into the typed contracts");
        let issues = validate_all(&models, &providers, &operator);
        assert!(
            issues.iter().any(|issue| issue.code == "E_SCHEMA_VERSION"),
            "the real schema_version must reach the validator; got {issues:?}"
        );
    }

    #[test]
    fn validate_json_preserves_operator_cap_fields() {
        // context_window_cap and tags are typed Cap fields. Dropping them
        // hides both the cap-over-cap check and the secret scan on tags.
        let catalog: Catalog = serde_json::from_str(&FIXTURE.replace(
            "\"max_output_tokens_cap\": 512",
            "\"max_output_tokens_cap\": 512, \"context_window_cap\": 999999999, \
             \"tags\": [\"sk-EXAMPLE-CAP-0123456789abcdef\"]",
        ))
        .expect("fixture with operator cap fields must deserialize");
        let (models, providers, operator) =
            authority_configs(&catalog).expect("fixture must retype into the typed contracts");
        let issues = validate_all(&models, &providers, &operator);
        assert!(
            issues.iter().any(|issue| issue.code == "E_CAP_OVER_CAP"),
            "context_window_cap must be checked; got {issues:?}"
        );
        assert!(
            issues.iter().any(|issue| issue.code == "E_ENV_VALUE"),
            "cap tags must be scanned; got {issues:?}"
        );
    }

    const CLEAN_MODELS: &str = r#"
schema_version = 1
[[models]]
canonical_id = "openai/gpt-4o-mini"
provider = "openrouter"
upstream_name = "openai/gpt-4o-mini"
display_name = "GPT-4o mini"
context_window = 128000
max_output_tokens = 16384
enabled = true
[models.cost_per_million]
input = 0.15
output = 0.6
cache_read = 0.075
cache_write = 0.0
[models.capabilities]
text_input = "supported"
[aliases]
chat = "openai/gpt-4o-mini"
"#;
    const CLEAN_PROVIDERS: &str = r#"
schema_version = 1
[[providers]]
id = "openrouter"
display_name = "OpenRouter"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"
aliases = ["or"]
wire_protocol = "openai_compatible"
"#;
    const CLEAN_OPERATOR: &str = r#"
schema_version = 1
profile = "default"
[defaults]
default_provider = "openrouter"
[profiles.default]
default_model = "chat"
"#;

    fn write_clean_authority(root: &Path) {
        let config = root.join("config");
        std::fs::create_dir_all(config.join("operator")).expect("operator directory");
        std::fs::write(config.join("models.toml"), CLEAN_MODELS).expect("models authority");
        std::fs::write(config.join("providers.toml"), CLEAN_PROVIDERS)
            .expect("providers authority");
        std::fs::write(
            config.join("operator").join("models.example.toml"),
            CLEAN_OPERATOR,
        )
        .expect("operator authority");
    }

    fn flagged_providers() -> String {
        CLEAN_PROVIDERS.replace(
            "display_name = \"OpenRouter\"",
            "display_name = \"sk-EXAMPLE-FILE-0123456789abcdef\"",
        )
    }

    /// The exact issue rows produced for an optional `--file` candidate, so a
    /// test can assert on the validator code rather than only the exit status.
    fn validation_rows_for_file(file: Option<&Path>) -> Vec<Value> {
        let catalog = load_catalog_with_file(true, file).expect("projection must succeed");
        let (models, providers, operator) =
            authority_configs(&catalog).expect("candidate must retype into typed contracts");
        let issues = validate_all(&models, &providers, &operator);
        let rendered = validation_json(&issues, &catalog, &models);
        serde_json::from_str(&rendered).expect("validate JSON must parse")
    }

    // `PHOENIX_MODEL_CONFIG_ROOT` is process-global; serialize the two tests
    // that override it so parallel runs cannot read each other's temp root.
    static ENV_ROOT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct EnvRootGuard(Option<std::ffi::OsString>);

    impl EnvRootGuard {
        fn set(path: &std::path::Path) -> Self {
            let previous = std::env::var_os("PHOENIX_MODEL_CONFIG_ROOT");
            std::env::set_var("PHOENIX_MODEL_CONFIG_ROOT", path);
            Self(previous)
        }
    }

    impl Drop for EnvRootGuard {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("PHOENIX_MODEL_CONFIG_ROOT", value),
                None => std::env::remove_var("PHOENIX_MODEL_CONFIG_ROOT"),
            }
        }
    }

    #[test]
    fn validate_json_honors_the_file_override() {
        let _lock = ENV_ROOT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = tempfile::tempdir().expect("temporary authority root");
        write_clean_authority(root.path());
        let _guard = EnvRootGuard::set(root.path());

        let clean = ConfigModelsValidateArgs {
            json: true,
            file: None,
            strict: false,
            check_env: false,
        };
        assert_eq!(
            validate(clean).expect("clean authority must validate"),
            0,
            "the fixture authority itself must be clean"
        );

        let candidate_dir = root.path().join("candidate");
        std::fs::create_dir_all(&candidate_dir).expect("candidate directory");
        let candidate = candidate_dir.join("providers.toml");
        std::fs::write(&candidate, flagged_providers()).expect("candidate providers authority");
        let flagged = ConfigModelsValidateArgs {
            json: true,
            file: Some(candidate),
            strict: false,
            check_env: false,
        };
        assert_eq!(
            validate(flagged).expect("candidate must validate"),
            1,
            "--file must validate the candidate, not the discovered authority"
        );
    }

    #[test]
    fn validate_json_detects_file_override_by_parsed_shape_not_filename() {
        let _lock = ENV_ROOT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // A provider candidate may be named anything; its [[providers]] shape,
        // not the basename, decides which authority it replaces.
        let root = tempfile::tempdir().expect("temporary authority root");
        write_clean_authority(root.path());
        let _guard = EnvRootGuard::set(root.path());

        let candidate_dir = root.path().join("candidate");
        std::fs::create_dir_all(&candidate_dir).expect("candidate directory");
        let candidate = candidate_dir.join("providers.staging.toml");
        std::fs::write(&candidate, flagged_providers()).expect("candidate providers authority");

        let rows = validation_rows_for_file(Some(&candidate));
        assert!(
            rows.iter().any(|row| {
                row["code"] == "E_ENV_VALUE" && row["path"] == "providers[0].display_name"
            }),
            "the candidate's provider shape must be honored; got {rows:?}"
        );
    }

    #[test]
    fn validate_json_rows_have_code_severity_message_path_and_line() {
        let mut catalog = fixture();
        catalog.models[0].provider = "nowhere".into();
        let (models, providers, operator) = authority_configs(&catalog).unwrap();
        let issues = validate_all(&models, &providers, &operator);
        let rendered = validation_json(&issues, &catalog, &models);
        let rows: Vec<Value> = serde_json::from_str(&rendered).expect("validate JSON must parse");
        let row = rows
            .iter()
            .find(|row| row["code"] == "E_FK_PROVIDER_MISSING")
            .expect("the bad FK must be reported");
        assert_eq!(row["severity"], "error");
        assert!(row["message"].as_str().is_some_and(|text| !text.is_empty()));
        assert_eq!(row["path"], "models[0].provider");
        assert_eq!(row["line"], 129);
        for row in &rows {
            assert!(
                row.get("file").is_none(),
                "shape must stay exactly five fields"
            );
        }
    }

    #[test]
    fn reload_wait_ms_defaults_to_2000() {
        let args = parse_models(&["phoenix", "config", "models", "reload"]);
        match args.command {
            ConfigModelsSubcommand::Reload(reload) => assert_eq!(reload.wait_ms, 2000),
            _ => panic!("expected reload"),
        }
    }

    #[test]
    fn status_and_doctor_json_flags_parse() {
        let args = parse_models(&["phoenix", "config", "models", "status", "--json"]);
        match args.command {
            ConfigModelsSubcommand::Status(status) => assert!(status.json),
            _ => panic!("expected status"),
        }
        let args = parse_models(&["phoenix", "config", "models", "doctor", "--json"]);
        match args.command {
            ConfigModelsSubcommand::Doctor(doctor) => assert!(doctor.json),
            _ => panic!("expected doctor"),
        }
        let args = parse_models(&["phoenix", "config", "models", "explain", "chat"]);
        match args.command {
            ConfigModelsSubcommand::Explain(target) => assert_eq!(target.target, "chat"),
            _ => panic!("expected explain"),
        }
    }

    #[test]
    fn list_fixture_renders_ids_aliases_prices_caps_and_provenance() {
        let rendered = list_text(&fixture(), "default", false, true);
        assert!(rendered.contains("openai/gpt-4o-mini"));
        assert!(rendered.contains("chat"));
        assert!(rendered.contains("openrouter"));
        assert!(rendered.contains("0.15/0.6"));
        assert!(rendered.contains("128000/16384"));
        assert!(rendered.contains("config/models.toml:129"));
        assert!(rendered.contains("Summary: 1 model(s), 1 alias(es)"));

        let no_source = list_text(&fixture(), "default", false, false);
        assert!(!no_source.contains("config/models.toml:129"));
    }

    #[test]
    fn list_fixture_json_is_machine_readable() {
        let rendered = list_text(&fixture(), "prod", true, true);
        let value: Value = serde_json::from_str(&rendered).expect("list JSON must parse");
        assert_eq!(value["profile"], "prod");
        assert_eq!(value["alias_count"], 1);
        assert_eq!(value["models"][0]["canonical_id"], "openai/gpt-4o-mini");
        assert_eq!(value["models"][0]["source"], "config/models.toml:129");
    }

    #[test]
    fn show_fixture_resolves_alias_to_provider_and_env_name_only() {
        let rendered = show_text(&fixture(), "chat", false, false).expect("alias must resolve");
        assert!(rendered.contains("Resolution trace"));
        assert!(rendered.contains("chat"));
        assert!(rendered.contains("openai/gpt-4o-mini"));
        assert!(rendered.contains("https://openrouter.ai/api/v1"));
        assert!(rendered.contains("OPENROUTER_API_KEY"));
        assert!(rendered.contains("config/providers.toml:21"));
        assert!(!rendered.contains("sk-")); // no secret values can appear here
    }

    #[test]
    fn explain_fixture_includes_profile_and_caps() {
        let rendered = show_text(&fixture(), "openai/gpt-4o-mini", true, false)
            .expect("canonical id must resolve");
        assert!(rendered.contains("explain"));
        assert!(rendered.contains("canonical id"));
        assert!(rendered.contains("default profile"));
        let json = show_text(&fixture(), "chat", true, true).expect("json must render");
        let value: Value = serde_json::from_str(&json).expect("show JSON must parse");
        assert_eq!(value["api_key_env"], "OPENROUTER_API_KEY");
    }

    #[test]
    fn unknown_target_is_reported_without_panicking() {
        assert!(show_text(&fixture(), "missing", false, false).is_err());
    }

    #[test]
    fn base_url_and_env_are_never_read_from_the_process_environment() {
        // `show` renders only authority data; it must not depend on secret values.
        let rendered = show_text(&fixture(), "chat", false, false).expect("alias must resolve");
        assert!(rendered.contains("NAME only"));
    }

    #[test]
    fn json_mode_counts_checks_without_human_lines() {
        // Under `--json` the counters must still advance (they drive the exit
        // code) even though no `[PASS]`/`[FAIL]`/`[SKIP]` line may be emitted.
        let mut counts = (0usize, 0usize, 0usize);
        emit_check("x", Check::Pass("ok".into()), true, &mut counts);
        emit_check("y", Check::Fail("bad".into()), true, &mut counts);
        emit_check("z", Check::Skip("n/a".into()), true, &mut counts);
        assert_eq!(counts, (1, 1, 1));
    }

    #[test]
    fn list_filters_rows_by_named_profile() {
        let mut catalog = fixture();
        let mut extra = catalog.models[0].clone();
        extra.canonical_id = "anthropic/claude".into();
        catalog.models.push(extra);

        let all = list_text(&catalog, "missing-profile", true, false);
        let all: Value = serde_json::from_str(&all).expect("list JSON must parse");
        assert_eq!(all["profile_found"], false);
        assert_eq!(all["models"].as_array().expect("array").len(), 2);

        let scoped = list_text(&catalog, "default", true, false);
        let scoped: Value = serde_json::from_str(&scoped).expect("list JSON must parse");
        assert_eq!(scoped["profile_found"], true);
        let ids: Vec<&str> = scoped["models"]
            .as_array()
            .expect("array")
            .iter()
            .map(|row| row["canonical_id"].as_str().expect("id"))
            .collect();
        assert_eq!(ids, vec!["openai/gpt-4o-mini"]);
        assert_eq!(scoped["alias_count"], 1);
    }

    fn spawn_fake_http(
        responses: Vec<(u16, &'static str)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        crate::test_support::spawn_fake_http(responses)
    }

    #[test]
    fn a_200_without_a_generation_change_is_never_applied() {
        let response = json!({"status": "applied", "state": "applied", "generation": 3});
        let outcome = reload_outcome(Some(3), 200, &response, Some(3));
        assert!(matches!(outcome, ReloadOutcome::AcceptedNotApplied { .. }));
        assert_ne!(
            outcome,
            ReloadOutcome::AppliedLive {
                previous: 3,
                generation: 3
            }
        );
        assert_eq!(outcome.exit_code(), 1);
    }

    #[test]
    fn a_generation_advance_is_applied_live() {
        let response = json!({"status": "applied", "state": "applied", "generation": 4});
        let outcome = reload_outcome(Some(3), 200, &response, Some(4));
        assert_eq!(
            outcome,
            ReloadOutcome::AppliedLive {
                previous: 3,
                generation: 4
            }
        );
        assert_eq!(outcome.exit_code(), 0);
    }

    #[test]
    fn a_missing_read_back_cannot_be_called_applied() {
        let response = json!({"status": "applied", "state": "applied", "generation": 4});
        let outcome = reload_outcome(Some(3), 200, &response, None);
        match outcome {
            ReloadOutcome::AcceptedNotApplied { detail, .. } => {
                assert!(detail.contains("could not be read back"), "{detail}");
            }
            other => panic!("a missing read-back must not be applied: {other:?}"),
        }
    }

    #[test]
    fn a_rejected_candidate_reports_its_issues() {
        let response =
            json!({"status": "rejected", "state": "pending", "issues": ["alias collision"]});
        let outcome = reload_outcome(Some(3), 200, &response, Some(3));
        match outcome {
            ReloadOutcome::Rejected { issues, .. } => {
                assert!(
                    issues.iter().any(|issue| issue.contains("alias collision")),
                    "{issues:?}"
                );
            }
            other => panic!("expected a rejection, got {other:?}"),
        }
    }

    #[test]
    fn an_http_error_is_a_rejection_with_the_body_reason() {
        let response = json!({"error": "boom"});
        let outcome = reload_outcome(Some(3), 500, &response, Some(3));
        match outcome {
            ReloadOutcome::Rejected { status, issues } => {
                assert_eq!(status, 500);
                assert!(issues.iter().any(|issue| issue == "boom"), "{issues:?}");
            }
            other => panic!("expected a rejection, got {other:?}"),
        }
    }

    #[test]
    fn an_unauthorized_reload_is_reported_as_denied() {
        let response = json!({
            "error": "authentication_required",
            "detail": "authentication is required to access model configuration",
        });
        let outcome = reload_outcome(Some(3), 401, &response, Some(3));
        match &outcome {
            ReloadOutcome::Denied { status, detail } => {
                assert_eq!(*status, 401);
                assert!(detail.contains("authentication is required"), "{detail}");
            }
            other => panic!("expected denial, got {other:?}"),
        }
        assert_eq!(outcome.exit_code(), 1);
    }

    #[test]
    fn a_forbidden_reload_is_reported_as_denied() {
        let response = json!({
            "error": "permission_denied",
            "detail": "missing permission models:admin",
        });
        let outcome = reload_outcome(Some(3), 403, &response, Some(3));
        match &outcome {
            ReloadOutcome::Denied { status, detail } => {
                assert_eq!(*status, 403);
                assert!(detail.contains("models:admin"), "{detail}");
            }
            other => panic!("expected denial, got {other:?}"),
        }
        assert_eq!(outcome.exit_code(), 1);
    }

    #[test]
    fn a_restart_required_response_is_reported_as_restart_required() {
        let response = json!({
            "status": "no_config",
            "state": "restart_required",
            "restart_required": true,
            "issues": ["no source found"],
        });
        let outcome = reload_outcome(Some(0), 200, &response, Some(0));
        match &outcome {
            ReloadOutcome::RestartRequired { issues, .. } => {
                assert!(
                    issues.iter().any(|issue| issue == "no source found"),
                    "{issues:?}"
                );
            }
            other => panic!("expected restart required, got {other:?}"),
        }
        assert_eq!(outcome.exit_code(), 1);
    }

    #[test]
    fn the_restart_required_flag_alone_is_enough() {
        let response = json!({"restart_required": true});
        assert!(matches!(
            reload_outcome(Some(3), 200, &response, Some(3)),
            ReloadOutcome::RestartRequired { .. }
        ));
    }

    #[test]
    fn a_validated_response_is_never_applied() {
        let response = json!({"status": "validated", "state": "validated"});
        let outcome = reload_outcome(Some(3), 200, &response, Some(3));
        assert!(matches!(outcome, ReloadOutcome::AcceptedNotApplied { .. }));
        assert_eq!(outcome.exit_code(), 1);
    }

    #[test]
    fn a_no_config_response_is_a_rejection_not_an_acceptance() {
        let response = json!({"status": "no_config", "state": "pending"});
        let outcome = reload_outcome(Some(3), 200, &response, Some(3));
        assert!(matches!(outcome, ReloadOutcome::Rejected { .. }));
        assert_eq!(outcome.exit_code(), 1);
    }

    #[test]
    fn the_host_request_carries_the_credential() {
        let (authority, worker) = spawn_fake_http(vec![(200, "{\"generation\":3}")]);
        let (status, value) = http_json_with(
            &authority,
            Some("reload-token"),
            "GET",
            "/api/config/models",
            "",
            Duration::from_secs(2),
        )
        .expect("the fake host answers");

        assert_eq!(status, 200);
        assert_eq!(value["generation"], 3);
        let requests = worker.join().expect("the fake host finishes");
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer reload-token"),
            "{}",
            requests[0]
        );
    }

    #[test]
    fn a_reload_through_the_host_is_applied_only_when_the_read_back_advances() {
        let (authority, worker) = spawn_fake_http(vec![
            (200, "{\"generation\":3}"),
            (
                200,
                "{\"status\":\"applied\",\"state\":\"applied\",\"generation\":4,\"previous_generation\":3}",
            ),
            (200, "{\"generation\":4}"),
        ]);

        let outcome = reload_host(&authority, Some("reload-token"), Duration::from_secs(2));

        assert_eq!(
            outcome,
            ReloadOutcome::AppliedLive {
                previous: 3,
                generation: 4
            }
        );
        let requests = worker.join().expect("the fake host finishes");
        assert_eq!(requests.len(), 3);
        assert!(
            requests.iter().all(|request| request
                .to_ascii_lowercase()
                .contains("authorization: bearer reload-token")),
            "every host request must carry the credential"
        );
    }

    #[test]
    fn a_transport_200_without_a_generation_advance_is_never_applied() {
        let (authority, worker) = spawn_fake_http(vec![
            (200, "{\"generation\":3}"),
            (
                200,
                "{\"status\":\"applied\",\"state\":\"applied\",\"generation\":3,\"previous_generation\":3}",
            ),
            (200, "{\"generation\":3}"),
        ]);

        let outcome = reload_host(&authority, None, Duration::from_secs(2));

        assert!(
            matches!(outcome, ReloadOutcome::AcceptedNotApplied { .. }),
            "a 200 that did not advance the generation must not be applied: {outcome:?}"
        );
        worker.join().expect("the fake host finishes");
    }

    #[test]
    fn a_rejected_reload_reports_issues_instead_of_falling_back_to_local_validation() {
        let (authority, worker) = spawn_fake_http(vec![
            (200, "{\"generation\":3}"),
            (
                200,
                "{\"status\":\"rejected\",\"state\":\"pending\",\"issues\":[\"alias collision\"]}",
            ),
            (200, "{\"generation\":3}"),
        ]);

        let outcome = reload_host(&authority, None, Duration::from_secs(2));

        match outcome {
            ReloadOutcome::Rejected { issues, .. } => assert!(
                issues.iter().any(|issue| issue.contains("alias collision")),
                "{issues:?}"
            ),
            other => panic!("a rejected reload must not become a local validation: {other:?}"),
        }
        worker.join().expect("the fake host finishes");
    }

    #[test]
    fn a_denied_reload_through_the_host_stops_at_the_denial() {
        let (authority, worker) = spawn_fake_http(vec![
            (200, "{\"generation\":3}"),
            (
                403,
                "{\"error\":\"permission_denied\",\"detail\":\"missing permission models:admin\"}",
            ),
        ]);

        let outcome = reload_host(&authority, Some("reader-token"), Duration::from_secs(2));

        match &outcome {
            ReloadOutcome::Denied { status, detail } => {
                assert_eq!(*status, 403);
                assert!(detail.contains("models:admin"), "{detail}");
            }
            other => panic!("expected denial, got {other:?}"),
        }
        assert_eq!(outcome.exit_code(), 1);
        let requests = worker.join().expect("the fake host finishes");
        assert_eq!(
            requests.len(),
            2,
            "a denial must not trigger a read-back attempt"
        );
    }

    #[test]
    fn a_restart_required_host_response_is_not_reported_as_applied() {
        let (authority, worker) = spawn_fake_http(vec![
            (200, "{\"generation\":0}"),
            (
                200,
                "{\"status\":\"no_config\",\"state\":\"restart_required\",\"restart_required\":true,\"issues\":[\"no source found\"]}",
            ),
            (200, "{\"generation\":0}"),
        ]);

        let outcome = reload_host(&authority, None, Duration::from_secs(2));

        assert!(
            matches!(outcome, ReloadOutcome::RestartRequired { .. }),
            "a restart-required answer must never be applied: {outcome:?}"
        );
        assert_eq!(outcome.exit_code(), 1);
        worker.join().expect("the fake host finishes");
    }

    #[test]
    fn an_anonymous_request_is_refused_by_an_authenticated_host() {
        let (authority, worker) =
            spawn_fake_http(vec![(401, "{\"error\":\"authentication required\"}")]);
        let (status, value) = http_json_with(
            &authority,
            None,
            "GET",
            "/api/config/models",
            "",
            Duration::from_secs(2),
        )
        .expect("the fake host answers");

        assert_eq!(status, 401);
        assert_eq!(value["error"], "authentication required");
        let requests = worker.join().expect("the fake host finishes");
        assert!(
            !requests[0].to_ascii_lowercase().contains("authorization:"),
            "{}",
            requests[0]
        );
    }
}
