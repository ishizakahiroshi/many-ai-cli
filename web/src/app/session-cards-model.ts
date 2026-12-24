// session-cards-model.ts — 止まった会話のカード（Hub の /api/session-cards）を、画面が使う形に
// 読み直す純関数だけを置く。DOM にも他のモジュールにも触らない（bun test から直接試すため）。
//
// 決まりの出どころ: plan_session-cards-resume-many-ai-cli.md（C3）。
//   - 止まった物は Hub が新しい順に、設定の本数まで返す。画面は並べ替えの規則を持たない
//     （並べ方は sidebar-tree.ts の buildStoppedCardList が 1 か所で決める）。
//   - ［続ける］の可否は Hub が resumable / resume_blocker で答える。画面は推測しない。
//   - Hub ごと止まった物（hub_restart）と［すべて終了］（user_exit_all）は「止まった」の側。
//     履歴で「DONE」と出さない。

/** Hub が返す止まったカード 1 枚。項目名は Rust の SessionCard（ordinary_spawn/resume.rs）と同じ。 */
export interface SessionCard {
  session_db_id: number;
  provider: string;
  cwd: string;
  /** label か auto_title（空のことがある）。 */
  name: string;
  label: string;
  auto_title: string;
  display_name: string;
  started_at: string;
  ended_at: string;
  last_output_at: string;
  state: string;
  end_reason: string;
  subscription_id: string;
  resumable: boolean;
  /** '' / provider_cannot_resume / no_conversation_id / cwd_missing */
  resume_blocker: string;
  cwd_exists: boolean;
  /** 承認の確認を飛ばす設定で立てた物。続けるときも同じ設定で、もう一度確認が出る。 */
  skips_confirmation: boolean;
  message_count: number;
  log_available: boolean;
  resumed_from: number | null;
  /** Hub がまだその止まったセッションを持っているときの番号（一覧の × のカードと同じ物）。 */
  live_session_id: number | null;
}

/**
 * カードの写しが変わったときに document へ出す知らせ。一覧（session-list.ts・mobile-home.ts）が
 * 受けて描き直す。何も import しないこのファイルに置くのは、受け手が読み込みの瞬間に listener を
 * 付けても循環 import の TDZ に当たらないようにするため。
 */
export const SESSION_CARDS_CHANGED_EVENT = 'many-session-cards-changed';

export const SESSION_CARD_LIMIT_CHOICES: readonly number[] = [10, 20, 30];
export const SESSION_CARD_LIMIT_DEFAULT = 20;

/** 10・20・30 のどれでもなければ既定（20）。Hub の config::session_card_limit と同じ読み方。 */
export function normalizeSessionCardLimit(value: unknown): number {
  const n = Number(value);
  return SESSION_CARD_LIMIT_CHOICES.includes(n) ? n : SESSION_CARD_LIMIT_DEFAULT;
}

const str = (value: unknown): string => (typeof value === 'string' ? value : value == null ? '' : String(value));
const positiveId = (value: unknown): number | null => {
  const n = Number(value);
  return Number.isSafeInteger(n) && n > 0 ? n : null;
};

/** 1 枚を読み直す。番号の無い物は捨てる（押しても何も指せないため）。 */
export function parseSessionCard(raw: unknown): SessionCard | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  const id = positiveId(r.session_db_id);
  if (id === null) return null;
  return {
    session_db_id: id,
    provider: str(r.provider),
    cwd: str(r.cwd),
    name: str(r.name),
    label: str(r.label),
    auto_title: str(r.auto_title),
    display_name: str(r.display_name),
    started_at: str(r.started_at),
    ended_at: str(r.ended_at),
    last_output_at: str(r.last_output_at),
    state: str(r.state),
    end_reason: str(r.end_reason),
    subscription_id: str(r.subscription_id),
    resumable: r.resumable === true,
    resume_blocker: str(r.resume_blocker),
    cwd_exists: r.cwd_exists !== false,
    skips_confirmation: r.skips_confirmation === true,
    message_count: Number.isFinite(Number(r.message_count)) ? Number(r.message_count) : 0,
    log_available: r.log_available === true,
    resumed_from: positiveId(r.resumed_from),
    live_session_id: positiveId(r.live_session_id),
  };
}

