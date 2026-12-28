// 止まった会話のカード（ops の plan_session-cards-resume-many-ai-cli.md の C3）の、画面の決まりを固定する。
// データは合成値だけ（実在のパス・名前は書かない）。
import { describe, expect, test } from 'bun:test';
import { runInNewContext } from 'node:vm';
import { moduleBody, readSource } from './dom-harness';
import {
  interpretResumeResponse,
  normalizeSessionCardLimit,
  parseSessionCardsResponse,
  resumeReaction,
  sessionCardPrimary,
  sessionCardTitle,
  sessionEndKind,
  transcriptLines,
  transcriptSummaryText,
} from '../src/app/session-cards-model';

const raw = (extra: Record<string, unknown> = {}) => ({
  session_db_id: 7,
  provider: 'example-ai',
  cwd: '/repos/example-app',
  name: '',
  label: '',
  auto_title: '',
  display_name: '',
  started_at: '2026-01-02T03:00:00Z',
  ended_at: '2026-01-02T04:00:00Z',
  last_output_at: '2026-01-02T03:59:00Z',
  state: 'disconnected',
  end_reason: 'hub_restart',
  subscription_id: '',
  resumable: true,
  resume_blocker: '',
  cwd_exists: true,
  skips_confirmation: false,
  message_count: 0,
  log_available: false,
  resumed_from: null,
  live_session_id: null,
  ...extra,
});

describe('GET /api/session-cards の読み直し', () => {
  test('形の合うカードだけを読む。番号の無い物は捨てる', () => {
    const parsed = parseSessionCardsResponse({ ok: true, limit: 20, cards: [raw(), { provider: 'x' }, null, raw({ session_db_id: 'abc' })] });
    expect(parsed.limit).toBe(20);
    expect(parsed.cards.map(card => card.session_db_id)).toEqual([7]);
  });

  test('live_session_id と resumed_from は正の番号だけ。null や 0 は null', () => {
    const [card] = parseSessionCardsResponse({ cards: [raw({ live_session_id: 3, resumed_from: 0 })] }).cards;
    expect(card.live_session_id).toBe(3);
    expect(card.resumed_from).toBeNull();
  });

  test('本数は 10・20・30 のどれか。ほかは既定の 20', () => {
    expect(normalizeSessionCardLimit(10)).toBe(10);
    expect(normalizeSessionCardLimit('30')).toBe(30);
    expect(normalizeSessionCardLimit(25)).toBe(20);
    expect(normalizeSessionCardLimit(undefined)).toBe(20);
    expect(parseSessionCardsResponse({ limit: 99, cards: [] }).limit).toBe(20);
  });

  test('題は 名前 → フォルダの名前 → #番号', () => {
    const [named] = parseSessionCardsResponse({ cards: [raw({ name: 'Fix the login page' })] }).cards;
    expect(sessionCardTitle(named)).toBe('Fix the login page');
    const [plain] = parseSessionCardsResponse({ cards: [raw()] }).cards;
    expect(sessionCardTitle(plain)).toBe('example-app');
    const [bare] = parseSessionCardsResponse({ cards: [raw({ cwd: '' })] }).cards;
    expect(sessionCardTitle(bare)).toBe('#7');
  });
});

describe('終わり方の札（履歴）', () => {
  test('Hub ごと止まった物と［すべて終了］は「止まった」。DONE（終わった）にしない', () => {
    expect(sessionEndKind({ state: 'disconnected', end_reason: 'hub_restart', ended_at: '2026-01-02T04:00:00Z' })).toBe('stopped');
    expect(sessionEndKind({ state: 'disconnected', end_reason: 'user_exit_all', ended_at: '2026-01-02T04:00:00Z' })).toBe('stopped');
    // 状態が別でも、理由が止まり方なら止まった側（終わりの記録より先に［すべて終了］の印が付く）。
    expect(sessionEndKind({ state: 'completed', end_reason: 'user_exit_all', ended_at: 'x' })).toBe('stopped');
  });

  test('画面が離れて止まった物（理由は空）は「止まった」', () => {
    expect(sessionEndKind({ state: 'disconnected', end_reason: '', ended_at: 'x' })).toBe('stopped');
  });

  test('エラー・自分で閉じた・終わった・動いている', () => {
    expect(sessionEndKind({ state: 'error', ended_at: 'x' })).toBe('error');
    expect(sessionEndKind({ state: 'disconnected', end_reason: 'exec_not_found', ended_at: 'x' })).toBe('error');
    expect(sessionEndKind({ state: 'dismissed', ended_at: 'x' })).toBe('closed');
    expect(sessionEndKind({ state: 'completed', ended_at: 'x' })).toBe('finished');
    expect(sessionEndKind({ state: 'running', ended_at: '' })).toBe('running');
    expect(sessionEndKind({ state: 'standby' })).toBe('running');
  });
});

