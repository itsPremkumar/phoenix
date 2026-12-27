import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { checkModelConfig } from "../../scripts/check-model-config.mjs";
import {
  PATHS,
  SPEC,
  generateModelConfig,
  parseToml,
  stableStringify,
} from "../../scripts/generate-model-config.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const GENERATOR = path.join(REPO_ROOT, "scripts/generate-model-config.mjs");
const GATE = path.join(REPO_ROOT, "scripts/check-model-config.mjs");

function fixture(t) {
  const parent = process.env.LOCALAPPDATA
    ? path.join(process.env.LOCALAPPDATA, "Temp/opencode")
    : path.join(tmpdir(), "opencode");
  fs.mkdirSync(parent, { recursive: true });
  const root = fs.mkdtempSync(path.join(parent, "phoenix-model-config-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  for (const rel of [PATHS.models, PATHS.providers, PATHS.operator, PATHS.ledger,
    ".env.example", "config/secrets.example.env"]) {
    const target = path.join(root, rel);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.copyFileSync(path.join(REPO_ROOT, rel), target);
  }
  generateModelConfig(root, { quiet: true });
  return root;
}

function gate(root) {
  return checkModelConfig(root, { quiet: true });
}

function hasCode(result, code) {
  return result.issues.some((issue) => issue.code === code);
}

function replaceIn(root, rel, from, to) {
  const file = path.join(root, rel);
  const text = fs.readFileSync(file, "utf8").replace(/\r\n?/g, "\n");
  assert.ok(text.includes(from), `fixture ${rel} does not contain ${JSON.stringify(from)}`);
  fs.writeFileSync(file, text.replace(from, to));
}

function appendTo(root, rel, addition) {
  const file = path.join(root, rel);
  const text = fs.readFileSync(file, "utf8").replace(/\r\n?/g, "\n");
  fs.writeFileSync(file, text + addition);
}

function removeFirstBlock(root, rel, header) {
  const file = path.join(root, rel);
  const text = fs.readFileSync(file, "utf8").replace(/\r\n?/g, "\n");
  const marker = `\n${header}\n`;
  const start = text.indexOf(marker);
  assert.ok(start >= 0, `fixture ${rel} has no ${header} block`);
  const next = text.indexOf(marker, start + marker.length);
  assert.ok(next > start, `fixture ${rel} has fewer than two ${header} blocks`);
  fs.writeFileSync(file, text.slice(0, start) + text.slice(next));
}

test("the gate accepts the tracked authorities and generated artifacts", (t) => {
  const result = gate(fixture(t));
  assert.deepEqual(result.issues, []);
  assert.equal(result.failed, 0);
  assert.equal(result.passed, 10);
});

test("the gate enforces the exact authority counts from the spec", (t) => {
  const root = fixture(t);
  const manifest = JSON.parse(fs.readFileSync(path.join(root, PATHS.manifest), "utf8"));
  // Derive from the single spec instead of duplicating the count here: the
  // provider authority grew from 205 to 232 when the canonical-prefix gap
  // was closed, and a hardcoded literal silently broke CI.
  assert.equal(manifest.outputs[PATHS.catalog].model_count, SPEC.counts.models);
  assert.equal(manifest.outputs[PATHS.catalog].provider_count, SPEC.counts.providers);
  assert.equal(manifest.outputs[PATHS.pricing].model_count, SPEC.counts.models);

  const shortModels = fixture(t);
  removeFirstBlock(shortModels, PATHS.models, "[[models]]");
  assert.ok(hasCode(gate(shortModels), "E_COUNT_MISMATCH"));

  const shortProviders = fixture(t);
  removeFirstBlock(shortProviders, PATHS.providers, "[[providers]]");
  assert.ok(hasCode(gate(shortProviders), "E_COUNT_MISMATCH"));
});

