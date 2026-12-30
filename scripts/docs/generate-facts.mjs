#!/usr/bin/env node
/**
 * Generate (or check) docs/PROJECT_FACTS.json from repository sources.
 *
 * Usage:
 *   node scripts/docs/generate-facts.mjs           # rewrite the facts file
 *   node scripts/docs/generate-facts.mjs --check   # fail if any generated field drifts
 *
 * What is generated (recomputed here, so it cannot silently drift):
 *   - toolchain (from config/versions.json)
 *   - database.client_pin (root Cargo.toml) and database.schema (migrations)
 *   - workspace crate/member counts (Git-index files + root Cargo.toml members list)
 *     except workspace.effective_members, which requires `cargo metadata`
 *   - plugins (qa/plugin-reachability.json)
 *   - models/providers (config/models.toml, config/providers.toml)
 *   - endpoints (qa/endpoint-manifest.json, crates/hosts route registrations)
 *   - current_version, production_ready, release_gates_open,
 *     last_verified_commit (config/versions.json, qa/status.json)
 *
 * What is preserved as written (not recomputed): project identity, license,
 * database engine/deployment/endpoint/namespace, frontend facts,
 * supported platforms/protocols, interfaces, release_status,
 * count_semantics and notes.
 *
 * The file is not hand-edited: run this script instead.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { listTrackedFiles } from './tracked-files.mjs';
import { walkFiles } from '../lib/fs-walk.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const OUT = path.join(ROOT, 'docs', 'PROJECT_FACTS.json');
const CHECK = process.argv.includes('--check');
const trackedFiles = listTrackedFiles(ROOT);

const read = (rel) => fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/^\uFEFF/, '');
const exists = (rel) => fs.existsSync(path.join(ROOT, rel));

function walkTrackedFiles(dir, extensions) {
  return walkFiles(ROOT, 'ci-gate', {
    subdir: dir,
    maxDepth: Infinity,
    excludedDirs: [],
    extensions,
    includeSymlinkEntries: true,
    pathFilter: (rel) => trackedFiles.has(rel),
  }).map((file) => path.relative(ROOT, file).split(path.sep).join('/'));
}

const countMatches = (text, re) => [...text.matchAll(re)].length;
const manifests = walkTrackedFiles('crates', ['Cargo.toml']);
const vendored = manifests.filter((p) => p.includes('/vendor/'));
const migrations = fs.readdirSync(path.join(ROOT, 'crates/platform/storage/phoenix-storage-schema/migrations'))
  .filter((f) => f.endsWith('.surql'));
const migrationText = migrations
  .map((f) => read(`crates/platform/storage/phoenix-storage-schema/migrations/${f}`))
  .join('\n');
// Comments are stripped before counting index kinds, so prose about an index
// is never mistaken for an index definition.
const migrationCode = migrationText.split(/\r?\n/).filter((l) => !l.trim().startsWith('--')).join('\n');

const versions = JSON.parse(read('config/versions.json'));
const cargoToml = read('Cargo.toml');
const pinMatch = cargoToml.match(/surrealdb\s*=\s*\{\s*version\s*=\s*"(=[^"]+)"/);
if (!pinMatch) throw new Error('Could not find the surrealdb pin in Cargo.toml');
const membersMatch = cargoToml.match(/(?:^|\n)members\s*=\s*\[([\s\S]*?)\]/);
if (!membersMatch) throw new Error('Could not find [workspace] members in Cargo.toml');
const explicitMembers = [...membersMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

const modelLines = read('config/models.toml').split(/\r?\n/);
const modelIds = modelLines
  .map((l) => l.match(/^\s*canonical_id\s*=\s*"([^"]+)"/))
  .filter(Boolean)
  .map((m) => m[1]);
const providerLines = read('config/providers.toml').split(/\r?\n/);
const providerIds = providerLines
  .map((l) => l.match(/^id\s*=\s*"([^"]+)"/))
  .filter(Boolean)
  .map((m) => m[1]);

const hostSources = walkTrackedFiles('crates/hosts', ['.rs']);
const routePaths = new Set();
for (const file of hostSources) {
  const text = read(file);
  for (const m of text.matchAll(/\.route\(\s*(?:axum::routing::[a-z]+\(\s*)?"([^"]+)"/g)) routePaths.add(m[1]);
}

const reachability = JSON.parse(read('qa/plugin-reachability.json')).summary;
const endpointManifest = JSON.parse(read('qa/endpoint-manifest.json'));
const qaStatus = JSON.parse(read('qa/status.json'));
const current = JSON.parse(fs.readFileSync(OUT, 'utf8'));

const next = structuredClone(current);
const { phoenix: productVersion } = versions;
// Fixed key order keeps --check byte-stable; add new pins here and in the facts file.
next.toolchain = {
  rust: versions.rust,
  node: versions.node,
  bun: versions.bun,
  surrealdb: versions.surrealdb,
  authority: 'config/versions.json',
};
next.database.client_pin = pinMatch[1];
next.database.schema = {
  migration_files: migrations.length,
  latest_migration_version: Math.max(...migrations.map((f) => Number.parseInt(f, 10))),
  unique_table_names: new Set(
    [...migrationText.matchAll(/DEFINE TABLE(?: OVERWRITE)? (?:IF NOT EXISTS )?([A-Za-z0-9_]+)/gi)].map((m) => m[1]),
  ).size,
  hnsw_indexes: countMatches(migrationCode, /\bHNSW\b/g),
  diskann_indexes: countMatches(migrationCode, /\bDISKANN\b/g),
  fulltext_indexes: countMatches(migrationCode, /\bFULLTEXT\b/g),
  embedding_dimension: Number(read('crates/platform/storage/phoenix-storage-schema/src/schema/mod.rs').match(/EMBEDDING_DIMENSION[^=]*=\s*(\d+)/)?.[1] ?? 0),
};
next.workspace = {
  ...current.workspace,
  crate_manifests_under_crates: manifests.length,
  phoenix_crates: manifests.length - vendored.length,
  vendored_crates: vendored.length,
  explicit_members: explicitMembers.length,
  kernel_crates: manifests.filter((p) => p.startsWith('crates/kernel/')).length,
  contracts_crates: manifests.filter((p) => p.startsWith('crates/contracts/')).length,
  platform_crates: manifests.filter((p) => p.startsWith('crates/platform/')).length,
  storage_crates: manifests.filter((p) => p.startsWith('crates/platform/storage/')).length,
  host_crates: manifests.filter((p) => p.startsWith('crates/hosts/')).length,
  plugin_crates: manifests.filter((p) => p.startsWith('crates/plugins/') && !p.includes('/vendor/')).length,
};
next.plugins = {
  ...current.plugins,
  definitions: reachability.plugin_definitions,
  registered: reachability.registered_plugins,
  reachable: reachability.reachable_plugins,
  library_only: reachability.library_only_plugins,
  unreachable: reachability.unreachable_plugins,
  unresolved_registration_sites: reachability.unresolved_registrations,
};
next.models = {
  ...current.models,
  catalog_entries: countMatches(read('config/models.toml'), /^\[\[models\]\]\s*$/gm),
  enabled_entries: countMatches(read('config/models.toml'), /^enabled\s*=\s*true\s*$/gm),
  disabled_entries: countMatches(read('config/models.toml'), /^enabled\s*=\s*false\s*$/gm),
  case_insensitive_unique_ids: new Set(modelIds.map((id) => id.toLowerCase())).size,
  providers: new Set(providerIds).size,
};
next.endpoints = {
  ...current.endpoints,
  manifest_endpoint_count: Array.isArray(endpointManifest.endpoints) ? endpointManifest.endpoints.length : endpointManifest.endpoint_count,
  api_unique_host_paths: routePaths.size,
};
next.current_version = productVersion;
next.production_ready = Boolean(qaStatus.summary?.production_ready);
next.release_gates_open = Array.isArray(qaStatus.unverified_release_gates) ? qaStatus.unverified_release_gates.length : 0;
next.last_verified_commit = qaStatus.source_state?.head ?? current.last_verified_commit;
next.generated_at = new Date().toISOString().slice(0, 10);

const CHECK_KEYS = [
  'toolchain', 'database', 'workspace', 'plugins', 'models', 'endpoints',
  'current_version', 'production_ready', 'release_gates_open',
];
const mismatches = CHECK_KEYS.filter((key) => JSON.stringify(next[key]) !== JSON.stringify(current[key]));

if (CHECK) {
  if (mismatches.length) {
    console.error(`PROJECT_FACTS.json is stale: ${mismatches.join(', ')}`);
    for (const key of mismatches) {
      console.error(`  ${key}: file=${JSON.stringify(current[key])}`);
      console.error(`  ${key}: code=${JSON.stringify(next[key])}`);
    }
    process.exit(1);
  }
  console.log(`PROJECT_FACTS.json is current (${CHECK_KEYS.length} generated fields checked).`);
} else {
  fs.writeFileSync(OUT, `${JSON.stringify(next, null, 2)}\n`, 'utf8');
  console.log(`Wrote docs/PROJECT_FACTS.json (${mismatches.length} generated field(s) changed).`);
}
