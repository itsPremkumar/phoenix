import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { buildStatusReport, collectInventory, renderMarkdown, renderStatusMarkdown, sourceDeclarations, writeStatusArtifacts } from "./production-inventory.mjs";

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "phoenix-inventory-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const put = (path, text) => {
    const file = join(root, path);
    mkdirSync(join(file, ".."), { recursive: true });
    writeFileSync(file, text);
    return file;
  };
  const manifest = put("crates/kernel/phoenix-core/Cargo.toml", '[package]\nname = "phoenix-core"\nversion = "0.1.0"\n');
  put("crates/kernel/phoenix-core/src/lib.rs", 'pub trait Example {}\n#[test]\nfn checked() {}\n');
  put("crates/experimental/phoenix-brain-agent/Cargo.toml", '[package]\nname = "phoenix-brain-agent"\nversion = "0.1.0"\n');
  put("crates/experimental/phoenix-brain-agent/src/lib.rs", 'pub const ID: &str = "phoenix.brain.fixture";\n');
  put("frontend/package.json", JSON.stringify({ scripts: { test: "node --test src/lib/*.test.mjs" } }));
  put("frontend/src/lib/simple.test.mjs", "// fixture\n");
  put("frontend/src/lib/phoenix/phoenix.test.mjs", "// nested suite\n");
  put("frontend/node_modules/ignored.test.mjs", "// never scan installed dependencies\n");
  return {
    root, put,
    metadata: { workspace_members: ["core"], packages: [{ id: "core", name: "phoenix-core", manifest_path: manifest }] },
  };
}

test("validated metadata, not directory presence, determines workspace membership", (t) => {
  const data = fixture(t);
  const report = collectInventory(data);
  assert.equal(report.summary.workspace_packages, 1);
  assert.equal(report.summary.outside_workspace_packages, 1);
  const port = report.packages.find((item) => item.name === "phoenix-brain-agent");
  assert.equal(port.workspace, false);
  assert.equal(port.runtime_verified, false);
  assert.match(port.classification, /review required/);
  assert.equal(report.summary.production_ready, false);
  assert.throws(() => collectInventory({ root: data.root }), /metadata is required/);
});

test("comments and string contents cannot manufacture plugin or route declarations", () => {
  const source = `
// const ID: &str = "phoenix.fake.comment";
const EXAMPLE: &str = r#"PluginManifest::new("phoenix.fake.string", "1"); .route("/api/fake", get(fake))"#;
pub const ID: &str = "phoenix.actual";
fn router() { Router::new().route("/api/real/{id}", get(read).post(create)); }
pub trait RealContract: Send + Sync {}
#[tokio::test]
async fn actual_test() {}
`;
  const report = sourceDeclarations(source);
  assert.deepEqual(report.plugins.map((item) => item.id), ["phoenix.actual"]);
  assert.deepEqual(report.routes.map((item) => item.path), ["/api/real/{id}"]);
  assert.deepEqual(report.routes[0].methods, ["get", "post"]);
  assert.equal(report.interfaces[0].name, "RealContract");
  assert.equal(report.test_declarations, 1);
});

test("nested frontend suites are explicitly outside the existing default test glob", (t) => {
  const report = collectInventory(fixture(t));
  assert.equal(report.frontend.tests.length, 2);
  assert.equal(report.summary.frontend_tests_outside_default_glob, 1);
  assert.equal(report.frontend.tests.find((item) => item.file.includes("phoenix/")).in_default_test_glob, false);
  assert.match(renderMarkdown(report), /no — run explicitly/);
});

test("an unrecognized frontend discovery command stays unknown, not fully covered", (t) => {
  const data = fixture(t);
  data.put("frontend/package.json", JSON.stringify({ scripts: { test: "some-other-runner" } }));
  const report = collectInventory(data);
  assert.equal(report.summary.frontend_tests_outside_default_glob, null);
  assert.ok(report.frontend.tests.every((item) => item.in_default_test_glob === null));
});