test("the generator is byte-reproducible and --check reports no drift", (t) => {
  const root = fixture(t);
  const first = generateModelConfig(root, { check: true, quiet: true });
  assert.deepEqual(first.drift, []);
  const before = fs.readFileSync(path.join(root, PATHS.catalog), "utf8");
  generateModelConfig(root, { quiet: true });
  assert.equal(fs.readFileSync(path.join(root, PATHS.catalog), "utf8"), before);
  assert.deepEqual(generateModelConfig(root, { check: true, quiet: true }).drift, []);
  const cli = spawnSync(process.execPath, [GENERATOR, "--check", root], { encoding: "utf8" });
  assert.equal(cli.status, 0, cli.stderr);
});

test("I1 negative control: duplicate canonical id", (t) => {
  const root = fixture(t);
  replaceIn(root, PATHS.models, 'canonical_id = "openai/o3"', 'canonical_id = "openai/gpt-4o-mini"');
  assert.ok(hasCode(gate(root), "E_MODEL_DUP_ID"));
});

test("I2 negative control: two base URLs and a request-path suffix", (t) => {
  const root = fixture(t);
  replaceIn(
    root,
    PATHS.providers,
    'base_url = "https://api.z.ai/api/paas/v4"',
    'base_url = "https://api.z.ai/api/paas/v4"\nbase_url = "https://api.z.ai/api/paas/v2"',
  );
  assert.ok(hasCode(gate(root), "E_PROVIDER_MULTI_URL"));

  const suffixRoot = fixture(t);
  replaceIn(
    suffixRoot,
    PATHS.providers,
    'base_url = "https://api.z.ai/api/paas/v4"',
    'base_url = "https://api.z.ai/api/paas/v4/chat/completions"',
  );
  assert.ok(hasCode(gate(suffixRoot), "E_PROVIDER_MULTI_URL"));
});

test("I3 negative control: malformed env name and undeclared shared env", (t) => {
  const root = fixture(t);
  replaceIn(root, PATHS.providers, 'api_key_env = "302AI_API_KEY"', 'api_key_env = "openrouter-key"');
  assert.ok(hasCode(gate(root), "E_ENV_KEY_SHAPE"));

  const sharedRoot = fixture(t);
  replaceIn(sharedRoot, PATHS.providers, 'api_key_env = "302AI_API_KEY"', 'api_key_env = "ZHIPU_API_KEY"');
  assert.ok(hasCode(gate(sharedRoot), "E_ENV_KEY_SHAPE"));
});

test("I4 negative control: unresolved eval_model and duplicate default_model", (t) => {
  const root = fixture(t);
  replaceIn(root, PATHS.operator, 'default_model = "chat"', 'default_model = "chat"\neval_model = "no-such-model"');
  assert.ok(hasCode(gate(root), "E_DEFAULT_UNRESOLVED"));

  const duplicateRoot = fixture(t);
  replaceIn(duplicateRoot, PATHS.operator, 'default_model = "chat"', 'default_model = "chat"\ndefault_model = "chat"');
  assert.ok(hasCode(gate(duplicateRoot), "E_DEFAULT_UNRESOLVED"));
});

test("I5 negative control: literal secret in config and non-blank .env template", (t) => {
  const root = fixture(t);
  appendTo(root, PATHS.providers, '\napi_key = "sk-abcdefghijklmnopqrstuvwxyz"\n');
  assert.ok(hasCode(gate(root), "E_ENV_VALUE"));

  const envRoot = fixture(t);
  fs.writeFileSync(path.join(envRoot, ".env.example"), "OPENROUTER_API_KEY=sk-live-abc123def456\n");
  assert.ok(hasCode(gate(envRoot), "E_ENV_VALUE"));
});

test("I5 env template has one canonical owner and a pointer-only compatibility path", (t) => {
  const canonical = fixture(t);
  appendTo(canonical, ".env.example", "NEWPROVIDER_API_KEY=\n");
  assert.equal(hasCode(gate(canonical), "E_ENV_TEMPLATE_POINTER"), false, "the canonical template can add a key without a second edit");

  const duplicate = fixture(t);
  appendTo(duplicate, "config/secrets.example.env", "LEGACY_API_KEY=\n");
  assert.ok(hasCode(gate(duplicate), "E_ENV_TEMPLATE_POINTER"), "the compatibility path must not contain another key list");

  const providerCopy = fixture(t);
  appendTo(providerCopy, ".env.example", "OPENAI_API_KEY=\n");
  assert.ok(hasCode(gate(providerCopy), "E_ENV_TEMPLATE_POINTER"), "provider credential names must stay in providers.toml");
});