/** GET /api/session-cards の答えを読む。形が違えば空（カードを出さない）。 */
export function parseSessionCardsResponse(data: unknown): { limit: number; cards: SessionCard[] } {
  const d = (data && typeof data === 'object') ? data as Record<string, unknown> : {};
  const list = Array.isArray(d.cards) ? d.cards : [];
  const cards: SessionCard[] = [];
  for (const item of list) {
    const card = parseSessionCard(item);
    if (card) cards.push(card);
  }
  return { limit: normalizeSessionCardLimit(d.limit), cards };
}

/**
 * カードの新しさ。Hub の並べ方（repository.rs の ACTIVITY: 最後の出力 → 終わった時刻 → 始めた時刻）
 * と同じ順に見る。読めなければ 0。
 */
export function sessionCardActivityMs(card: Pick<SessionCard, 'last_output_at' | 'ended_at' | 'started_at'>): number {
  for (const value of [card.last_output_at, card.ended_at, card.started_at]) {
    if (!value) continue;
    const ms = Date.parse(value);
    if (Number.isFinite(ms)) return ms;
  }
  return 0;
}

/** フォルダの名前（末尾）。カードの題が空のときの代わりにも使う。 */
export function sessionCardFolderName(cwd: string): string {
  return String(cwd || '').replace(/\\/g, '/').split('/').filter(Boolean).pop() || '';
}

/** カードの題。名前（label か自動の題）→ フォルダの名前 → #番号 の順。 */
export function sessionCardTitle(card: Pick<SessionCard, 'name' | 'cwd' | 'session_db_id'>): string {
  return card.name.trim() || sessionCardFolderName(card.cwd) || `#${card.session_db_id}`;
}

/** 開始時刻からの経過分。読めなければ null（0 分と偽らない）。 */
export function elapsedMinutesSince(startedAt: unknown, nowMs = Date.now()): number | null {
  const start = Date.parse(String(startedAt || ''));
  if (!Number.isFinite(start)) return null;
  return Math.max(0, Math.floor((nowMs - start) / 60000));
}

/** スマホの検索。題・名前・フォルダ・番号のどれかに含まれれば残す。空の検索は全部残す。 */
export function sessionCardMatchesQuery(
  card: Pick<SessionCard, 'session_db_id' | 'name' | 'label' | 'auto_title' | 'display_name' | 'cwd' | 'provider' | 'live_session_id'>,
  query: string,
): boolean {
  const q = String(query || '').trim().toLowerCase();
  if (!q) return true;
  const hay = [
    String(card.session_db_id),
    sessionCardTitle(card),
    card.name,
    card.label,
    card.auto_title,
    card.display_name,
    card.cwd,
    sessionCardFolderName(card.cwd),
    card.provider,
    card.live_session_id == null ? '' : String(card.live_session_id),
  ].join(' ').toLowerCase();
  return hay.includes(q);
}

/**
 * 終わり方の札。履歴とカードの詳しい画面で同じ規則を使う。
 *   running  … まだ終わっていない（ended_at が無く、state も終わりの値でない）
 *   stopped  … Hub ごと止まった（hub_restart）・［すべて終了］（user_exit_all）・画面が離れて止まった
 *              （disconnected、理由は空か idle_timeout）
 *   error    … エラーで止まった
 *   closed   … × で自分で閉じた（dismissed）
 *   finished … AI CLI が自分で終わった（completed など）
 * Hub ごと止まった物を「終わった」「DONE」と出さないのが目的。
 */
export type SessionEndKind = 'running' | 'stopped' | 'error' | 'closed' | 'finished';

const STOPPED_REASONS = new Set(['hub_restart', 'user_exit_all', 'idle_timeout']);
const ENDED_STATES = new Set(['completed', 'error', 'disconnected', 'dismissed', 'done', 'timeout']);

