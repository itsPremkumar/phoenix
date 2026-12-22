import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

function rows(source, idPattern, width) {
  const result = new Map();
  for (const line of source.split(/\r?\n/)) {
    if (!line.trim().startsWith('|')) continue;
    const cells = line.trim().split('|').slice(1).map(x => x.trim());
    const [id] = cells;
    if (!idPattern.test(id)) continue;
    if (result.has(id) || cells.length <= width || cells.slice(0, width).includes('')) {
      throw new Error('Duplicate or malformed case ' + id);
    }
    result.set(id, cells);
  }
  if (!result.size) throw new Error('Empty case inventory');
  return result;
}

function section(plan, number) {
  const parts = plan.split(/^## /m).filter(x => x.startsWith(number + '. '));
  if (parts.length !== 1) throw new Error('Missing or duplicate section ' + number);
  return parts[0];
}

export function inventory(plan, tracker) {
  const journeys = rows(section(plan, 17), /^[A-Z]\d+$/, 3);
  const trials = rows(section(plan, 18), /^P\d+$/, 3);
  const findings = rows(section(plan, 21), /^F\d+$/, 5);
  const statuses = rows(tracker, /^F\d+$/, 3);
  const cases = Array.from(journeys.values(), ([id, action, check]) =>
    ({ id, action, check }));
  const obligations = Array.from(findings.values(), ([id, priority, owner, check]) => {
    const entry = statuses.get(id);
    if (!entry || entry[1] !== priority) throw new Error('Check tracker for ' + id);
    return { id, priority, owner, check, recordedStatus: entry[2] };
  });
  return { cases, obligations, proactive: Array.from(trials.values(), ([id, action, check]) => ({ id, action, check })) };
}

export function stabilityCases(source, all) {
  const drills = rows(source, /^[A-Z]\d+$/, 3);
  const byId = new Map(all.map(row => [row.id, row]));
  return Array.from(drills.values(), ([id, fault, acceptance]) => {
    if (!byId.has(id)) throw new Error('Unknown stability case ' + id);
    return { ...byId.get(id), fault, acceptance };
  });
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  const read = name => readFileSync('PHOENIX_' + name + '.md', 'utf8');
  const { cases, obligations, proactive } = inventory(read('PRODUCTION_MASTER_PLAN'), read('BUG_TRACKER'));
  const ids = new Set(process.argv.slice(2));
  const all = [...obligations, ...cases, ...proactive];
  const stability = ids.delete('--stability');
  const pool = stability
    ? stabilityCases(readFileSync(new URL('../references/stability.md', import.meta.url), 'utf8'), all)
    : all;
  const selected = pool.filter(row => !ids.size || ids.has(row.id));
  if (ids.size && selected.length !== ids.size) throw new Error('Unknown case selection');
  console.log(JSON.stringify({ families: cases.length, trials: proactive.length, findings: obligations.length, selected }, null, 2));
}