describe('止まったカードの主な操作', () => {
  test('続きから開ける物は［続ける］', () => {
    expect(sessionCardPrimary({ resumable: true, resume_blocker: '' })).toBe('continue');
  });
  test('番号の無い物・続きから開く方法の無い AI は「要約で始める」', () => {
    expect(sessionCardPrimary({ resumable: false, resume_blocker: 'no_conversation_id' })).toBe('summary');
    expect(sessionCardPrimary({ resumable: false, resume_blocker: 'provider_cannot_resume' })).toBe('summary');
  });
  test('フォルダが無い物は［続ける］を出さない', () => {
    expect(sessionCardPrimary({ resumable: false, resume_blocker: 'cwd_missing' })).toBe('cwd_missing');
  });
});

describe('［続ける］の答えと画面の動き', () => {
  const live = new Set([12]);
  const isLive = (id: number) => live.has(id);
  const react = (status: number, body: unknown) => resumeReaction(interpretResumeResponse(status, body), isLive);

  test('started: 前の画面を閉じ、新しいセッションの登録を待ってそこを開く。画面からは何も立てない', () => {
    const r = react(200, { ok: true, status: 'started' });
    expect(r).toMatchObject({ close: true, awaitSpawn: true, activate: null, confirm: false, refused: '', messageKey: 'card_resume_started', refresh: true });
  });

  test('already_running: 動いている先へ移る（今の一覧に居るとき）', () => {
    expect(react(200, { ok: true, status: 'already_running', session_id: 12 })).toMatchObject({ close: true, activate: 12, awaitSpawn: false });
    // まだ一覧に届いていなければ移らず、待つよう知らせる。
    expect(react(200, { ok: true, status: 'already_running', session_id: 99 })).toMatchObject({ close: false, activate: null, messageKey: 'card_resume_starting' });
  });

  test('starting: 立ち上げている途中。何もしない', () => {
    expect(react(200, { ok: true, status: 'starting' })).toMatchObject({ close: false, activate: null, awaitSpawn: false, messageKey: 'card_resume_starting' });
  });

  test('確認が要る（risk_confirmation_required）: 確認を出してから送り直す', () => {
    const r = react(400, { ok: false, error: 'risk_confirmation_required', detail: 'x' });
    expect(r).toMatchObject({ confirm: true, close: false, awaitSpawn: false });
  });

  test('開けない（resume_unavailable）: 「要約で始める」に替える', () => {
    expect(react(409, { ok: false, error: 'resume_unavailable', reason: 'no_conversation_id' })).toMatchObject({ refused: 'no_conversation_id', close: false, messageKey: 'card_resume_reason_no_conversation_id' });
    expect(react(409, { ok: false, error: 'resume_unavailable', reason: 'provider_cannot_resume' })).toMatchObject({ refused: 'provider_cannot_resume' });
  });

  test('フォルダが無い（cwd_missing）: 理由を見せて［続ける］を出さない', () => {
    expect(react(400, { ok: false, error: 'cwd_missing', reason: 'cwd_missing' })).toMatchObject({ refused: 'cwd_missing', close: false });
  });

  test('まだ動いている（session_running）: 一覧に居ればそこへ移る', () => {
    expect(react(409, { ok: false, error: 'session_running', session_id: 12 })).toMatchObject({ close: true, activate: 12 });
    expect(react(409, { ok: false, error: 'session_running' })).toMatchObject({ close: false, activate: null, messageKey: 'card_resume_running' });
  });

  test('そのほかの断り', () => {
    expect(react(404, { ok: false, error: 'session_not_found' })).toMatchObject({ messageKey: 'card_resume_not_found', refresh: true });
    expect(react(400, { ok: false, error: 'session_not_resumable', reason: 'child' })).toMatchObject({ messageKey: 'card_resume_not_resumable' });
    expect(react(403, { ok: false, error: 'dashboard_required' })).toMatchObject({ messageKey: 'card_resume_dashboard_required' });
    expect(react(503, { ok: false, error: 'storage_unavailable' })).toMatchObject({ messageKey: 'card_resume_storage_unavailable' });
    const failed = react(500, { ok: false, error: 'boom', detail: 'something broke' });
    expect(failed.messageKey).toBe('card_resume_failed');
    expect(failed.messageVars).toEqual({ detail: 'something broke' });
  });

  test('どの断りでも、画面から AI を立てる動き（awaitSpawn）にならない', () => {
    for (const [status, body] of [
      [400, { error: 'risk_confirmation_required' }], [409, { error: 'resume_unavailable' }], [400, { error: 'cwd_missing' }],
      [409, { error: 'session_running' }], [404, { error: 'session_not_found' }], [403, { error: 'dashboard_required' }],
      [503, { error: 'storage_unavailable' }], [500, {}],
    ] as const) {
      expect(react(status, { ok: false, ...body }).awaitSpawn).toBe(false);
    }
  });
});