export function sessionEndKind(row: { state?: unknown; end_reason?: unknown; ended_at?: unknown }): SessionEndKind {
  const state = str(row.state).trim();
  const reason = str(row.end_reason).trim();
  const ended = !!str(row.ended_at).trim() || ENDED_STATES.has(state);
  if (!ended) return 'running';
  if (state === 'dismissed') return 'closed';
  if (STOPPED_REASONS.has(reason)) return 'stopped';
  if (state === 'error' || state === 'timeout') return 'error';
  // 止まり方ではない理由（exec_not_found・billing_… など）は、起動や実行の失敗。
  if (reason && state !== 'completed') return 'error';
  if (state === 'disconnected') return 'stopped';
  return 'finished';
}

/** 止まったカードで出す主な操作。cwd_missing は理由だけを見せ、［続ける］を出さない。 */
export type SessionCardPrimary = 'continue' | 'summary' | 'cwd_missing';

export function sessionCardPrimary(card: Pick<SessionCard, 'resumable' | 'resume_blocker'>): SessionCardPrimary {
  if (card.resumable) return 'continue';
  if (card.resume_blocker === 'cwd_missing') return 'cwd_missing';
  return 'summary';
}

/** どの会話か 1 本に決められないときに Hub が返す候補。利用者に選んでもらう。 */
export interface ResumeCandidate { conversation_id: string; title: string; started_at: string }

function parseCandidates(value: unknown): ResumeCandidate[] {
  if (!Array.isArray(value)) return [];
  return value.map(item => {
    const c = (item && typeof item === 'object') ? item as Record<string, unknown> : {};
    return { conversation_id: str(c.conversation_id), title: str(c.title), started_at: str(c.started_at) };
  }).filter(c => c.conversation_id);
}

/** POST /api/session-cards/resume の答えを、画面のすることに写す。 */
export type ResumeResult =
  | { kind: 'choose'; candidates: ResumeCandidate[] }
  | { kind: 'started' }
  | { kind: 'already_running'; sessionId: number }
  | { kind: 'starting' }
  | { kind: 'confirm' }
  | { kind: 'summary'; reason: string }
  | { kind: 'cwd_missing' }
  | { kind: 'running'; sessionId: number | null }
  | { kind: 'not_found' }
  | { kind: 'not_resumable'; reason: string }
  | { kind: 'dashboard_required' }
  | { kind: 'storage_unavailable' }
  | { kind: 'failed'; detail: string };

export function interpretResumeResponse(status: number, body: unknown): ResumeResult {
  const b = (body && typeof body === 'object') ? body as Record<string, unknown> : {};
  const error = str(b.error);
  const reason = str(b.reason);
  if (status >= 200 && status < 300 && b.ok !== false) {
    const kind = str(b.status);
    if (kind === 'already_running') {
      const id = positiveId(b.session_id);
      return id === null ? { kind: 'starting' } : { kind: 'already_running', sessionId: id };
    }
    if (kind === 'starting') return { kind: 'starting' };
    return { kind: 'started' };
  }
  if (reason === 'ambiguous_conversation' || error === 'ambiguous_conversation') {
    const candidates = parseCandidates(b.candidates);
    if (candidates.length) return { kind: 'choose', candidates };
  }
  if (error === 'risk_confirmation_required') return { kind: 'confirm' };
  if (error === 'resume_unavailable') return { kind: 'summary', reason: reason || 'no_conversation_id' };
  if (error === 'cwd_missing') return { kind: 'cwd_missing' };
  if (error === 'session_running') return { kind: 'running', sessionId: positiveId(b.session_id) };
  if (error === 'session_not_found' || status === 404) return { kind: 'not_found' };
  if (error === 'session_not_resumable') return { kind: 'not_resumable', reason };
  if (error === 'dashboard_required' || status === 403) return { kind: 'dashboard_required' };
  if (error === 'storage_unavailable' || status === 503) return { kind: 'storage_unavailable' };
  return { kind: 'failed', detail: str(b.detail) || error || `HTTP ${status}` };
}

/**
 * ［続ける］の答えを受けて画面がすること。DOM を触る側（session-card-view.ts）はこの通りに動くだけ。
 *   close       … 前の画面を閉じる
 *   activate    … そのセッションへ移る（今の一覧に居るときだけ番号が入る）
 *   confirm     … 確認スキップの確認を出し、承諾されたら risk_confirmed: true で送り直す
 *   awaitSpawn  … 新しいセッションの登録（WebSocket）を待ってそこを開く
 *   refused     … 続きから開けない理由。前の画面の主な操作を「要約で始める」に替える
 *   messageKey  … 前の画面（無ければ知らせ）に出す一言の i18n キー。空なら出さない
 *   refresh     … カードを取り直す
 */