test("operator template contains choices and lets runtime defaults inherit", () => {
  const operator = parseToml(
    fs.readFileSync(path.join(REPO_ROOT, PATHS.operator), "utf8"),
    PATHS.operator,
  );
  assert.equal(operator.defaults.default_provider, "openai");
  for (const key of ["timeout_ms", "max_retries", "retry_base_delay_ms", "retry_max_delay_ms"]) {
    assert.equal(Object.hasOwn(operator.defaults, key), false, `${key} inherits the service default`);
  }
  assert.equal(operator.profiles.default.default_model, "chat");
  assert.equal(Object.hasOwn(operator.profiles.default, "eval_model"), false);
  assert.equal(operator.profiles.default.models.fast.canonical_id, "chat");
});

test("I6 negative control: drifted generated artifact fails gate and --check CLI", (t) => {
  const root = fixture(t);
  const file = path.join(root, PATHS.pricing);
  fs.writeFileSync(file, fs.readFileSync(file, "utf8").replace('"input": 1', '"input": 99'));
  assert.ok(hasCode(gate(root), "E_HASH_MISMATCH"));
  const cli = spawnSync(process.execPath, [GENERATOR, "--check", root], { encoding: "utf8" });
  assert.equal(cli.status, 1);
  assert.match(cli.stderr, /DRIFT/);
});

test("I7 negative control: embedded TOML and build.rs catalog generation", (t) => {
  const root = fixture(t);
  const source = path.join(root, "crates/demo/src/lib.rs");
  fs.mkdirSync(path.dirname(source), { recursive: true });
  // Built in pieces so this test file is not itself flagged by the I7 scanner.
  const embed = ["include_", "str!(", '"../../../config/models.toml");'].join("");
  fs.writeFileSync(source, `pub const X: &str = ${embed}\n`);
  assert.ok(hasCode(gate(root), "E_EMBEDDED_CONFIG"));

  const buildRoot = fixture(t);
  const build = path.join(buildRoot, "crates/demo/build.rs");
  fs.mkdirSync(path.dirname(build), { recursive: true });
  fs.writeFileSync(build, 'fn main() { let _ = "config/generated/model-catalog.json"; }\n');
  assert.ok(hasCode(gate(buildRoot), "E_EMBEDDED_CONFIG"));
});

test("I8 negative control: cap over canonical and alias/id collision", (t) => {
  const root = fixture(t);
  replaceIn(root, PATHS.operator, "max_output_tokens_cap = 512", "max_output_tokens_cap = 99999");
  assert.ok(hasCode(gate(root), "E_CAP_OVER_CAP"));

  const aliasRoot = fixture(t);
  replaceIn(aliasRoot, PATHS.models, '[aliases]\nchat = "openai/gpt-4o-mini"', '[aliases]\nzai = "openai/gpt-4o-mini"\nchat = "openai/gpt-4o-mini"');
  assert.ok(hasCode(gate(aliasRoot), "E_ALIAS_COLLISION"));
});

test("I8 negative control: context_window_cap over canonical context_window", (t) => {
  const root = fixture(t);
  replaceIn(
    root,
    PATHS.operator,
    "max_output_tokens_cap = 512",
    "max_output_tokens_cap = 512\ncontext_window_cap = 999999",
  );
  assert.ok(
    hasCode(gate(root), "E_CAP_OVER_CAP"),
    "an operator context_window_cap above the canonical context_window must fail I8",
  );
});

test("I9 negative control: prices in operator config and families in generated pricing", (t) => {
  const root = fixture(t);
  replaceIn(root, PATHS.operator, "[defaults.budget]", "input_per_million = 0.15\n\n[defaults.budget]");
  assert.ok(hasCode(gate(root), "E_SUBSTRING_PRICING"));

  const pricingRoot = fixture(t);
  const file = path.join(pricingRoot, PATHS.pricing);
  fs.writeFileSync(file, fs.readFileSync(file, "utf8").replace("{\n", '{\n  "families": [],\n'));
  assert.ok(hasCode(gate(pricingRoot), "E_SUBSTRING_PRICING"));
});

