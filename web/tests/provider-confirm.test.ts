import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { decisionResultKey, parsePending } from '../src/app/provider-confirm-model.ts';

const source = readFileSync(new URL('../src/app/provider-confirm.ts', import.meta.url), 'utf8');

const addSummary = {
  kind: 'add',
  id: 'risky',
  display_name: 'Risky',
  command: 'risky-bin',
  args: [
    { text: '--safe', dangerous: false, from: 'args' },
    { text: '--dangerously-skip-permissions', dangerous: true, from: 'args' },
  ],
  permission_modes: [
    { name: 'yolo', args: [{ text: '--plain', dangerous: false }], dangerous: true, not_in_choices: true },
  ],
  update: { command: 'risky-update', args: [] },
  human_only: false,
  dangerous: true,
};

test('the Hub summary becomes rows with the dangerous marks kept as the Hub sent them', () => {
  const [pending] = parsePending({ pending: [{ id: 'abc', expires_in_seconds: 90, summary: addSummary }] });
  expect(pending.id).toBe('abc');
  expect(pending.expiresInSeconds).toBe(90);
  expect(pending.summary.command).toBe('risky-bin');
  expect(pending.summary.args.map((a) => [a.text, a.dangerous])).toEqual([
    ['--safe', false],
    ['--dangerously-skip-permissions', true],
  ]);
  expect(pending.summary.modes[0].dangerous).toBe(true);
  expect(pending.summary.modes[0].notInChoices).toBe(true);
  expect(pending.summary.dangerous).toBe(true);
});

test('a removal carries the id being removed, and broken entries are dropped', () => {
  const list = parsePending({
    pending: [
      { id: 'r1', expires_in_seconds: 5, summary: { kind: 'remove', id: 'old-cli', display_name: 'Old', command: 'old' } },
      { id: '', summary: addSummary },
      { id: 'r3', summary: { kind: 'other', id: 'x' } },
      null,
    ],
  });
  expect(list).toHaveLength(1);
  expect(list[0].summary.kind).toBe('remove');
  expect(list[0].summary.id).toBe('old-cli');
  expect(parsePending(null)).toEqual([]);
});

test('an approval is reported as done only when the Hub applied it', () => {
  expect(decisionResultKey('approve', { ok: true, status: 200 }, { status: 201 })).toBe('provider_confirm_applied');
  expect(decisionResultKey('approve', { ok: true, status: 200 }, { status: 409 })).toBe('provider_confirm_not_applied');
  expect(decisionResultKey('approve', { ok: false, status: 404 }, null)).toBe('provider_confirm_gone');
  expect(decisionResultKey('approve', { ok: false, status: 403 }, null)).toBe('provider_confirm_failed');
  expect(decisionResultKey('deny', { ok: true, status: 200 }, null)).toBe('provider_confirm_denied_done');
});

test('the dialog builds text with escaping and sends decisions only through the confirmation routes', () => {
  expect(source).toContain('escapeHtml(arg.text)');
  const paths = Array.from(source.matchAll(/['`](\/api\/[^'`$]*)/g)).map((m) => m[1]);
  for (const path of paths) expect(path.startsWith('/api/providers/confirmations')).toBe(true);
  // 拒否が既定のフォーカス（危険なものを誤って承認しない）。
  expect(source).toContain("#provider-confirm-deny') as HTMLButtonElement | null)?.focus()");
});
