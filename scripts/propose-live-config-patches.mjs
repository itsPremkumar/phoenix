#!/usr/bin/env node
/**
 * Read-only live-config drift reporter / patch PROPOSAL generator.
 *
 * Inspects .phoenix-agent-run.toml and .endpoints.env (if present) and compares
 * model ids, default_model pointers and provider blocks BY NAME ONLY against
 * config/models.toml, config/providers.toml and config/endpoints.json. Also scans
 * tracked operator templates for dangling `default-chat` pointers.
 *
 * Emits docs/PROPOSED_OPERATOR_PATCHES.md containing exact unified-diff patches.
 * It NEVER writes to any live config file and NEVER prints a secret value
 * (secret-looking values are rendered as <redacted>).
 */
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const OUT = path.join(ROOT, 'docs', 'PROPOSED_OPERATOR_PATCHES.md');

const LIVE_RUN = '.phoenix-agent-run.toml';
const LIVE_ENV = '.endpoints.env';
const MODELS = 'config/models.toml';
const PROVIDERS = 'config/providers.toml';
const ENDPOINTS = 'config/endpoints.json';
const TEMPLATES = ['phoenix.toml.example', 'deploy/phoenix.production.toml'];

const AUTHORITY_BANNER =
  '> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.';

function abs(rel) { return path.join(ROOT, rel); }
function read(rel) { return fs.existsSync(abs(rel)) ? fs.readFileSync(abs(rel), 'utf8') : null; }
function sha256(text) { return crypto.createHash('sha256').update(text, 'utf8').digest('hex').toUpperCase(); }
function lines(text) { return (text || '').split(/\r?\n/); }
function unquote(v) {
  const s = String(v == null ? '' : v).trim();
  if ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'"))) return s.slice(1, -1);
  return s;
}

/* ---------------------------------------------------------------- TOML scan */
function parseToml(text) {
  const src = lines(text);
  const blocks = [];
  let current = { kind: 'root', path: '', headerLine: 0, start: 0, end: src.length, kv: new Map() };
  blocks.push(current);
  for (let i = 0; i < src.length; i++) {
    const line = src[i];
    const trimmed = line.trim();
    const arr = trimmed.match(/^\[\[([^\]]+)\]\]/);
    const tbl = !arr && trimmed.match(/^\[([^\]]+)\]/);
    if (arr || tbl) {
      current.end = i;
      current = {
        kind: arr ? 'array' : 'table',
        path: (arr ? arr[1] : tbl[1]).trim(),
        headerLine: i + 1,
        start: i,
        end: src.length,
        kv: new Map(),
      };
      blocks.push(current);
      continue;
    }
    if (!trimmed || trimmed.startsWith('#')) continue;
    const m = trimmed.match(/^([A-Za-z0-9_.-]+)\s*=\s*(.+)$/);
    if (m) current.kv.set(m[1], { value: unquote(m[2].replace(/\s+#.*$/, '')), line: i + 1, raw: line });
  }
  return { src, blocks, array: (name) => blocks.filter(b => b.kind === 'array' && b.path === name) };
}

function range(block) {
  const out = [];
  for (let i = block.start; i < block.end; i++) out.push(i);
  return out;
}

/* ------------------------------------------------------------ unified diff */
function diffOps(a, b) {
  const n = a.length, m = b.length;
  const dp = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      dp[i][j] = a[i] === b[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }
  const ops = [];
  let i = 0, j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) { ops.push([' ', a[i]]); i++; j++; }
    else if (dp[i + 1][j] >= dp[i][j + 1]) { ops.push(['-', a[i]]); i++; }
    else { ops.push(['+', b[j]]); j++; }
  }
  while (i < n) ops.push(['-', a[i++]]);
  while (j < m) ops.push(['+', b[j++]]);
  return ops;
}

function redactLine(line) {
  const m = line.match(/^([+\- ]\s*)([A-Za-z0-9_.-]+)(\s*[:=]\s*)(["']?)([^"']+)(["']?)(.*)$/);
  if (!m) return line;
  // Match whole secret-ish key segments only: `max_output_tokens` must NOT be
  // treated as a secret (it contains the substring "token").
  if (!/(?:^|[_-])(?:api[_-]?key|secret|token|password|credential|link[_-]?key)(?:$|[_-])/i.test(m[2])) return line;
  const v = m[5].trim();
  if (/^(env:|file:|phoenix-auth:|<redacted>)/i.test(v) || /^[A-Z][A-Z0-9_]*$/.test(v)) return line;
  return `${m[1]}${m[2]}${m[3]}${m[4]}<redacted>${m[6]}${m[7]}`;
}