test("I10 negative control: unexplained removal in the plugin-format ledger", (t) => {
  const root = fixture(t);
  const file = path.join(root, PATHS.ledger);
  const ledger = JSON.parse(fs.readFileSync(file, "utf8").replace(/^\uFEFF/, ""));
  ledger.removed.push({ kind: "plugin_id", value: "phoenix.removed.without.migration" });
  ledger.summary.removed_items = ledger.removed.length;
  fs.writeFileSync(file, stableStringify(ledger));
  assert.ok(hasCode(gate(root), "E_PLUGIN_FORMAT"));
});

test("I10 negative control: missing plugin-format ledger fails instead of skipping", (t) => {
  const root = fixture(t);
  fs.rmSync(path.join(root, PATHS.ledger));
  const result = gate(root);
  assert.ok(
    hasCode(result, "E_PLUGIN_FORMAT"),
    "a missing plugin-format ledger must be an error, not a skipped check",
  );
});

test("the gate CLI exits 1 with an error code on a failing tree", (t) => {
  const root = fixture(t);
  replaceIn(root, PATHS.operator, 'default_model = "chat"', 'default_model = "missing"');
  const cli = spawnSync(process.execPath, [GATE, root], { encoding: "utf8" });
  assert.equal(cli.status, 1);
  assert.match(cli.stderr, /E_DEFAULT_UNRESOLVED/);
});

test("the strict TOML parser rejects duplicate keys and reads arrays/tables", () => {
  const doc = parseToml(
    'schema_version = 1\n[[items]]\nname = "a"\ntags = ["x", "y"]\nopt = { enabled = true }\n[[items]]\nname = "b"\n',
    "sample.toml",
  );
  assert.deepEqual(doc.items, [
    { name: "a", tags: ["x", "y"], opt: { enabled: true } },
    { name: "b" },
  ]);
  assert.throws(() => parseToml('a = 1\na = 2\n', "dupe.toml"), /duplicate key a/);
});

test("the spec registry is complete: every code declares at least one engine", () => {
  assert.equal(SPEC.schema_version, 1);
  // The original 30 codes are retained; E_ALIAS_COLLISION and
  // E_ENV_TEMPLATE_POINTER are governed by the invariant registry.
  assert.equal(SPEC.codes.length, 32);
  const byCode = new Map();
  for (const rule of SPEC.codes) {
    assert.ok(typeof rule.code === "string" && rule.code, "registry code must be a non-empty string");
    assert.ok(!byCode.has(rule.code), `registry repeats code ${rule.code}`);
    byCode.set(rule.code, rule);
    assert.ok(rule.invariant, `${rule.code} has no invariant`);
    assert.ok(
      Array.isArray(rule.engines) && rule.engines.length >= 1,
      `${rule.code} must declare at least one engine`,
    );
    assert.ok(rule.engines.every((engine) => engine === "js" || engine === "rust"), `${rule.code} has an unknown engine`);
    assert.ok(rule.severity === "error" || rule.severity === "warning", `${rule.code} has no valid severity`);
    assert.ok(rule.message, `${rule.code} has no message`);
  }
  for (const token of [
    "env_name",
    "provider_id",
    "capability_state",
    "secret_prefixes",
    "pricing_rule_tokens",
    "operator_price_tokens",
  ]) {
    assert.ok(SPEC.patterns[token], `registry is missing patterns.${token}`);
  }
  assert.ok(byCode.has("E_PRICE_KEY_COLLISION"));
});