export interface ResumeReaction {
  close: boolean;
  activate: number | null;
  confirm: boolean;
  awaitSpawn: boolean;
  refused: '' | 'no_conversation_id' | 'provider_cannot_resume' | 'cwd_missing';
  messageKey: string;
  messageVars?: Record<string, string>;
  refresh: boolean;
}

const NO_REACTION: ResumeReaction = { close: false, activate: null, confirm: false, awaitSpawn: false, refused: '', messageKey: '', refresh: false };

/**
 * isLive は「その番号のセッションが今の一覧に居るか」。居ない先へは移らない（知らせるだけ）。
 * AI を立てるのは Hub が started と答えたときだけで、画面からは何も立てない。
 */
export function resumeReaction(result: ResumeResult, isLive: (id: number) => boolean): ResumeReaction {
  switch (result.kind) {
    case 'choose':
      // 候補を出すのは画面（session-card-view.ts）。ここでは何もしない。
      return { ...NO_REACTION };
    case 'started':
      return { ...NO_REACTION, close: true, awaitSpawn: true, messageKey: 'card_resume_started', refresh: true };
    case 'already_running':
      return isLive(result.sessionId)
        ? { ...NO_REACTION, close: true, activate: result.sessionId, messageKey: 'card_resume_already_running' }
        : { ...NO_REACTION, messageKey: 'card_resume_starting', refresh: true };
    case 'starting':
      return { ...NO_REACTION, messageKey: 'card_resume_starting' };
    case 'confirm':
      return { ...NO_REACTION, confirm: true };
    case 'summary': {
      const reason = result.reason === 'provider_cannot_resume' ? 'provider_cannot_resume' : 'no_conversation_id';
      return { ...NO_REACTION, refused: reason, messageKey: `card_resume_reason_${reason}` };
    }
    case 'cwd_missing':
      return { ...NO_REACTION, refused: 'cwd_missing', messageKey: 'card_resume_reason_cwd_missing' };
    case 'running':
      return result.sessionId !== null && isLive(result.sessionId)
        ? { ...NO_REACTION, close: true, activate: result.sessionId, messageKey: 'card_resume_already_running' }
        : { ...NO_REACTION, messageKey: 'card_resume_running' };
    case 'not_found':
      return { ...NO_REACTION, messageKey: 'card_resume_not_found', refresh: true };
    case 'not_resumable':
      return { ...NO_REACTION, messageKey: 'card_resume_not_resumable' };
    case 'dashboard_required':
      return { ...NO_REACTION, messageKey: 'card_resume_dashboard_required' };
    case 'storage_unavailable':
      return { ...NO_REACTION, messageKey: 'card_resume_storage_unavailable' };
    case 'failed':
    default:
      return { ...NO_REACTION, messageKey: 'card_resume_failed', messageVars: { detail: (result as { detail?: string }).detail || '' } };
  }
}

/** 前の画面に出す 1 発言。/api/agent-chat と同じ形の messages を読み直したもの。 */
export interface TranscriptLine {
  role: 'user' | 'ai';
  text: string;
  tools: string[];
  ts: string;
}

/** 考えている途中・隠す物・中身の無い物を除いて、見せる発言だけにする。 */
export function transcriptLines(messages: unknown): TranscriptLine[] {
  if (!Array.isArray(messages)) return [];
  const out: TranscriptLine[] = [];
  for (const raw of messages) {
    if (!raw || typeof raw !== 'object') continue;
    const m = raw as Record<string, unknown>;
    const kind = str(m.kind);
    if (kind === 'thinking' || kind === 'sidechain' || str(m.presentation) === 'hidden') continue;
    const text = str(m.text).trim();
    const tools = Array.isArray(m.tools)
      ? m.tools.map(tool => str((tool as Record<string, unknown> | null)?.name).trim()).filter(Boolean)
      : [];
    if (!text && tools.length === 0) continue;
    out.push({ role: str(m.role) === 'user' ? 'user' : 'ai', text, tools, ts: str(m.ts) });
  }
  return out;
}