function unifiedDiff(oldText, newText, file, context = 3) {
  const a = lines(oldText), b = lines(newText);
  const ops = diffOps(a, b);
  const changed = ops.map((op, i) => (op[0] === ' ' ? -1 : i)).filter(i => i >= 0);
  if (!changed.length) return '';
  const groups = [];
  let cur = [changed[0]];
  for (const idx of changed.slice(1)) {
    if (idx <= cur[cur.length - 1] + 2 * context + 1) cur.push(idx);
    else { groups.push(cur); cur = [idx]; }
  }
  groups.push(cur);
  const meta = [];
  let o = 0, n = 0;
  for (const [sign, text] of ops) {
    meta.push({ sign, text, old: o + 1, new: n + 1 });
    if (sign !== '+') o++;
    if (sign !== '-') n++;
  }
  const out = [`--- a/${file}`, `+++ b/${file}`];
  for (const g of groups) {
    const from = Math.max(0, g[0] - context);
    const to = Math.min(ops.length - 1, g[g.length - 1] + context);
    const chunk = meta.slice(from, to + 1);
    let oldStart = Infinity, newStart = Infinity, oldCount = 0, newCount = 0;
    for (const c of chunk) {
      if (c.sign !== '+') { oldStart = Math.min(oldStart, c.old); oldCount++; }
      if (c.sign !== '-') { newStart = Math.min(newStart, c.new); newCount++; }
    }
    out.push(`@@ -${oldStart},${oldCount} +${newStart},${newCount} @@`);
    for (const c of chunk) out.push(redactLine(c.sign + c.text));
  }
  return out.join('\n');
}

function appendDiff(base, suffix, file) {
  const a = lines(base);
  const start = a.length - 1; // line count (file ends with a trailing newline)
  const out = [`--- a/${file}`, `+++ b/${file}`, `@@ -${start},0 +${start},${suffix.length} @@`];
  for (const s of suffix) out.push('+' + redactLine(s));
  return out.join('\n');
}

function deleteLinesDiff(text, indices, file) {
  const src = lines(text);
  const set = new Set(indices);
  const kept = src.filter((_, i) => !set.has(i));
  return unifiedDiff(text, kept.join('\n'), file);
}