describe('前の画面に出す発言', () => {
  test('発言のないページの次に履歴があれば「記録が見つからない」と表示しない', async () => {
    const src = readSource('../src/app/session-card-view.ts');
    const code = moduleBody(src.slice(src.indexOf('async function loadTranscript'), src.indexOf('function decodeBase64Utf8')));
    const current = { card: { session_db_id: 7 }, lines: [], status: '' };
    const pages = [
      { has_more: true, next_cursor: 130, messages: [] },
      { has_more: false, next_cursor: 0, messages: [{ role: 'user', text: 'earlier' }] },
    ];
    const requests: string[] = [];
    const load = runInNewContext(code + '\nloadTranscript', {
      current, transcriptLines, TRANSCRIPT_PAGE: 80, URLSearchParams,
      apiFetch: async (url: string) => { requests.push(url); return { ok: true, json: async () => pages.shift() }; },
      renderBody() {}, renderActions() {}, t: (key: string) => key,
      setStatus: (_view: unknown, text: string) => { current.status = text; },
    });
    await load(current, false);
    expect(current.status).toBe('');
    await load(current, true);
    expect(requests[1]).toContain('cursor=130');
    expect(current.lines).toMatchObject([{ text: 'earlier' }]);
    expect(current.status).toBe('');
  });

  test('考えている途中・隠す物・中身の無い物は出さない。道具の名前は残す', () => {
    const lines = transcriptLines([
      { role: 'user', text: 'hello', ts: '2026-01-02T03:00:00Z' },
      { role: 'assistant', kind: 'thinking', text: 'secret plan' },
      { role: 'assistant', text: '', tools: [{ name: 'Read' }, { name: '' }] },
      { role: 'assistant', text: '   ' },
      { role: 'assistant', text: 'done', presentation: 'hidden' },
      { role: 'assistant', text: 'answer' },
    ]);
    expect(lines.map(line => [line.role, line.text, line.tools])).toEqual([
      ['user', 'hello', []],
      ['ai', '', ['Read']],
      ['ai', 'answer', []],
    ]);
  });

  test('要約で始めるときに写す文は、履歴の「選択を新規 spawn へ」と同じ `[role] 本文` の並び', () => {
    const lines = transcriptLines([{ role: 'user', text: 'Q' }, { role: 'assistant', tools: [{ name: 'Bash' }] }, { role: 'assistant', text: 'A' }]);
    expect(transcriptSummaryText(lines)).toBe('[user] Q\n\n[ai] A');
  });
});