/** 「要約で始める」でクリップボードへ写す文。履歴の「選択を新規 spawn へ」と同じ `[role] 本文` の並び。 */
export function transcriptSummaryText(lines: TranscriptLine[]): string {
  return lines.filter(line => line.text).map(line => `[${line.role}] ${line.text}`).join('\n\n');
}

// ---- 最近の会話タブ（plan_recent-conversations-tab.md の C3） --------------------------
// GET /api/session-cards?view=all の答え。閉じた会話も 1 会話 1 枚で返る。

export const RECENT_DEFAULT_COUNT = 20;
export const RECENT_MAX_COUNT = 10_000;
export const RECENT_MAX_QUERY = 200;

export interface RecentCard extends SessionCard {
  /** 利用者が付けた名前か最初の依頼文（空のことがある）。 */
  title: string;
  /** 最後のやり取り 1 行。読めなければ空。 */
  last_line: string;
  pinned: boolean;
  folder: string;
  /** 並び順の時刻。 */
  activity_at: string;
}

export interface RecentList {
  total: number;
  matched: number;
  /** 記録をまだ読み終えていない数。0 より大きければ少し待って取り直す。 */
  pending: number;
  pinned: RecentCard[];
  cards: RecentCard[];
}

function parseRecentCard(raw: unknown): RecentCard | null {
  const card = parseSessionCard(raw);
  if (!card) return null;
  const r = raw as Record<string, unknown>;
  return {
    ...card,
    title: str(r.title),
    last_line: str(r.last_line),
    pinned: r.pinned === true,
    folder: str(r.folder) || sessionCardFolderName(card.cwd),
    activity_at: str(r.activity_at) || card.last_output_at || card.ended_at || card.started_at,
  };
}

export function parseRecentResponse(data: unknown): RecentList {
  const d = (data && typeof data === 'object') ? data as Record<string, unknown> : {};
  const list = (value: unknown) => (Array.isArray(value) ? value : [])
    .map(parseRecentCard).filter((card): card is RecentCard => card !== null);
  const pinned = list(d.pinned);
  const cards = list(d.cards);
  const count = (value: unknown, fallback: number) => {
    const n = Number(value);
    return Number.isSafeInteger(n) && n >= 0 ? n : fallback;
  };
  const shown = pinned.length + cards.length;
  const total = count(d.total, shown);
  return { total, matched: count(d.matched, total), pending: count(d.pending, 0), pinned, cards };
}

/**
 * 記録を読み終えていない会話があるときの、次の取り直しまでの時間。進まない回が続くほど
 * 間を空け、20 回で止める（null）。
 */
export function recentRetryDelay(stalled: number): number | null {
  if (stalled >= 20) return null;
  return Math.min(1200 * 2 ** Math.max(0, stalled - 3), 30000);
}

/** 件数の欄の値。読めない値と 1 未満は既定（20）、上限を超えたら上限。 */
export function normalizeRecentCount(value: unknown): number {
  const n = Math.floor(Number(value));
  if (!Number.isFinite(n) || n < 1) return RECENT_DEFAULT_COUNT;
  return Math.min(n, RECENT_MAX_COUNT);
}

export function recentQueryPath(count: number, query: string): string {
  const params = new URLSearchParams({ view: 'all', limit: String(normalizeRecentCount(count)) });
  const q = Array.from(query.trim()).slice(0, RECENT_MAX_QUERY).join('');
  if (q) params.set('q', q);
  return `/api/session-cards?${params}`;
}

/** 前に居たタブの印。名前が絵文字で始まればその 1 文字、そうでなければ名前そのもの（CSS が切り詰める）。 */
export function tabMark(name: string): string {
  const trimmed = String(name || '').trim();
  const Segmenter = (Intl as any).Segmenter;
  const first: string = Segmenter
    ? (new Segmenter().segment(trimmed)[Symbol.iterator]().next().value?.segment || '')
    : (Array.from(trimmed)[0] || '');
  return /\p{Extended_Pictographic}|\p{Regional_Indicator}/u.test(first) ? first : trimmed;
}