/* ------------------------------------------------------------------ report */
async function main() {
  const runText = read(LIVE_RUN);
  const envText = read(LIVE_ENV);
  const modelsText = read(MODELS);
  const providersText = read(PROVIDERS);
  const endpointsText = read(ENDPOINTS);

  if (!modelsText || !providersText || !endpointsText) {
    console.error('ERROR: authority files config/models.toml, config/providers.toml and config/endpoints.json are required.');
    process.exit(1);
  }

  const modelsDoc = parseToml(modelsText);
  const providersDoc = parseToml(providersText);
  const runDoc = parseToml(runText || '');

  const authorityModels = new Map();
  for (const b of modelsDoc.array('models')) {
    const id = b.kv.get('canonical_id')?.value;
    if (id) authorityModels.set(id, b.kv);
  }
  const aliasTable = modelsDoc.blocks.find(b => b.kind === 'table' && b.path === 'aliases');
  const aliases = aliasTable ? aliasTable.kv : new Map();
  const authorityProviders = new Map();
  for (const b of providersDoc.array('providers')) {
    const id = b.kv.get('id')?.value;
    if (id) authorityProviders.set(id, b.kv);
  }
  const endpoints = JSON.parse(endpointsText);

  function resolve(name) {
    if (aliases.has(name)) return aliases.get(name).value;
    if (authorityModels.has(name)) return name;
    return null;
  }

  const conflicts = [];
  const notes = [];

  /* P1 — model id / upstream / cap conflicts (resolved by NAME, not line) */
  for (const b of runDoc.array('models')) {
    const id = b.kv.get('id')?.value;
    if (!id) continue;
    const resolved = resolve(id);
    if (!resolved) {
      conflicts.push({
        title: `Model id \`${id}\` does not resolve in authority`,
        severity: 'CRITICAL', file: LIVE_RUN,
        evidence: `Live [[models]] id="${id}" has no alias or canonical_id in ${MODELS}.`,
        patch: deleteLinesDiff(runText, range(b), LIVE_RUN),
        note: 'Delete the dangling live model block; select a model by an alias/canonical id from config/models.toml.',
      });
      continue;
    }
    const auth = authorityModels.get(resolved);
    if (!auth) continue;
    const upstream = auth.get('upstream_name')?.value;
    const cap = Number(auth.get('max_output_tokens')?.value);
    const liveUpstream = b.kv.get('model')?.value;
    const liveCap = Number(b.kv.get('max_output_tokens')?.value);
    const changes = [];
    if (upstream && liveUpstream && liveUpstream !== upstream) {
      changes.push({ line: b.kv.get('model').line, value: `model = "${upstream}"` });
    }
    if (Number.isFinite(cap) && Number.isFinite(liveCap) && liveCap < cap) {
      changes.push({ line: b.kv.get('max_output_tokens').line, value: `max_output_tokens = ${cap}` });
    }
    if (!changes.length) continue;
    const src = lines(runText);
    for (const c of changes) src[c.line - 1] = c.value;
    const ratio = Number.isFinite(liveCap) && liveCap > 0 ? Math.round(cap / liveCap) : null;
    const capNote = ratio && ratio > 1 ? ` (${ratio}× truncation risk — the historical "32× cap" conflict)` : '';
    conflicts.push({
      title: `Model \`${id}\`: upstream/cap drift versus authority${capNote}`,
      severity: 'HIGH', file: LIVE_RUN,
      evidence: `id="${id}" → alias/canonical "${resolved}"; live upstream="${liveUpstream || '<none>'}", live max_output_tokens=${Number.isFinite(liveCap) ? liveCap : '<none>'}; authority upstream="${upstream || '<none>'}", authority max_output_tokens=${Number.isFinite(cap) ? cap : '<none>'}.`,
      patch: unifiedDiff(runText, src.join('\n'), LIVE_RUN),
      note: `${MODELS} is the authority for identity and limits. The live block may only POINT at an id and cap ≤ the authority limit.`,
    });
  }

  /* P2 — dangling default-chat (tracked templates + any live pointer) */
  const pointerKeys = ['default_model', 'eval_model', 'judge_model', 'review_model'];
  if (!resolve('default-chat')) {
    for (const file of TEMPLATES) {
      const text = read(file);
      if (!text) continue;
      const src = lines(text);
      const hits = [];
      for (let i = 0; i < src.length; i++) {
        const m = src[i].match(/^(\s*)(#\s*)?(default_model|eval_model|judge_model|review_model)\s*=\s*"default-chat"/);
        if (m && !m[2]) hits.push(i);
      }
      if (!hits.length) continue;
      for (const i of hits) src[i] = src[i].replace('"default-chat"', '"chat"');
      conflicts.push({
        title: 'Dangling `default-chat` pointer',
        severity: 'HIGH', file,
        evidence: `${hits.length} pointer(s) to "default-chat"; ${MODELS} has no alias or canonical_id with that name. The valid alias is "chat" → ${aliases.get('chat')?.value || '<authority>'}.`,
        patch: unifiedDiff(text, src.join('\n'), file),
        note: 'Apply by the config owner (tracked file). The evolution "invalid sentinel" treatment of default-chat is replaced by canonical-id resolution.',
      });
    }
    const top = runDoc.blocks.find(b => b.kind === 'root');
    for (const key of pointerKeys) {
      const kv = top?.kv.get(key);
      if (kv?.value === 'default-chat') {
        const src = lines(runText);
        src[kv.line - 1] = src[kv.line - 1].replace('"default-chat"', '"chat"');
        conflicts.push({
          title: 'Dangling `default-chat` pointer (live)',
          severity: 'HIGH', file: LIVE_RUN,
          evidence: `${key}="default-chat" does not resolve in authority; use "chat".`,
          patch: unifiedDiff(runText, src.join('\n'), LIVE_RUN),
          note: 'Operator applies manually; agent never writes live config.',
        });
      }
    }
  }

  /* P3 — duplicated openrouter provider block */
  const openRouterBlocks = runDoc.array('providers').filter(b => b.kv.get('id')?.value === 'openrouter');
  if (openRouterBlocks.length) {
    const idx = new Set();
    for (const b of openRouterBlocks) for (let i = b.start; i < b.end; i++) idx.add(i);
    const liveUrl = openRouterBlocks[0].kv.get('base_url')?.value || '<none>';
    const conflict = openRouterBlocks.length > 1
      ? `Provider "openrouter" is defined ${openRouterBlocks.length} times in the live file`
      : 'Provider "openrouter" is defined in live config outside the authority';
    conflicts.push({
      title: `Duplicated openrouter provider block — ${conflict}`,
      severity: 'HIGH', file: LIVE_RUN,
      evidence: `Live provider id="openrouter" (${openRouterBlocks.length} block(s)), base_url="${liveUrl}", api_key_env reference present but not printed as a value. No provider id "openrouter" exists in ${PROVIDERS}; ${MODELS} contains ${[...authorityModels.values()].filter(k => k.get('provider')?.value === 'openrouter').length} canonical ids with provider "openrouter". Canonical one-URL form is https://openrouter.ai/api/v1 (no /chat/completions suffix).`,
      patch: deleteLinesDiff(runText, idx, LIVE_RUN),
      note: 'Delete the inline live block (provider facts belong to config/providers.toml, not operator files). If openrouter must remain available, the config owner must add exactly one authoritative [[providers]] block; proposed below.',
    });
    if (!authorityProviders.has('openrouter')) {
      conflicts.push({
        title: 'Add the missing openrouter provider to the authority (proposal for config owner)',
        severity: 'MEDIUM', file: PROVIDERS,
        evidence: `config/endpoints.json host/port are unrelated; the missing provider id "openrouter" is referenced by the operator template (default_provider) and by canonical model ids in ${MODELS}.`,
        patch: appendDiff(providersText, [
          '',
          '[[providers]]',
          'id = "openrouter"',
          'display_name = "OpenRouter"',
          'api = "openai-compatible"',
          'wire_protocol = "openai_compatible"',
          'base_url = "https://openrouter.ai/api/v1"',
          'api_key_env = "OPENROUTER_API_KEY"',
          'auth_type = "api_key"',
          'aliases = []',
          'enabled = true',
        ], PROVIDERS),
        note: 'Name-only credential field. Apply only by the config owner after I2/I3 checks; no secret value is included.',
      });
    }
  }

  /* P4 — provider base-URL / env-name drift for ids that ARE in authority */
  for (const b of runDoc.array('providers')) {
    const id = b.kv.get('id')?.value;
    if (!id || id === 'openrouter' || !authorityProviders.has(id)) continue;
    const auth = authorityProviders.get(id);
    const liveUrl = b.kv.get('base_url')?.value;
    const authUrl = auth.get('base_url')?.value;
    if (liveUrl && authUrl && liveUrl !== authUrl) {
      const src = lines(runText);
      const lineNo = b.kv.get('base_url').line;
      src[lineNo - 1] = `base_url = "${authUrl}"`;
      conflicts.push({
        title: `Provider \`${id}\` base URL drift`,
        severity: 'HIGH', file: LIVE_RUN,
        evidence: `live base_url="${liveUrl}" vs authority base_url="${authUrl}" (exactly one URL per provider, I2).`,
        patch: unifiedDiff(runText, src.join('\n'), LIVE_RUN),
        note: 'One URL per provider; protocol variants are distinct ids.',
      });
    }
  }

  /* P5 — endpoint env drift, compared by NAME ONLY (values never printed) */
  if (envText) {
    const expected = new Map([
      ['PHOENIX_HOST', String(endpoints.host)],
      ['PHOENIX_PORT', String(endpoints.phoenix)],
      ['PHOENIX_DEV_UI_PORT', String(endpoints.dev_ui)],
      ['SURREAL_PORT', String(endpoints.surreal)],
      ['OLLAMA_PORT', String(endpoints.ollama)],
      ['LM_STUDIO_PORT', String(endpoints.lm_studio)],
      ['VLLM_PORT', String(endpoints.vllm)],
      ['PEER_HINTS_PORT', String(endpoints.peer_hints)],
      ['OTLP_PORT', String(endpoints.otlp)],
    ]);
    const actual = new Map();
    for (const line of lines(envText)) {
      const m = line.match(/^\s*([A-Z][A-Z0-9_]*)\s*=\s*(.*)$/);
      if (m) actual.set(m[1], m[2].trim());
    }
    const missing = [...expected.keys()].filter(k => !actual.has(k));
    const extra = [...actual.keys()].filter(k => !expected.has(k));
    const mismatched = [...expected.keys()].filter(k => actual.has(k) && actual.get(k) !== expected.get(k));
    if (missing.length || extra.length || mismatched.length) {
      conflicts.push({
        title: 'Endpoint env drift (.endpoints.env vs config/endpoints.json)',
        severity: 'HIGH', file: LIVE_ENV,
        evidence: `missing names: ${missing.join(', ') || 'none'}; unexpected names: ${extra.join(', ') || 'none'}; mismatched values (redacted): ${mismatched.join(', ') || 'none'}. Values are never printed.`,
        patch: [
          '# Regenerate rather than hand-edit the live file (operator executes):',
          `-  ${LIVE_ENV}  (SHA-256 ${sha256(envText)})`,
          `+  ${LIVE_ENV}  <regenerated by: powershell -ExecutionPolicy Bypass -File powershell/build/generate-endpoint-env.ps1>`,
          '@@ authority: config/endpoints.json (host/ports) -- regenerated values omitted (<redacted>) @@',
        ].join('\n'),
        note: 'config/endpoints.json is the single source of truth; .endpoints.env is generated. Do not hand-edit.',
      });
    } else {
      notes.push(`Endpoint env check: all ${expected.size} names in ${LIVE_ENV} match ${ENDPOINTS} (values compared but not printed).`);
    }
  } else {
    notes.push(`${LIVE_ENV} is absent; no endpoint env comparison performed.`);
  }

  /* P6 — default_model disagreement across live file and tracked templates */
  const liveDefault = runDoc.blocks.find(b => b.kind === 'root')?.kv.get('default_model')?.value;
  const templateDefaults = [];
  for (const file of TEMPLATES) {
    const text = read(file);
    const m = text?.match(/^default_model\s*=\s*"([^"]+)"/m);
    if (m) templateDefaults.push(`${file}="${m[1]}"`);
  }
  if (liveDefault && templateDefaults.length) {
    if (resolve(liveDefault)) {
      notes.push(`default_model by name: ${LIVE_RUN}="${liveDefault}" resolves to "${resolve(liveDefault)}"; tracked templates: ${templateDefaults.join(', ')}. Converge operator selections to one alias per profile (I4) at cutover.`);
    } else {
      conflicts.push({
        title: 'Live default_model does not resolve',
        severity: 'CRITICAL', file: LIVE_RUN,
        evidence: `default_model="${liveDefault}" has no alias/canonical id in ${MODELS}.`,
        patch: unifiedDiff(runText, lines(runText).map(l => l.includes(`default_model = "${liveDefault}"`) ? `default_model = "chat"` : l).join('\n'), LIVE_RUN),
        note: 'Use a valid alias from config/models.toml.',
      });
    }
  }

  /* Advisory A — I6 pricing case-collision groups (T9: operator decision,
     never auto-resolved: choosing a rate is an operator sign-off, not a patch). */
  const pricingArtifact = read('config/generated/model-pricing.json');
  let caseCollisions = [];
  if (pricingArtifact) {
    try {
      const authority = await import('./generate-model-config.mjs');
      const artifacts = authority.computeArtifacts(ROOT, { reportWarnings: false });
      caseCollisions = artifacts.caseCollisions ?? [];
    } catch (error) {
      notes.push(`Advisory A skipped: cannot recompute case collisions (${error.message}).`);
    }
  }

  /* Advisory B — NEEDS_ENDPOINT disabled providers (T9: fail-closed by
     design; the operator must supply the authoritative endpoint, the repo
     never invents one). */
  const providersLines = lines(providersText);
  const needsEndpoint = [];
  for (const b of providersDoc.array('providers')) {
    const id = b.kv.get('id')?.value;
    if (!id) continue;
    const blockText = providersLines.slice(b.start, b.end).join('\n');
    const marker = blockText.match(/^#\s*NEEDS_ENDPOINT:\s*(.+)$/m);
    if (marker) {
      needsEndpoint.push({ id, reason: marker[1].trim(), enabled: b.kv.get('enabled')?.value });
    }
  }

  /* ------------------------------------------------------------ write report */
  const liveProof = [LIVE_RUN, LIVE_ENV].map(rel => {
    const t = read(rel);
    return t == null
      ? `- \`${rel}\`: ABSENT (not created, not modified).`
      : `- \`${rel}\`: ${Buffer.byteLength(t)} bytes, SHA-256 \`${sha256(t)}\`. Read only; no write was performed.`;
  });
  const proofAuthority = [MODELS, PROVIDERS, ENDPOINTS].map(rel =>
    `- \`${rel}\`: SHA-256 \`${sha256(read(rel))}\`.`);
  const out = [];
  out.push('<!-- GENERATED by scripts/propose-live-config-patches.mjs — DO NOT HAND-EDIT -->');
  out.push('');
  out.push(AUTHORITY_BANNER);
  out.push('');
  out.push('# Proposed operator patches (READ-ONLY — nothing applied)');
  out.push('');
  out.push('This report was produced by a **read-only** comparison of live operator config against the tracked authorities. Comparisons are **by name only** (ids, aliases, provider ids, env var names). No live file was written, no secret value was printed, and no `cargo` command was run.');
  out.push('');
  out.push('## Authority inputs');
  out.push('');
  out.push(...proofAuthority);
  out.push('');
  out.push('## Live files inspected (read-only proof)');
  out.push('');
  out.push(...liveProof);
  out.push('');
  out.push('## Resolved conflicts and exact proposed patches');
  out.push('');
  if (!conflicts.length) {
    out.push('No conflicts detected by name-based comparison.');
  }
  conflicts.forEach((c, i) => {
    out.push(`### P${i + 1}. ${c.title}`);
    out.push('');
    out.push(`- **Severity:** ${c.severity}`);
    out.push(`- **Target:** \`${c.file}\` (patch applies to this file; **not applied by the generator**)`);
    out.push(`- **Evidence (names only):** ${c.evidence}`);
    out.push('');
    out.push('```diff');
    out.push(c.patch);
    out.push('```');
    out.push('');
    out.push(`> ${c.note}`);
    out.push('');
  });
  out.push(`## Advisory A — pricing case-collision groups (I6, ${caseCollisions.length} group(s), non-blocking)`);
  out.push('');
  out.push('These model ids differ only by letter case but carry the generated pricing keys shown below. The gate reports them as an advisory (`E_PRICE_KEY_COLLISION`) and stays green until the operator signs off; enforcement can be turned on explicitly with `node scripts/model-config/check-model-config.mjs --enforce-price-collision`.');
  out.push('');
  if (!caseCollisions.length) {
    out.push('No case-collision groups in the current authority.');
  } else {
    out.push('| Colliding key | id | input | output | cache_read | cache_write |');
    out.push('|---|---|---|---|---|---|');
    for (const group of caseCollisions) {
      for (const entry of group.entries) {
        out.push(`| \`${group.key}\` | \`${entry.id}\` | ${entry.rate?.input ?? '?'} | ${entry.rate?.output ?? '?'} | ${entry.rate?.cache_read ?? '?'} | ${entry.rate?.cache_write ?? '?'} |`);
      }
    }
  }
  out.push('');
  out.push('Deciding which casing (and which rates) is canonical is an operator decision over the upstream providers\' own price pages; this generator deliberately does not choose.');
  out.push('');
  out.push(`## Advisory B — NEEDS_ENDPOINT disabled providers (${needsEndpoint.length} provider(s))`);
  out.push('');
  out.push('These provider entries ship with `base_url = ""`, `enabled = false` and a `NEEDS_ENDPOINT` marker: the read-only sources behind the authority contain no authoritative base URL or env NAME for them. They are fail-closed — they cannot activate until an operator supplies the real endpoint in `config/providers.toml`. The repo never invents a URL.');
  out.push('');
  if (!needsEndpoint.length) {
    out.push('No NEEDS_ENDPOINT providers in the current authority.');
  } else {
    out.push('| provider id | enabled | reason from the authority |');
    out.push('|---|---|---|');
    for (const p of needsEndpoint) {
      out.push(`| \`${p.id}\` | ${p.enabled} | ${p.reason} |`);
    }
  }
  out.push('');
  out.push('## Notes');
  out.push('');
  for (const n of notes) out.push(`- ${n}`);
  out.push('');
  out.push('## Application policy');
  out.push('');
  out.push('1. The operator reviews each patch and applies it manually at a scheduled window.');
  out.push('2. Secret-looking values in any generated output are `<redacted>`; name references (`env:NAME`, `file:PATH`, `NAME`) are preserved because they are not secrets.');
  out.push('3. Authority edits (`config/models.toml`, `config/providers.toml`) belong to the config owner and must pass I1–I10 before regeneration of `config/generated/`.');
  out.push('4. After application, run `phoenix config models doctor` and regenerate `docs/STATUS.md` with `node scripts/inventory/production-inventory.mjs --no-cargo`.');
  out.push('');

  // Unified-diff context lines start with a single space; strip trailing
  // whitespace so `git diff --check` stays clean on the generated report.
  const report = out.join('\n').split(/\r?\n/).map((l) => l.replace(/[ \t]+$/, '')).join('\n');
  fs.writeFileSync(OUT, report, 'utf8');
  console.log(`Wrote ${path.relative(ROOT, OUT)} with ${conflicts.length} proposed patch(es); live config untouched.`);
  for (const c of conflicts) console.log(`  - ${c.title}`);
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
