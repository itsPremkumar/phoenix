import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

test("fuzz smoke workflow runs bounded cargo-fuzz target on schedule/dispatch", () => {
  const wf = fs.readFileSync(".github/workflows/fuzz.yml", "utf8");
  assert.match(wf, /^name:\s*Fuzz smoke/m);
  assert.match(wf, /workflow_dispatch:/);
  assert.match(wf, /schedule:/);
  assert.doesNotMatch(wf, /^\s+pull_request:/m);
  assert.match(wf, /cargo\s+install\s+cargo-fuzz/);
  assert.match(wf, /cargo\s+\+nightly\s+fuzz\s+run\s+config_parse\s+--\s+-max_total_time=30/);
  assert.match(wf, /actions\/upload-artifact@/);
  assert.match(wf, /fuzz\/artifacts\/config_parse\//);
});

test("config_parse fuzz target exists and uses real config schema boundary", () => {
  const cargo = fs.readFileSync("fuzz/Cargo.toml", "utf8");
  const target = fs.readFileSync("fuzz/fuzz_targets/config_parse.rs", "utf8");
  const readme = fs.readFileSync("fuzz/README.md", "utf8");
  assert.match(cargo, /name\s*=\s*"config_parse"/);
  assert.match(cargo, /phoenix-model-config/);
  assert.match(cargo, /libfuzzer-sys/);
  assert.match(target, /fuzz_target!\s*\(\s*\|data:\s*&\[u8\]\|/);
  assert.match(target, /ModelsConfig/);
  assert.match(target, /ProvidersConfig/);
  assert.match(target, /OperatorConfig/);
  assert.match(target, /toml::from_str/);
  assert.doesNotMatch(target, /\bunsafe\b/);
  assert.match(readme, /config_parse/);
  assert.match(readme, /max_total_time=30/);
});
