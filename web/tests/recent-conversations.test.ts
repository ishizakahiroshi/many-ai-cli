// 最近の会話タブ（plan_recent-conversations-tab.md の C3）の、画面の決まりを固定する。
import { describe, expect, test } from 'bun:test';
import { interpretResumeResponse, normalizeRecentCount, parseRecentResponse, recentQueryPath, tabMark, recentRetryDelay } from '../src/app/session-cards-model';
import { bindConversationTabs, conversationTab, loadConversationTabs, noteConversationTabs, normalizeSessionListTabs, saveConversationTabs } from '../src/app/session-list-tab-state';

const state = () => normalizeSessionListTabs({ tabs: [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }], memberships: { 'session:2:t2': 'b' } });
const session = (id: number, started_at: string) => ({ id, started_at, provider: 'example-ai', cwd: '/example' }) as any;
const ref = (session_db_id: number, started_at: string) => ({ session_db_id, started_at, provider: 'example-ai', cwd: '/example' });

describe('前に居たタブ', () => {
  test('動いている間に控え、行の番号へ結んで、保存して読み直せる', () => {
    const map = { rows: {}, live: {} };
    expect(noteConversationTabs(map, state(), [session(1, 't1'), session(2, 't2')])).toBe(true);
    expect(noteConversationTabs(map, state(), [session(1, 't1'), session(2, 't2')])).toBe(false);
    expect(bindConversationTabs(map, [ref(10, 't1'), ref(20, 't2'), ref(30, 'old')])).toBe(true);
    let saved = '';
    const storage = { getItem: () => saved, setItem: (_: string, v: string) => { saved = v; } };
    saveConversationTabs(storage, map);
    const read = loadConversationTabs(storage);
    expect(conversationTab(read, state(), 10)).toBe('a');
    expect(conversationTab(read, state(), 20)).toBe('b');
    expect(conversationTab(read, state(), 30)).toBeNull();
  });
  test('消えたタブは null、同じ組が別のタブにあれば決めない', () => {
    const map = { rows: { '10': 'gone' }, live: {} };
    expect(conversationTab(map, state(), 10)).toBeNull();
    noteConversationTabs(map, state(), [session(1, 't2'), session(2, 't2')]);
    bindConversationTabs(map, [ref(10, 't2')]);
    expect(conversationTab(map, state(), 10)).toBeNull();
  });
});

describe('view=all の読み直しと件数', () => {
  test('固定と一覧を分けて読む', () => {
    const list = parseRecentResponse({ total: 3, matched: 2, pending: 1,
      pinned: [{ session_db_id: 1, pinned: true, title: 'x', cwd: '/example/app' }], cards: [{ session_db_id: 2 }, {}] });
    expect([list.total, list.matched, list.pending]).toEqual([3, 2, 1]);
    expect(list.pinned[0].folder).toBe('app');
    expect(list.cards.map(card => card.session_db_id)).toEqual([2]);
  });
  test('件数と問い合わせ', () => {
    expect(normalizeRecentCount('0')).toBe(20);
    expect(normalizeRecentCount(99999)).toBe(10000);
    expect(recentQueryPath(40, ' a* b ')).toBe('/api/session-cards?view=all&limit=40&q=a*+b');
  });
  test('タブの印', () => {
    expect(tabMark('\u{1F680} dev')).toBe('\u{1F680}');
    expect(tabMark('dev')).toBe('dev');
  });
  test('決められない会話は候補を返す', () => {
    const body = { ok: false, error: 'resume_unavailable', reason: 'ambiguous_conversation', candidates: [{ conversation_id: 'c1', title: 't', started_at: 's' }] };
    expect(interpretResumeResponse(409, body)).toEqual({ kind: 'choose', candidates: [{ conversation_id: 'c1', title: 't', started_at: 's' }] });
  });
});

test('the refetch for unread records slows down and stops', () => {
  expect(recentRetryDelay(0)).toBe(1200);
  expect(recentRetryDelay(5)).toBe(4800);
  expect(recentRetryDelay(19)).toBe(30000);
  expect(recentRetryDelay(20)).toBeNull();
});
