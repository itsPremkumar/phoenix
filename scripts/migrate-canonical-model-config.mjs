/**
 * One-off migration: canonical JSON -> the editable TOML authorities.
 *
 *   node scripts/migrate-canonical-model-config.mjs [repo-root]
 *
 * Reads (never edits):
 *   config/catalogs/canonical/canonical_models.json        (8,874 ids)
 *   config/catalogs/canonical/provider_metadata.json       (205 providers)
 * Writes (fully replaces):
 *   config/models.toml
 *   config/providers.toml
 *
 * This is deliberately NOT called by generate-model-config.mjs: after the
 * migration the TOML files are the authorities and the generator only derives
 * config/generated/*.json from them. Re-running this script is deterministic
 * and will reproduce the same bytes.
 *
 * Known source-data gaps are handled explicitly (no silent truncation):
 *  - 27 canonical provider prefixes have no provider_metadata.json entry
 *    (openai, anthropic, openrouter, google, x-ai, vercel, ...). Their model
 *    `provider` stays the canonical prefix; no endpoint is invented.
 *  - 3 of the 9 curated ids are absent from the canonical catalog. Their
 *    operator-facing aliases are re-pointed at canonical equivalents, and the
 *    local operator template's `qwen/qwen3.8-27b` pointer is bridged by an
 *    alias to the canonical `groq/qwen/qwen3.8-27b` entry.
 *  - `wafer.ai` is a legitimate (dotted) provider id, and `302AI_API_KEY`
 *    starts with a digit; the schemas/gates accept both shapes.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { PATHS, SCRIPT_ROOT } from "./generate-model-config.mjs";

const q = (value) => JSON.stringify(String(value));
const number = (value) => (Number.isFinite(value) ? value : 0);

/** provider_metadata uses `npm` for the wire family; `api` is the base URL. */
function wireProtocol(provider) {
  if (provider.npm === "@ai-sdk/anthropic" || /\/anthropic(?:\/|$)/.test(provider.api)) return "anthropic";
  // The schema's typed enum has no separate `openai` member; the plain
  // @ai-sdk/openai providers speak the same OpenAI-compatible wire format.
  return "openai_compatible";
}

function apiFamily(provider) {
  if (provider.npm === "@ai-sdk/anthropic") return "anthropic";
  if (provider.npm === "@ai-sdk/openai") return "openai";
  return "openai-compatible";
}

function keyEnv(provider) {
  return provider.env.find((name) => /(?:KEY|TOKEN|PAT|SECRET|PASSWORD|CREDENTIAL)/.test(name)) ?? null;
}

function modelTags(model) {
  const input = model.modalities?.input ?? [];
  const output = model.modalities?.output ?? [];
  const tags = ["chat"];
  if (model.reasoning) tags.push("reasoning");
  if (input.includes("image") || output.includes("image")) tags.push("vision");
  if (model.tool_call) tags.push("tools");
  if (number(model.cost?.input) === 0 && number(model.cost?.output) === 0) tags.push("free");
  if (model.open_weights) tags.push("open-weights");
  return [...new Set(tags)];
}

function capabilities(model) {
  const input = model.modalities?.input ?? [];
  const output = model.modalities?.output ?? [];
  return [{
    text_input: input.includes("text") ? "supported" : "not_verified",
    tool_calling: model.tool_call ? "supported" : "unsupported",
    streaming: output.includes("text") || output.includes("audio") ? "supported" : "not_verified",
    reasoning: model.reasoning ? "supported" : "unsupported",
  }];
}

