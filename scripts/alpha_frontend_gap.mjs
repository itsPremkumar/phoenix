#!/usr/bin/env node
// Report the Alpha routes that the shared frontend calls but Phoenix does not route yet.
//
// Inputs:
//   contracts/alpha-parity.md   Alpha's route list (method | path | tier | status)
//   crates/hosts/phoenix-api/src/**   Phoenix's registered Axum routes
//   apps/frontend/src/**        the shared Next.js frontend
//
// Output: pending Alpha routes that the frontend references, grouped by capability family.

import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';

const ROOT = process.cwd();

function walk(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === 'node_modules' || entry.name === '.next' || entry.name === 'target') continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else out.push(full);
  }
  return out;
}

const normalise = (path) => path.replace(/\{[^}]*\}/g, '{}');

function hasWebSocketUpgrade(text, handler) {
  const declaration = new RegExp(`(?:async\\s+)?fn\\s+${handler}\\s*\\(`).exec(text);
  if (!declaration) return false;
  const bodyStart = text.indexOf('{', declaration.index);
  if (bodyStart < 0) return false;
  // The route's upgrade extractor and callback must both be present in the handler body.
  // Bound the scan so a different handler later in the same module cannot lend WS markers.
  const body = text.slice(bodyStart, bodyStart + 12_000);
  // Axum's extractor type belongs to the function signature, before the body;
  // only `on_upgrade` belongs in the body. Including both sections avoids
  // misreporting a real, authenticated WebSocket route as pending.
  const signature = text.slice(declaration.index, bodyStart);
  return signature.includes('WebSocketUpgrade') && body.includes('.on_upgrade(');
}

// --- Alpha routes -----------------------------------------------------------
const alpha = [];
for (const line of readFileSync(join(ROOT, 'contracts/alpha-parity.md'), 'utf8').split('\n')) {
  const match = line.match(/^- (\w+) \| (\S+) \| (\w+) \| (\w+)/);
  if (match) alpha.push({ method: match[1], path: match[2], tier: match[3], status: match[4] });
}

// --- Phoenix routes ---------------------------------------------------------
const phoenix = new Set();
for (const file of walk(join(ROOT, 'crates/hosts/phoenix-api/src'))) {
  if (!file.endsWith('.rs')) continue;
  const text = readFileSync(file, 'utf8');
  for (const match of text.matchAll(/\.route\(\s*"([^"]+)"/g)) {
    const start = match.index + match[0].length;
    let depth = 1;
    let index = start;
    while (index < text.length && depth > 0) {
      if (text[index] === '(') depth += 1;
      else if (text[index] === ')') depth -= 1;
      index += 1;
    }
    const head = text.slice(start, index - 1);
    for (const verb of head.matchAll(/(?<![A-Za-z_])(get|post|put|patch|delete)\(/g)) {
      phoenix.add(`${verb[1].toUpperCase()} ${normalise(match[1])}`);
    }
    for (const handler of head.matchAll(/(?<![A-Za-z_])get\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*\)/g)) {
      if (hasWebSocketUpgrade(text, handler[1])) {
        phoenix.add(`WS ${normalise(match[1])}`);
      }
    }
  }
}

// Alpha has two deliberate double-mount families. Resolve them to Phoenix's canonical
// route only when the real composition code proves that the alias is mounted/redirected;
// do not count an arbitrary similarly named handler as coverage.
const apiComposition = readFileSync(join(ROOT, 'crates/hosts/phoenix-api/src/lib.rs'), 'utf8');
const gatewayAliasSource = readFileSync(join(ROOT, 'crates/hosts/phoenix-api/src/routes/parity/gateway_aliases.rs'), 'utf8');
const hasGatewayCommandMount = apiComposition.includes('.nest("/api/gateway", routes::commands::router())');
const hasGatewayEnterpriseRedirect =
  gatewayAliasSource.includes('"/api/gateway/enterprise/{*rest}"') &&
  gatewayAliasSource.includes('Redirect::temporary(&format!("/api/enterprise/{rest}")');

function routeIsRegistered(route) {
  const direct = `${route.method} ${normalise(route.path)}`;
  if (phoenix.has(direct)) return true;
  if (route.path.startsWith('/api/gateway/api/commands/') || route.path === '/api/gateway/api/commands') {
    const canonical = route.path.slice('/api/gateway'.length);
    return hasGatewayCommandMount && phoenix.has(`${route.method} ${normalise(canonical)}`);
  }
  if (route.path.startsWith('/api/gateway/enterprise/')) {
    const canonical = `/api${route.path.slice('/api/gateway'.length)}`;
    return hasGatewayEnterpriseRedirect && phoenix.has(`${route.method} ${normalise(canonical)}`);
  }
  return false;
}

