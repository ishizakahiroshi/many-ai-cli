import { describe, expect, test } from 'bun:test';
import { buildHistoryExport, createHistorySessionState, pickMessages } from '../src/app/history-lite-model';
import type { HistoryMessage } from '../src/app/history-lite-model';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

const msg = (id: number | string, body: string): HistoryMessage => ({ id, ts: '2026-01-01T00:00:00Z', role: 'user', rawText: body });
const A = { id: 1, label: 'session A' };
const B = { id: 2, label: 'session B' };

describe('history-lite session selection', () => {
  test('a late response for A does not replace B (A then B, B answers first)', async () => {
    const changes: string[] = [];
    const state = createHistorySessionState<typeof A>(() => changes.push(String(state.selected?.label)), () => changes.push('error'));
    const reqA = deferred<HistoryMessage[]>();
    const reqB = deferred<HistoryMessage[]>();
    const openA = state.open(A, () => reqA.promise);
    const openB = state.open(B, () => reqB.promise);

    reqB.resolve([msg(20, 'body of B')]);
    await openB;
    reqA.resolve([msg(10, 'body of A')]);
    await openA;

    expect(state.selected).toBe(B);
    expect(state.messages.map((m) => m.rawText)).toEqual(['body of B']);
  });

  test('a late failure for A does not report an error or clear B', async () => {
    const errors: unknown[] = [];
    const state = createHistorySessionState<typeof A>(() => {}, (e) => errors.push(e));
    const reqA = deferred<HistoryMessage[]>();
    const openA = state.open(A, () => reqA.promise);
    const openB = state.open(B, async () => [msg(20, 'body of B')]);
    await openB;

    reqA.reject(new Error('chat 500'));
    await openA;

    expect(errors).toEqual([]);
    expect(state.selected).toBe(B);
    expect(state.messages.map((m) => m.rawText)).toEqual(['body of B']);
  });

  test('a failure of the current load is reported', async () => {
    const errors: unknown[] = [];
    const state = createHistorySessionState<typeof A>(() => {}, (e) => errors.push(e));
    await state.open(A, async () => { throw new Error('chat 500'); });
    expect(errors.length).toBe(1);
    expect(state.messages).toEqual([]);
  });
});

describe('pickMessages', () => {
  const all = [msg(1, 'one'), msg(2, 'two'), msg(3, 'three')];

  test('returns only the checked messages, for every export format', () => {
    // The checkbox value is a string; the message id is a number.
    expect(pickMessages(all, ['2']).map((m) => m.rawText)).toEqual(['two']);
  });

  test('matches string ids that are not numeric', () => {
    const named = [msg('a-1', 'one'), msg('b-2', 'two')];
    expect(pickMessages(named, ['b-2']).map((m) => m.rawText)).toEqual(['two']);
  });

  test('returns everything only when nothing is checked', () => {
    expect(pickMessages(all, [])).toBe(all);
  });
});

describe('buildHistoryExport', () => {
  test('JSON carries the same single picked message as MD and TXT', () => {
    const all = [msg(1, 'one'), msg(2, 'two'), msg(3, 'three')];
    const picked = pickMessages(all, ['2']);
    const json = JSON.parse(buildHistoryExport('json', { label: 'S' }, picked));
    expect(json.messages.map((m: HistoryMessage) => m.rawText)).toEqual(['two']);
    expect(buildHistoryExport('txt', { label: 'S' }, picked)).toBe('[user] two');
    expect(buildHistoryExport('md', { label: 'S' }, picked)).toBe('# S\n\n[user] two');
  });
});