function renderModels(models) {
  const lines = [
    "#:schema ./schema/models.schema.json",
    "# AUTHORITY for model facts (architecture doc §3/§4.1, \"one source per fact\").",
    "#   - canonical_id, upstream_name, context_window, max_output_tokens, cost,",
    "#     capabilities and tiers are defined HERE and nowhere else.",
    "#   - generated/config JSON files are deterministic caches of this file; never edit them.",
    "#   - operator selections (config/operator/models.example.toml) may only POINT at",
    "#     ids here and apply caps that are <= the limits below.",
    "#",
    "# MIGRATED from config/catalogs/canonical/canonical_models.json (8,874 canonical ids).",
    "#   - grouped by canonical provider prefix; one [[models]] block per id.",
    "#   - prices are USD per 1,000,000 tokens; cache_write = 0.0 means \"use the input",
    "#     rate\" (single documented policy), not \"free\". Missing canonical cache rates",
    "#     are normalised to 0.0; every present rate and every tier is kept verbatim.",
    "#   - 27 canonical prefixes have no endpoint metadata (e.g. openai, anthropic,",
    "#     openrouter, google, x-ai, vercel). Their `provider` remains the canonical",
    "#     prefix; no endpoint is fabricated for them.",
    "#   - 3 curated ids absent from the canonical catalog were folded into the",
    "#     aliases below (nemotron, nemotron-ultra, qwen local pointer).",
    "",
    "schema_version = 1",
    "",
  ];
  const groups = new Map();
  for (const model of models) {
    const prefix = model.id.split("/")[0];
    if (!groups.has(prefix)) groups.set(prefix, []);
    groups.get(prefix).push(model);
  }
  for (const prefix of [...groups.keys()].sort((a, b) => a.localeCompare(b))) {
    lines.push(`# --- provider: ${prefix} (${groups.get(prefix).length} models) ---`, "");
    const sorted = [...groups.get(prefix)].sort((a, b) => a.id.localeCompare(b.id));
    for (const model of sorted) {
      const cost = model.cost ?? {};
      lines.push(
        "[[models]]",
        `canonical_id = ${q(model.id)}`,
        `provider = ${q(prefix)}`,
        `upstream_name = ${q(model.id.split("/").slice(1).join("/"))}`,
        `display_name = ${q(model.name)}`,
        `context_window = ${number(model.limit?.context)}`,
        `max_output_tokens = ${number(model.limit?.output)}`,
        `tags = [${modelTags(model).map(q).join(", ")}]`,
        "enabled = true",
        "",
        "[models.cost_per_million]",
        `input = ${number(cost.input)}`,
        `output = ${number(cost.output)}`,
        `cache_read = ${number(cost.cache_read)}`,
        `cache_write = ${number(cost.cache_write)}`,
        "",
      );
      for (const state of capabilities(model)) {
        lines.push("[[models.capabilities]]");
        for (const [key, value] of Object.entries(state)) lines.push(`${key} = ${q(value)}`);
        lines.push("");
      }
      for (const tier of cost.tiers ?? []) {
        lines.push("[[models.tiers]]");
        for (const key of ["above_input_tokens", "input", "output", "cache_read", "cache_write"]) {
          if (Object.prototype.hasOwnProperty.call(tier, key)) lines.push(`${key} = ${number(tier[key])}`);
        }
        lines.push("");
      }
    }
  }
  lines.push(
    "# Global Phoenix-local aliases. Keys are unique and MUST NOT equal a canonical",
    "# id or a provider id; values must resolve to a canonical id above. Aliases are",
    "# NOT pricing identities — resolve to canonical_id before looking up prices.",
    "# The eight curated operator aliases are preserved; three targets that were",
    "# absent from the canonical catalog are re-pointed at canonical equivalents.",
    "[aliases]",
    'chat = "openai/gpt-4o-mini"',
    'chat-fast = "anthropic/claude-haiku-4.5"',
    'nemotron = "aihubmix/nemotron-3.5-lightning-free"',
    'nemotron-ultra = "aihubmix/nemotron-3-ultra-550b-a55b-free"',
    'premium = "openai/gpt-5-pro"',
    'reasoning = "openai/o3"',
    'sonnet = "anthropic/claude-sonnet-4.5"',
    'vision = "google/gemini-2.5-pro"',
    '"qwen/qwen3.8-27b" = "groq/qwen/qwen3.8-27b"',
    "",
  );
  return lines.join("\n");
}