// --- Frontend call sites ----------------------------------------------------
const references = new Map();
for (const file of walk(join(ROOT, 'apps/frontend/src'))) {
  if (!/\.(ts|tsx|js|jsx|mjs)$/.test(file)) continue;
  const text = readFileSync(file, 'utf8');
  for (const match of text.matchAll(/["'`](\/api\/[A-Za-z0-9_\-./{}$%:]*)["'`]/g)) {
    const path = normalise(match[1].replace(/\$\{[^}]*\}/g, '{}'));
    if (!references.has(path)) references.set(path, new Set());
    references.get(path).add(relative(ROOT, file).split('\\').join('/'));
  }
}

const pending = alpha.filter((route) => {
  if (route.status !== 'pending') return false;
  return !routeIsRegistered(route);
});

// Resolve each frontend literal against Alpha's route table: an exact match, or a family
// prefix when the component composes a nested path from a base literal.
const byFamilyPrefix = new Map();
for (const route of pending) {
  const path = normalise(route.path);
  const head = path.includes('{') ? path.slice(0, path.indexOf('{')) : path;
  const family = head.endsWith('/') ? head : head;
  if (!byFamilyPrefix.has(family)) byFamilyPrefix.set(family, []);
  byFamilyPrefix.get(family).push(route);
}

const hits = new Map();
for (const path of references.keys()) {
  for (const [prefix, routes] of byFamilyPrefix) {
    const match = path === prefix || (prefix.endsWith('/') && path.startsWith(prefix)) || path.startsWith(`${prefix}/`);
    if (!match) continue;
    for (const route of routes) hits.set(`${route.method} ${route.path}`, route);
  }
}

const families = new Map();
for (const route of hits.values()) {
  const family = route.path.split('/')[2] ?? route.path;
  if (!families.has(family)) families.set(family, []);
  families.get(family).push(`${route.method.padEnd(6)} ${route.path}`);
}

// Restate only syntactic route registration. This is not feature or contract parity:
// it does not validate authorization, response shape, persistence, workers, or side effects.
// The Alpha route inventory itself is not mutated by this report.
if (process.argv.includes('--write-ledger')) {
  const lines = [
    '# Alpha route parity ledger.',
    '#',
    '# Generated by scripts/alpha_route_parity.py --write-ledger.',
    '# Restated by scripts/alpha_frontend_gap.mjs --write-ledger, which recounts coverage',
    '# against the routes Phoenix registers in source and never edits the Alpha route table.',
    '#',
    '# tier:   A = parity core, B = extended, retired = deliberately not ported.',
    '# status: registered = a Phoenix Axum route with this method/path exists; pending = not registered.',
    '# registered is a syntax-only count, not proof of contract, behavior, auth, or storage parity.',
    '#',
    '# Each row: - method | alpha path | tier | status | phase',
    '',
  ];
  const totals = { A: [0, 0], B: [0, 0], retired: [0, 0] };
  for (const route of [...alpha].sort((left, right) => left.path.localeCompare(right.path) || left.method.localeCompare(right.method))) {
    const registered = routeIsRegistered(route);
    const tier = totals[route.tier] ?? (totals[route.tier] = [0, 0]);
    tier[0] += 1;
    if (registered) tier[1] += 1;
    const status = registered ? 'registered' : 'pending';
    const phase = route.tier === 'A' && !registered ? '1' : '';
    lines.push(`- ${route.method} | ${route.path} | ${route.tier} | ${status}${phase ? ` | ${phase}` : ''}`);
  }
  lines.push('', '# Totals');
  for (const tier of ['A', 'B', 'retired']) {
    lines.push(`# tier ${tier}: ${totals[tier][0]} routes, ${totals[tier][1]} registered`);
  }
  writeFileSync(join(ROOT, 'contracts/alpha-parity.md'), `${lines.join('\n')}\n`, 'utf8');
  console.log(`ledger rewritten: ${alpha.length} Alpha routes, ${phoenix.size} Phoenix routes`);
  process.exit(0);
}

if (process.argv.includes('--json')) {
  console.log(JSON.stringify({
    alpha: alpha.length,
    phoenix: phoenix.size,
    pending: pending.length,
    referenced: hits.size,
    families: [...families.entries()].map(([family, routes]) => ({ family, routes: routes.sort() })),
  }, null, 2));
} else {
  console.log(`Alpha routes ${alpha.length} | Phoenix routes ${phoenix.size} | pending ${pending.length} | frontend-referenced pending ${hits.size}`);
  for (const [family, routes] of [...families.entries()].sort((a, b) => b[1].length - a[1].length)) {
    console.log(`\n## ${family} (${routes.length})`);
    for (const route of routes.sort()) console.log(`   ${route}`);
  }
}