test("the spec registry covers every emitted code with matching engine ownership", () => {
  const jsSource = fs.readFileSync(
    path.join(REPO_ROOT, "scripts/model-config/check-model-config.mjs"),
    "utf8",
  );
  const rustSource = fs.readFileSync(
    path.join(REPO_ROOT, "crates/contracts/phoenix-model-config/src/validate.rs"),
    "utf8",
  );
  // Read emitters from the source of each engine: `add()`/`code:` call sites in
  // the JS gate, string literals in the Rust validator's production section
  // (including codes passed to check_reference). Test-only code is excluded.
  const emitted = {
    js: new Set([
      ...[...jsSource.matchAll(/add\(\s*"(E_[A-Z_]+)"/g)].map((match) => match[1]),
      ...[...jsSource.matchAll(/code:\s*"(E_[A-Z_]+)"/g)].map((match) => match[1]),
    ]),
    rust: new Set(
      [...rustSource.split("#[cfg(test)]")[0].matchAll(/"(E_[A-Z_]+)"/g)].map((match) => match[1]),
    ),
  };
  for (const [engine, codes] of Object.entries(emitted)) {
    for (const code of codes) {
      const rule = SPEC.codes.find((entry) => entry.code === code);
      assert.ok(rule, `${engine} emits ${code}, which is absent from the spec registry`);
      assert.ok(
        rule.engines.includes(engine),
        `${code} is emitted by ${engine} but declares only [${rule.engines.join(", ")}]`,
      );
    }
  }
  for (const rule of SPEC.codes) {
    const actual = Object.entries(emitted)
      .filter(([, codes]) => codes.has(rule.code))
      .map(([engine]) => engine)
      .sort();
    assert.deepEqual(
      actual,
      [...rule.engines].sort(),
      `${rule.code} engine coverage drifted from the spec registry`,
    );
  }
});

test("the spec accepts a leading-digit env name: 302AI_API_KEY", (t) => {
  const root = fixture(t);
  assert.equal(SPEC.decisions.env_first_digit_allowed, true);
  assert.ok(new RegExp(SPEC.patterns.env_name).test("302AI_API_KEY"));
  assert.match(fs.readFileSync(path.join(root, PATHS.providers), "utf8"), /api_key_env = "302AI_API_KEY"/);
  const result = gate(root);
  assert.ok(!hasCode(result, "E_ENV_KEY_SHAPE"), "302AI_API_KEY must not be rejected as an env name");
  assert.equal(result.failed, 0);
});

test("the spec accepts the canonical-prefix model provider policy", (t) => {
  const root = fixture(t);
  assert.equal(SPEC.decisions.model_provider_canonical_prefix_policy, true);
  const doc = parseToml(fs.readFileSync(path.join(root, PATHS.models), "utf8"), PATHS.models);
  assert.ok(doc.models.length > 0);
  for (const model of doc.models) {
    assert.equal(
      model.provider,
      model.canonical_id.split("/")[0],
      `${model.canonical_id}.provider must be its canonical prefix`,
    );
  }
  const result = gate(root);
  assert.ok(!hasCode(result, "E_CAP_OVER_CAP"), "canonical-prefix providers must not be rejected");
  assert.equal(result.failed, 0);
});

test("E_PRICE_KEY_COLLISION is advisory by default and reports both ids and rates", (t) => {
  const root = fixture(t);
  const result = gate(root);
  assert.deepEqual(result.issues, []);
  assert.equal(result.failed, 0);
  assert.ok(result.warnings.length >= 1, "collisions must be reported");
  const text = result.warnings.map((warning) => warning.message).join(" ");
  for (const warning of result.warnings) {
    assert.equal(warning.code, "E_PRICE_KEY_COLLISION");
    assert.equal(warning.file, PATHS.pricing);
    assert.match(warning.message, /-> \{.*"input":/);
  }
  assert.match(text, /moark\/DeepSeek-V4-Flash/);
  assert.match(text, /moark\/deepseek-v4-flash/);
  assert.match(text, /0\.5/);
  assert.match(text, /0\.15/);

  // Operator sign-off opts in to enforcement; the default must stay non-blocking.
  const enforced = checkModelConfig(root, { quiet: true, enforcePriceCollision: true });
  assert.ok(hasCode(enforced, "E_PRICE_KEY_COLLISION"));
  assert.ok(enforced.failed > 0);
});