test("oversized source is reported as skipped and never claimed inspected", (t) => {
  const data = fixture(t);
  data.put("crates/kernel/phoenix-core/src/large.rs", "x".repeat(2048));
  const report = collectInventory({ ...data, maximumSourceBytes: 1024 });
  assert.ok(report.skipped_paths.some((item) => item.path.endsWith("large.rs")));
  assert.equal(report.summary.rust_files_inspected, 2);
  assert.equal(report.summary.production_ready, false);
});

test("reports contain evidence locations, not unrelated source literals or secrets", (t) => {
  const data = fixture(t);
  data.put("crates/kernel/phoenix-core/src/private.rs", 'const TEST_SECRET: &str = "do-not-publish-this-value";\n');
  const report = collectInventory(data);
  const json = JSON.stringify(report);
  assert.doesNotMatch(json, /do-not-publish-this-value/);
  assert.match(json, /Real|Example/);
  assert.equal(report.rust_source_fingerprint.length, 64);
  assert.equal(collectInventory(data).rust_source_fingerprint, report.rust_source_fingerprint);
});

test("external metadata manifests are not read or presented as inspected local source", (t) => {
  const data = fixture(t);
  data.metadata.packages.push({ id: "external", name: "external", manifest_path: join(data.root, "..", "external", "Cargo.toml") });
  data.metadata.workspace_members.push("external");
  const report = collectInventory(data);
  const external = report.packages.find((item) => item.name === "external");
  assert.equal(external.manifest, "[outside repository]");
  assert.equal(external.source_files, 0);
  assert.equal(external.coverage, "external source not read");
});

test("frontend and build-input edits invalidate the verification input fingerprint", (t) => {
  const data = fixture(t);
  const before = collectInventory(data);
  data.put("frontend/src/example.ts", "export const changed = true;\n");
  const afterFrontend = collectInventory(data);
  assert.equal(before.rust_source_fingerprint, afterFrontend.rust_source_fingerprint);
  assert.notEqual(before.verification_input_fingerprint, afterFrontend.verification_input_fingerprint);
  data.put("Cargo.toml", "[workspace]\nresolver = '2'\n");
  assert.notEqual(afterFrontend.verification_input_fingerprint, collectInventory(data).verification_input_fingerprint);
});

test("build configuration, frontend locks, and bundled prompt edits invalidate evidence", (t) => {
  const data = fixture(t);
  let previous = collectInventory(data).verification_input_fingerprint;
  for (const [path, text] of [
    [".cargo/config.toml", "[profile.test]\ndebug = 0\n"],
    ["rust-toolchain.toml", "[toolchain]\nchannel = 'stable'\n"],
    ["frontend/pnpm-lock.yaml", "lockfileVersion: '9.0'\n"],
    ["crates/experimental/phoenix-brain-agent/docs/prompt.md", "Changed bundled context\n"],
  ]) {
    data.put(path, text);
    const current = collectInventory(data).verification_input_fingerprint;
    assert.notEqual(previous, current, path);
    previous = current;
  }
});

const BOM = "\uFEFF";