function renderProviders(providers) {
  const lines = [
    "#:schema ./schema/providers.schema.json",
    "# AUTHORITY for provider identities (architecture doc §3/§4.2).",
    "#   - exactly ONE base_url per provider id (no /chat/completions suffix; wire",
    "#     protocol is the typed field, never encoded in a second URL);",
    "#   - api_key_env stores the NAME of an environment variable, never a value;",
    "#   - protocol variants are DISTINCT provider ids (zai / zai-coding-plan /",
    "#     zhipuai / zhipuai-coding-plan), so the old `zhipu` alias collision is gone;",
    "#   - extra_env lists additional env NAMES referenced by templated base URLs.",
    "#",
    "# MIGRATED from config/catalogs/canonical/provider_metadata.json (205 providers).",
    "#   - base_url comes from `api`, api_key_env from `env`, protocol from `npm`,",
    "#     with the `api` URL cross-checked for an /anthropic marker.",
    "#   - `ollama` is an alias of ollama-cloud only as a bridge for the tracked",
    "#     local operator template; no extra local endpoint is invented here.",
    "#",
    "# One env name may be shared only when declared in [shared_env] with the exact",
    "# list of provider ids that use it (I3).",
    "",
    "schema_version = 1",
    "",
  ];
  const byEnv = new Map();
  for (const provider of [...providers].sort((a, b) => a.id.localeCompare(b.id))) {
    const env = keyEnv(provider);
    if (env) byEnv.set(env, [...(byEnv.get(env) ?? []), provider.id]);
    const extraEnv = provider.env.filter((name) => name !== env);
    lines.push(
      "[[providers]]",
      `id = ${q(provider.id)}`,
      `display_name = ${q(provider.display_name)}`,
      `api = ${q(apiFamily(provider))}`,
      `wire_protocol = ${q(wireProtocol(provider))}`,
      `base_url = ${q(provider.api)}`,
      ...(env ? [`api_key_env = ${q(env)}`, 'auth_type = "api_key"'] : ['auth_type = "none"']),
      `aliases = [${(provider.id === "ollama-cloud" ? ["ollama"] : []).map(q).join(", ")}]`,
      ...(extraEnv.length ? [`extra_env = [${extraEnv.map(q).join(", ")}]`] : []),
      "enabled = true",
      "",
    );
  }
  lines.push("# Intentional shared credentials must be declared with the exact provider set.", "[shared_env]");
  for (const env of [...byEnv.keys()].sort((a, b) => a.localeCompare(b))) {
    if (byEnv.get(env).length < 2) continue;
    lines.push(`${env} = [${[...byEnv.get(env)].sort((a, b) => a.localeCompare(b)).map(q).join(", ")}]`);
  }
  lines.push("");
  return lines.join("\n");
}

const invokedDirectly = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) {
  const args = process.argv.slice(2);
  const positional = args.find((arg) => !arg.startsWith("--"));
  const root = positional ? path.resolve(positional) : SCRIPT_ROOT;
  try {
    const canonical = JSON.parse(fs.readFileSync(path.join(root, PATHS.canonicalModels), "utf8"));
    const models = Object.values(canonical);
    const providers = JSON.parse(fs.readFileSync(path.join(root, PATHS.canonicalProviders), "utf8"));
    const modelText = renderModels(models);
    const providerText = renderProviders(providers);
    fs.writeFileSync(path.join(root, PATHS.models), modelText, "utf8");
    fs.writeFileSync(path.join(root, PATHS.providers), providerText, "utf8");
    console.log(
      `migrated ${models.length} models (${new Set(models.map((m) => m.id.split("/")[0])).size} prefixes) ` +
        `and ${providers.length} providers into ${root}`,
    );
  } catch (error) {
    console.error(`migrate-canonical-model-config: ${error.message}`);
    process.exit(1);
  }
}
