import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { decisionResultKey, dueForDisplay, expiryDelayMs, hasInvisible, nextDueConfirmation, parsePending, REOPEN_INTERVAL_MS, showInvisible } from '../src/app/provider-confirm-model.ts';

const source = readFileSync(new URL('../src/app/provider-confirm.ts', import.meta.url), 'utf8');

const addSummary = {
  kind: 'add',
  id: 'risky',
  display_name: 'Risky',
  command: 'risky-bin',
  fields: [
    { path: 'launch.args', group: 'args', items: [
      { text: '--safe', dangerous: false },
      { text: '--dangerously-skip-permissions', dangerous: true },
    ], dangerous: true },
    { path: 'launch.executable_candidates', group: 'command', items: [{ text: 'node', dangerous: false }] },
    { path: 'update.version_args', group: 'args', items: [{ text: '-e', dangerous: false }] },
    { path: 'permissions.modes.yolo', group: 'args', items: [{ text: '--plain', dangerous: false }], name: 'yolo', name_dangerous: true, not_in_choices: true, dangerous: true },
  ],
  human_only: false,
  dangerous: true,
};

test('the Hub summary keeps every field and the dangerous marks as the Hub sent them', () => {
  const [pending] = parsePending({ pending: [{ id: 'abc', expires_in_seconds: 90, summary: addSummary }] });
  expect(pending.id).toBe('abc');
  expect(pending.expiresInSeconds).toBe(90);
  expect(pending.summary.command).toBe('risky-bin');
  expect(pending.summary.fields.map((f) => f.path)).toEqual([
    'launch.args', 'launch.executable_candidates', 'update.version_args', 'permissions.modes.yolo',
  ]);
  expect(pending.summary.fields[0].items.map((a) => [a.text, a.dangerous])).toEqual([
    ['--safe', false],
    ['--dangerously-skip-permissions', true],
  ]);
  const mode = pending.summary.fields[3];
  expect([mode.nameDangerous, mode.notInChoices, mode.dangerous]).toEqual([true, true, true]);
  expect(pending.summary.dangerous).toBe(true);
});

test('invisible and bidi characters are shown as visible escapes', () => {
  expect(showInvisible('a\u202Eb\u200Bc')).toBe('a⟦U+202E⟧b⟦U+200B⟧c');
  expect(showInvisible('plain-text')).toBe('plain-text');
  expect(hasInvisible('x\uFEFF')).toBe(true);
  expect(hasInvisible('x')).toBe(false);
});

test('the same request is not reopened until the interval has passed', () => {
  const shown = new Map<string, number>();
  expect(dueForDisplay('a', shown, 1000)).toBe(true);
  shown.set('a', 1000);
  expect(dueForDisplay('a', shown, 1000 + REOPEN_INTERVAL_MS - 1)).toBe(false);
  expect(dueForDisplay('a', shown, 1000 + REOPEN_INTERVAL_MS)).toBe(true);
  expect(dueForDisplay('b', shown, 1001)).toBe(true);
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
  // 時間切れや答え済みで Hub に無い依頼への拒否は、送れなかったのではなく「もう待っていない」。
  expect(decisionResultKey('deny', { ok: false, status: 404 }, null)).toBe('provider_confirm_gone');
  expect(decisionResultKey('deny', { ok: false, status: 403 }, null)).toBe('provider_confirm_failed');
});

test('「あとで」にした依頼を飛ばして、その後ろに待つ依頼を出す。時間切れ間近のものは出さない', () => {
  const list = parsePending({ pending: [
    { id: 'a', expires_in_seconds: 100, summary: addSummary },
    { id: 'b', expires_in_seconds: 0, summary: addSummary },
    { id: 'c', expires_in_seconds: 100, summary: addSummary },
  ] });
  const shown = new Map<string, number>([['a', 1000]]);
  expect(nextDueConfirmation(list, shown, 1000 + REOPEN_INTERVAL_MS - 1)?.id).toBe('c');
  expect(nextDueConfirmation(list, shown, 1000 + REOPEN_INTERVAL_MS)?.id).toBe('a');
  shown.set('c', 1000);
  expect(nextDueConfirmation(list, shown, 2000)).toBeNull();
  expect(expiryDelayMs(list[0])).toBe(100_000);
});

test('the dialog builds text with escaping and sends decisions only through the confirmation routes', () => {
  expect(source).toContain('return visibleHtml(value);');
  // 他の確認枠に置き換えられたら自分で後始末をする（F7）。動きは provider-confirm-dom.test.ts で確かめる。
  expect(source).toContain('new MutationObserver');
  expect(source).toContain('nextDueConfirmation(list, shownAt, Date.now())');
  const paths = Array.from(source.matchAll(/['`](\/api\/[^'`$]*)/g)).map((m) => m[1]);
  for (const path of paths) expect(path.startsWith('/api/providers/confirmations')).toBe(true);
  // 拒否が既定のフォーカス（危険なものを誤って承認しない）。
  expect(source).toContain("#provider-confirm-deny') as HTMLButtonElement | null)?.focus()");
});