function statusFixture(t) {
  const root = mkdtempSync(join(tmpdir(), "phoenix-status-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const put = (path, text) => {
    const file = join(root, path);
    mkdirSync(join(file, ".."), { recursive: true });
    writeFileSync(file, text);
    return file;
  };
  put("config/qa/plugin-reachability.json", BOM + JSON.stringify({
    summary: { plugin_definitions: 85, registered_plugins: 18, reachable_plugins: 13, unreachable_plugins: 12,
      library_only_plugins: 57, family_template_plugins: 3, unresolved_registrations: 12 },
    governance: { unresolved_sites: Array.from({ length: 12 }, () => ({})) },
    unresolved_registration_sites: Array.from({ length: 12 }, () => "site"),
  }));
  put("config/qa/plugin-format-ledger.json", BOM + JSON.stringify({ summary: { plugin_definitions: 85,
    snapshot_items: 160, baseline_items: 160, removed_items: 0, failures: 2 } }));
  put("config/qa/mirror-manifest.json", BOM + JSON.stringify({ summary: { mirror_files: 573, owned_mirrors: 52,
    at_risk_mirrors: 10, triage_counts: { M1: 480, M2: 0, M3: 11, M4: 68, M5: 14 } } }));
  put("config/qa/delete-gate-check-all.json", BOM + JSON.stringify({ candidates: 7, failed_candidates: 3, results: [1, 2, 3, 4, 5, 6, 7] }));
  put("config/qa/endpoint-manifest.json", JSON.stringify({ total: 839, endpoints: Array.from({ length: 839 }, () => ({})) }));
  put("config/qa/baseline-get.json", JSON.stringify({ total: 322, results: Array.from({ length: 322 }, () => ({})) }));
  return { root, put };
}

test("UTF-8 BOM reports parse without parse_error and yield real counts and fresh hashes", (t) => {
  const { root } = statusFixture(t);
  const status = buildStatusReport(null, root, "2026-01-01T00:00:00.000Z");
  assert.equal(status.generated_utc, "2026-01-01T00:00:00.000Z");
  assert.ok(Object.values(status.gates).every((gate) => gate.present && gate.parse_error === null));
  assert.equal(status.summary.plugin_definitions, 85);
  assert.equal(status.summary.reachable_plugins, 13);
  assert.equal(status.summary.unreachable_plugins, 12);
  assert.equal(status.summary.unresolved_plugins, 12);
  assert.equal(status.summary.plugin_format_failures, 2);
  assert.equal(status.summary.mirror_manifest_at_risk, 10);
  assert.equal(status.summary.mirror_manifest_triaged, 573);
  assert.equal(status.summary.delete_gate_candidates, 7);
  assert.equal(status.summary.delete_gate_failed_candidates, 3);
  assert.equal(status.summary.endpoint_count, 839);
  assert.equal(status.summary.workspace_packages, null);
  for (const [name, gate] of Object.entries(status.gates)) {
    const expected = createHash("sha256").update(readFileSync(join(root, gate.path))).digest("hex");
    assert.equal(gate.sha256, expected, name);
    assert.equal(status.source_hashes.machine_reports[name], expected, name);
  }
  // Cargo-derived fingerprints are absent, not silently zero in fallback mode.
  assert.equal(status.source_hashes.rust_source_fingerprint, null);
});

test("report edits invalidate only the changed report hash; no stale hash is cached", (t) => {
  const { root, put } = statusFixture(t);
  const before = buildStatusReport(null, root, "2026-01-01T00:00:00.000Z");
  put("config/qa/mirror-manifest.json", BOM + JSON.stringify({ summary: { mirror_files: 574, owned_mirrors: 52,
    at_risk_mirrors: 11, triage_counts: { M1: 480, M3: 11, M4: 68, M5: 14 } } }));
  const after = buildStatusReport(null, root, "2026-01-02T00:00:00.000Z");
  assert.equal(after.generated_utc, "2026-01-02T00:00:00.000Z");
  assert.notEqual(after.gates.mirror_manifest.sha256, before.gates.mirror_manifest.sha256);
  assert.equal(after.gates.plugin_reachability.sha256, before.gates.plugin_reachability.sha256);
  assert.equal(after.summary.mirror_manifest_at_risk, 11);
  assert.equal(after.summary.mirror_manifest_triaged, 573);
});

test("generated STATUS.md is byte-equal to renderStatusMarkdown(status.json)", (t) => {
  const { root } = statusFixture(t);
  const status = buildStatusReport(null, root, "2026-01-01T00:00:00.000Z");
  writeStatusArtifacts(status, root);
  const onDisk = JSON.parse(readFileSync(join(root, "config/qa/status.json"), "utf8"));
  assert.deepEqual(onDisk, status);
  assert.equal(readFileSync(join(root, "docs/STATUS.md"), "utf8"), `${renderStatusMarkdown(onDisk)}\n`);
});
