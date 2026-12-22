import assert from 'node:assert/strict';
import { test } from 'node:test';
import { inventory, stabilityCases } from './inventory.mjs';

test('stability selection preserves drill order and rejects stale references', () => {
  const source = '| W03 | Signal | Check |\n| F03 | Race | Stop |';
  const all = [{ id: 'F03' }, { id: 'W03' }, { id: 'A02' }];
  assert.deepEqual(stabilityCases(source, all), [
    { id: 'W03', fault: 'Signal', acceptance: 'Check' },
    { id: 'F03', fault: 'Race', acceptance: 'Stop' },
  ]);
  assert.throws(() => stabilityCases(source, all.slice(1)), /Unknown stability case F03/);
  assert.throws(() => stabilityCases('', all), /Empty/);
});

const plan = [
  '## 17. Families',
  '| W03 | Suggest | Count |',
  '## 18. Trials',
  '| P09 | Stop | No action |',
  '## 21. Findings',
  '| F03 | P0 | Approval | Deny | Link |',
  '## 22. Other',
  '| F03 | unrelated |',
].join('\r\n');
const tracker = '| F03 | P0 | ANALYZING | Note |';

test('reads only intended sections and separates recorded status from checks', () => {
  const result = inventory(plan, tracker);
  assert.deepEqual(result.cases, [{ id: 'W03', action: 'Suggest', check: 'Count' }]);
  assert.equal(result.proactive[0].check, 'No action');
  assert.equal(result.obligations[0].recordedStatus, 'ANALYZING');
  assert.equal(result.obligations[0].check, 'Deny');
});

test('rejects duplicate findings and incomplete trials', () => {
  assert.throws(() => inventory(plan, tracker + '\n' + tracker), /Duplicate/);
  assert.throws(() => inventory(plan.replace('No action', ''), tracker), /malformed/);
});

test('rejects missing coverage and stale tracker joins', () => {
  assert.throws(() => inventory(plan.replace('W03', ''), tracker), /Empty/);
  assert.throws(() => inventory(plan, tracker.replace('F03', 'F04')), /tracker/);
  assert.throws(() => inventory(plan, tracker.replace('P0', 'P1')), /tracker/);
});
