// session-card-view.ts — 止まった会話のカードの「前の画面」と［続ける］、「最近の会話」の 🕘 タブ。
//
// 目指す形（plan_session-cards-resume-many-ai-cli.md の A5・B1・B2・B4・B6）:
//   - カードを押すと、AI を立てずに前のやり取りをすぐ見せる（GET /api/session-cards/transcript。
//     AI CLI 自身の会話の記録を、Hub が秘密を伏せて読む）
//   - ［続ける］を押したときだけ、その 1 本を続きから立てる（POST /api/session-cards/resume）。
//     何も送らずに入力待ちで開く。確認スキップで立てた物は、/api/spawn と同じ確認を出してから
//   - 続きから開けない物（AI 側の会話の番号が無い・続きから開く方法の無い AI）は［続ける］の代わりに
//     「要約で始める」を出す。動きは履歴の「選択を新規 spawn へ」と同じ（前のやり取りを
//     クリップボードへ写し、同じ AI・同じフォルダで新しいセッションの画面を開く）
//   - フォルダが無い物は理由を見せ、［続ける］を出さない
//
// 置き場: 画面全体に重ねる枠（.aac-wheel-overlay）に、共通の ui-modal（lg）を載せる。
// native の <dialog> にしないのは、確認スキップの確認（settings.ts の appConfirm）が
// #model-picker-overlay に出るため。top layer の dialog の下に隠れて押せなくなる。
// この枠は #model-picker-overlay より下（z-index）に置く。
import { t } from '../i18n.js';
import { apiFetch, escapeHtml, formatLastOutputAt, showToast } from './util.js';
import { sessions } from './state.js';
import { activateSession } from './session-list.js';
import { appConfirm } from './settings.js';
import { dismissSession } from '../app.js';
import { beginTrackedSpawn, captureSpawnTab, waitForTrackedSpawn } from './session-spawn-tracker.js';
import { SESSION_LIST_TAB_CHOSEN_EVENT, selectedSessionListTabId, sessionListTabName, sessionListTabsOfConversations, showSessionListTab } from './session-list-tabs.js';
import { isDetachedTabView } from './detached-view-mode.js';
import { requestMainWindow } from './window-channel.js';
import { providerDisplayName, providerIconHtml } from './provider-icon.js';
import { confirmationLabels } from './confirmation-labels.js';
import { uiButtonClass, uiModalClass } from './ui-components.js';
import { SESSION_CARDS_REFETCHED_EVENT, refreshSessionCards, sessionCardsSnapshot } from './session-cards.js';
import {
  RECENT_DEFAULT_COUNT,
  interpretResumeResponse,
  normalizeRecentCount,
  parseRecentResponse,
  recentQueryPath, recentRetryDelay,
  tabMark,
  resumeReaction,
  sessionCardPrimary,
  sessionCardTitle,
  sessionEndKind,
  transcriptLines,
  transcriptSummaryText,
  type RecentCard,
  type RecentList,
  type ResumeCandidate,
  type ResumeResult,
  type SessionCard,
  type TranscriptLine,
} from './session-cards-model.js';

const TRANSCRIPT_PAGE = 80;
const LOG_TAIL_BYTES = 64 * 1024;

interface ViewState {
  card: SessionCard;
  overlay: HTMLElement;
  body: HTMLElement;
  status: HTMLElement;
  actions: HTMLElement;
  origin: HTMLElement | null;
  lines: TranscriptLine[];
  cursor: number | null;
  hasMore: boolean;
  loading: boolean;
  busy: boolean;
  /** Hub が「続きから開けない」と答えた理由（［続ける］を押した後に分かったとき）。 */
  refused: string;
  /** 「要約で始める」を押したときに、起動画面を開く前にすること（行き先のタブを選ぶ）。 */
  beforeSummary?: () => void;
  onKey: (event: KeyboardEvent) => void;
}

let current: ViewState | null = null;

export function closeSessionCardView(): void {
  const view = current;
  if (!view) return;
  current = null;
  document.removeEventListener('keydown', view.onKey, true);
  view.overlay.remove();
  if (view.origin?.isConnected) {
    try { view.origin.focus(); } catch (_) { /* 戻せなくても閉じる */ }
  }
}

function endLabel(card: SessionCard): string {
  return t(`session_end_kind_${sessionEndKind(card)}`);
}

function reasonText(reason: string): string {
  if (reason === 'cwd_missing') return t('card_resume_reason_cwd_missing');
  if (reason === 'provider_cannot_resume') return t('card_resume_reason_provider_cannot_resume');
  return t('card_resume_reason_no_conversation_id');
}

function setStatus(view: ViewState, text: string): void {
  view.status.textContent = text;
  view.status.hidden = !text;
}

function lineHtml(card: SessionCard, line: TranscriptLine): string {
  const who = line.role === 'user'
    ? t('card_resume_role_user')
    : (providerDisplayName(card.provider) || card.provider || t('card_resume_role_ai'));
  const when = line.ts ? ` · ${escapeHtml(formatLastOutputAt(line.ts))}` : '';
  const tools = line.tools.length ? `<small class="card-resume-tools">${escapeHtml(t('card_resume_tools', { names: line.tools.join(', ') }))}</small>` : '';
  const text = line.text ? `<pre>${escapeHtml(line.text)}</pre>` : '';
  return `<div class="history-message card-resume-line card-resume-line--${line.role}"><span><small>${escapeHtml(who)}${when}</small>${text}${tools}</span></div>`;
}

function renderBody(view: ViewState, keepBottom: boolean): void {
  const body = view.body;
  const prevHeight = body.scrollHeight;
  const prevTop = body.scrollTop;
  const parts: string[] = [];
  if (view.hasMore) {
    parts.push(`<button type="button" class="${uiButtonClass('quiet', 'compact')} card-resume-older" data-card-resume-older ${view.loading ? 'disabled' : ''}>${escapeHtml(t('card_resume_older'))}</button>`);
  }
  if (view.lines.length) {
    parts.push(`<div class="history-transcript">${view.lines.map(line => lineHtml(view.card, line)).join('')}</div>`);
  } else if (view.loading) {
    parts.push(`<p class="history-empty">${escapeHtml(t('card_resume_loading'))}</p>`);
  }
  body.innerHTML = parts.join('');
  body.querySelector<HTMLButtonElement>('[data-card-resume-older]')?.addEventListener('click', () => { void loadTranscript(view, true); });
  if (keepBottom) body.scrollTop = body.scrollHeight;
  else body.scrollTop = prevTop + (body.scrollHeight - prevHeight);
}

async function loadTranscript(view: ViewState, older: boolean): Promise<void> {
  if (view.loading) return;
  view.loading = true;
  if (!older) renderBody(view, true);
  const params = new URLSearchParams({ session_db_id: String(view.card.session_db_id), limit: String(TRANSCRIPT_PAGE) });
  if (older && view.cursor !== null) params.set('cursor', String(view.cursor));
  try {
    const res = await apiFetch(`/api/session-cards/transcript?${params}`);
    if (current !== view) return;
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(String(data?.error || res.status));
    const lines = transcriptLines(data?.messages);
    view.lines = older ? [...lines, ...view.lines] : lines;
    const next = Number(data?.next_cursor);
    view.hasMore = data?.has_more === true && Number.isFinite(next) && next > 0;
    view.cursor = view.hasMore ? next : null;
    view.loading = false;
    renderBody(view, !older);
    if (!view.lines.length) setStatus(view, t('card_resume_empty'));
  } catch (_) {
    if (current !== view) return;
    view.loading = false;
    renderBody(view, true);
    if (!view.lines.length) setStatus(view, t('card_resume_load_failed'));
  }
  renderActions(view);
}

function decodeBase64Utf8(b64: string): string {
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new TextDecoder('utf-8').decode(bytes);
}

// 端末の記録から色や移動の制御を除いて、読める文字だけにする（表示専用。送らない）。
function plainTerminalText(raw: string): string {
  return raw
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, '')
    .replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '')
    .replace(/\x1b[@-Z\\-_]/g, '')
    .replace(/\r\n?/g, '\n')
    .replace(/[\x00-\x08\x0b-\x1f\x7f]/g, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

async function showTerminalLog(view: ViewState): Promise<void> {
  const params = new URLSearchParams({ session_db_id: String(view.card.session_db_id), limit: String(LOG_TAIL_BYTES) });
  try {
    const res = await apiFetch(`/api/session-log?${params}`);
    if (current !== view) return;
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(String(data?.error || res.status));
    let text = plainTerminalText(decodeBase64Utf8(String(data?.data_b64 || '')));
    // 末尾だけ読んだので、最初の途中の行は捨てる。
    if (Number(data?.offset) > 0) text = text.slice(text.indexOf('\n') + 1);
    view.body.innerHTML = `<pre class="card-resume-log">${escapeHtml(text || t('card_resume_empty'))}</pre>`;
    view.body.scrollTop = view.body.scrollHeight;
    setStatus(view, '');
  } catch (_) {
    if (current !== view) return;
    setStatus(view, t('card_resume_load_failed'));
  }
}

function actionButton(label: string, variant: 'primary' | 'secondary' | 'quiet', run: () => void, extraClass = ''): HTMLButtonElement {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = `${uiButtonClass(variant, 'regular')}${extraClass ? ` ${extraClass}` : ''}`;
  b.textContent = label;
  b.addEventListener('click', run);
  return b;
}

/** 前の画面の下の段。否定（閉じる）を先、実行（続ける / 要約で始める）を後に置く。 */
function renderActions(view: ViewState): void {
  const card = view.card;
  const actions = view.actions;
  // 読み込みが終わるたびに作り直すので、キーボードで段の中にいた人のフォーカスを主な操作へ戻す。
  const hadFocus = actions.contains(document.activeElement);
  actions.replaceChildren();
  actions.appendChild(actionButton(confirmationLabels('close').accept, 'secondary', closeSessionCardView));
  const liveId = card.live_session_id;
  if (liveId !== null && sessions.has(liveId)) {
    actions.appendChild(actionButton(t('card_resume_open_terminal'), 'quiet', () => {
      closeSessionCardView();
      activateSession(liveId);
    }));
  }
  if (card.log_available) {
    actions.appendChild(actionButton(t('card_resume_show_log'), 'quiet', () => { void showTerminalLog(view); }));
  }
  const primary = view.refused
    ? (view.refused === 'cwd_missing' ? 'cwd_missing' : 'summary')
    : sessionCardPrimary(card);
  if (primary === 'continue') {
    const b = actionButton(confirmationLabels('continue').accept, 'primary', () => { void continueFromView(view); }, 'card-resume-continue');
    b.disabled = view.busy;
    actions.appendChild(b);
  } else {
    // 番号の無い物・フォルダの無い物。フォルダが無い物も、新しいセッションの画面で別のフォルダを
    // 選び直せるので「要約で始める」は出す（［続ける］は出さない）。
    const b = actionButton(t('card_resume_summary'), primary === 'summary' ? 'primary' : 'secondary', () => {
      view.beforeSummary?.();
      startFromSummary(card.provider, card.cwd, transcriptSummaryText(view.lines));
      closeSessionCardView();
    });
    b.disabled = view.busy || view.loading;
    actions.appendChild(b);
  }
  if (hadFocus) (actions.querySelector('button:last-child') as HTMLButtonElement | null)?.focus();
}

function headerHtml(card: SessionCard): string {
  const title = sessionCardTitle(card);
  const provider = providerDisplayName(card.provider) || card.provider;
  const when = formatLastOutputAt(card.last_output_at || card.ended_at || card.started_at);
  const meta = [provider, endLabel(card), when].filter(Boolean).join(' · ');
  const skip = card.skips_confirmation
    ? `<span class="stopped-card-skip" title="${escapeHtml(t('session_cards_skip_tooltip'))}">${escapeHtml(t('session_cards_skip_badge'))}</span>`
    : '';
  return `<div class="ui-modal__title card-resume-title" id="card-resume-title">${card.provider ? providerIconHtml(card.provider, 18) : ''}<span>${escapeHtml(title)}</span>${skip}</div>`
    + `<div class="card-resume-meta">${escapeHtml(meta)}</div>`
    + (card.cwd ? `<div class="card-resume-path" title="${escapeHtml(card.cwd)}">${escapeHtml(card.cwd)}</div>` : '');
}

function noteText(view: ViewState): string {
  const card = view.card;
  const reason = view.refused || (sessionCardPrimary(card) === 'continue' ? '' : card.resume_blocker);
  if (!reason) return t('card_resume_hint_continue');
  return `${reasonText(reason)} ${t('card_resume_summary_hint')}`;
}

function refreshNote(view: ViewState): void {
  const note = view.overlay.querySelector<HTMLElement>('.card-resume-note');
  if (note) note.textContent = noteText(view);
}

/**
 * 止まったカードの前の画面を開く。AI はまだ立てない。
 * origin は閉じたときにフォーカスを戻す要素（押したカード）。
 */
export function openSessionCardView(card: SessionCard, origin: HTMLElement | null = null, options: { beforeSummary?: () => void } = {}): void {
  closeSessionCardView();
  const overlay = document.createElement('div');
  overlay.className = 'card-resume-overlay aac-wheel-overlay';
  overlay.innerHTML =
    `<section class="${uiModalClass('lg')} card-resume-panel" role="dialog" aria-modal="true" aria-labelledby="card-resume-title">`
    + `<header class="card-resume-head">${headerHtml(card)}<p class="card-resume-note"></p></header>`
    + `<div class="card-resume-body" data-wheel-native></div>`
    + `<p class="card-resume-status" role="status" aria-live="polite" hidden></p>`
    + `<div class="ui-modal__actions card-resume-actions"></div>`
    + `</section>`;
  const view: ViewState = {
    card,
    overlay,
    body: overlay.querySelector('.card-resume-body') as HTMLElement,
    status: overlay.querySelector('.card-resume-status') as HTMLElement,
    actions: overlay.querySelector('.card-resume-actions') as HTMLElement,
    origin,
    lines: [],
    cursor: null,
    hasMore: false,
    loading: false,
    busy: false,
    refused: '',
    beforeSummary: options.beforeSummary,
    onKey: (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || current !== view) return;
      // 確認スキップの確認（#model-picker-overlay）が上に出ている間は、そちらが Esc を受ける。
      const confirmOverlay = document.getElementById('model-picker-overlay');
      if (confirmOverlay && !confirmOverlay.hidden) return;
      if (document.querySelector('.card-resume-choose')) return;
      event.preventDefault();
      event.stopPropagation();
      closeSessionCardView();
    },
  };
  overlay.addEventListener('click', (event) => { if (event.target === overlay) closeSessionCardView(); });
  document.addEventListener('keydown', view.onKey, true);
  document.body.appendChild(overlay);
  current = view;
  refreshNote(view);
  renderActions(view);
  (view.actions.querySelector('.card-resume-continue') as HTMLButtonElement | null
    || view.actions.querySelector('button:last-child') as HTMLButtonElement | null)?.focus();
  void loadTranscript(view, false);
}

// ---- ［続ける］ ---------------------------------------------------------------------

interface ResumeOptions {
  /** 確認スキップの確認に答えた後の送り直し。 */
  riskConfirmed?: boolean;
  /** 送り直しのときは同じ依頼の番号を使う（新しいセッションと押した操作を結ぶため）。 */
  requestId?: string;
  /** 候補から選んだ AI 側の会話の番号。 */
  conversationId?: string;
}

/** POST /api/session-cards/resume を 1 回送る。 */
async function postResume(dbId: number, riskConfirmed: boolean, requestId: string, conversationId = ''): Promise<ResumeResult> {
  try {
    const res = await apiFetch('/api/session-cards/resume', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ db_session_id: dbId, risk_confirmed: riskConfirmed, client_request_id: requestId,
        ...(conversationId ? { conversation_id: conversationId } : {}) }),
    });
    const data = await res.json().catch(() => ({}));
    return interpretResumeResponse(res.status, data);
  } catch (error) {
    return { kind: 'failed', detail: String(error instanceof Error ? error.message : error) };
  }
}

/**
 * 答えに応じて画面を動かす（何をするかは session-cards-model.ts の resumeReaction が決める）。
 * ここでは AI を立てない（立てるのは Hub が started と答えたときだけ）。
 * 戻り値の message は、前の画面へ出す一言（閉じるときは知らせで出す）。
 */
function settleResume(card: SessionCard, result: ResumeResult, requestId: string): ResumeOutcome {
  const reaction = resumeReaction(result, id => sessions.has(id));
  const message = reaction.messageKey ? t(reaction.messageKey, reaction.messageVars) : '';
  if (reaction.refresh) refreshSessionCards(reaction.awaitSpawn ? 250 : 0);
  if (reaction.activate !== null) activateSession(reaction.activate);
  if (reaction.awaitSpawn) {
    // 新しいセッションが登録されたら、そこを開く（今の spawn と同じく WebSocket で現れる）。
    void waitForTrackedSpawn(requestId).then((ids) => {
      if (!ids.length) { showToast(t('spawn_correlation_unavailable')); return; }
      activateSession(ids[0]);
      // Hub がまだ持っていた止まったセッション（× のカード）は、続きの新しいカードと
      // 2 枚にならないよう一覧から外す。終わった行には印を付けない（履歴はそのまま）。
      const old = card.live_session_id;
      if (old !== null && old !== ids[0] && sessions.has(old)) dismissSession(old);
      refreshSessionCards();
    });
  }
  if (reaction.close) {
    if (message) showToast(message);
    return { message: '', close: true, started: reaction.awaitSpawn };
  }
  return { message, close: false, refused: reaction.refused || undefined };
}

interface ResumeOutcome { message: string; close: boolean; refused?: string; started?: boolean }

/**
 * ［続ける］の本体。前の画面からも、履歴からも、ここを通る。
 * 確認スキップで立てた物は、/api/spawn と同じ確認（full_allow_confirm_message）を出してから
 * risk_confirmed を付けて送り直す（近道で自動的に通さない）。
 */
export async function resumeSessionCard(card: SessionCard, options: ResumeOptions = {}): Promise<ResumeOutcome> {
  let requestId = options.requestId || '';
  if (!requestId) {
    try { requestId = beginTrackedSpawn(1, captureSpawnTab()); }
    catch (error) { return { message: String(error instanceof Error ? error.message : error), close: false }; }
  }
  const result = await postResume(card.session_db_id, !!options.riskConfirmed, requestId, options.conversationId);
  if (result.kind === 'choose') {
    // 1 本に決められないときは勝手に選ばない。選び直してもまた決められなければそこで止める。
    if (options.conversationId) return { message: t('card_resume_failed', { detail: 'ambiguous_conversation' }), close: false };
    const conversationId = await chooseConversation(result.candidates);
    if (!conversationId) return { message: '', close: false };
    return resumeSessionCard(card, { ...options, requestId, conversationId });
  }
  if (resumeReaction(result, id => sessions.has(id)).confirm) {
    // 送り直しでもう一度「確認が要る」と返ったら、そこで止める（確認を繰り返さない）。
    if (options.riskConfirmed) return { message: t('card_resume_failed', { detail: 'risk_confirmation_required' }), close: false };
    const agreed = await appConfirm({ action: 'launch', message: t('full_allow_confirm_message'), kind: 'danger' });
    if (!agreed) return { message: '', close: false };
    return resumeSessionCard(card, { ...options, riskConfirmed: true, requestId });
  }
  return settleResume(card, result, requestId);
}

async function continueFromView(view: ViewState): Promise<void> {
  if (view.busy) return;
  view.busy = true;
  setStatus(view, '');
  renderActions(view);
  const outcome = await resumeSessionCard(view.card);
  if (current !== view) return;
  view.busy = false;
  if (outcome.close) { closeSessionCardView(); return; }
  if (outcome.refused) {
    // 開けない理由は上の説明に出す（同じ文を下にも重ねない）。主な操作は「要約で始める」に替わる。
    view.refused = outcome.refused;
    refreshNote(view);
    setStatus(view, '');
  } else {
    setStatus(view, outcome.message);
  }
  renderActions(view);
}

/**
 * 履歴の行から［続ける］を押したとき。行は /api/session-history の形（id が行の番号）。
 * 続きから開けないと Hub が答えたら、その理由を知らせる（履歴には「選択を新規 spawn へ」がある）。
 */
export async function resumeFromHistoryRow(row: { id?: unknown; provider?: unknown; cwd?: unknown; label?: unknown; title?: unknown }): Promise<void> {
  const id = Number(row.id);
  if (!Number.isSafeInteger(id) || id <= 0) return;
  // 一覧にカードがあれば、その写し（Hub がまだ持っている × のカードとの結び付き live_session_id を含む）を使う。
  // 続きが立ったあとに古い × のカードを外し、2 枚にしないため。
  const known = sessionCardsSnapshot().find(card => card.session_db_id === id);
  const card: SessionCard = known || {
    session_db_id: id,
    provider: String(row.provider || ''),
    cwd: String(row.cwd || ''),
    name: String(row.label || row.title || ''),
    label: String(row.label || ''),
    auto_title: '',
    display_name: '',
    started_at: '',
    ended_at: '',
    last_output_at: '',
    state: '',
    end_reason: '',
    subscription_id: '',
    resumable: true,
    resume_blocker: '',
    cwd_exists: true,
    skips_confirmation: false,
    message_count: 0,
    log_available: false,
    resumed_from: null,
    live_session_id: null,
  };
  const outcome = await resumeSessionCard(card);
  if (outcome.refused) {
    showToast(`${outcome.message} ${t('history_resume_summary_hint')}`, undefined, 5000);
  } else if (outcome.message) {
    showToast(outcome.message, undefined, 4000);
  }
}

// ---- 要約で始める ---------------------------------------------------------------------

/**
 * 前のやり取りをクリップボードへ写し、同じ AI・同じフォルダで新しいセッションの画面を開く。
 * 履歴の「選択を新規 spawn へ」と同じ動き。起動はしない（起動のボタンは人が押す）。
 */
export function startFromSummary(provider: string, cwd: string, text: string): void {
  if (text) navigator.clipboard?.writeText(text).catch(() => {});
  if (isDetachedTabView()) {
    // 別窓では起動画面（サイドバーの中にある）を隠しているので、本体の窓で開いてもらう。
    void requestMainWindow({ type: 'open-spawn', provider, cwd }).then((ok) => {
      showToast(ok ? t('card_resume_summary_copied_main') : t('detached_main_window_missing'), undefined, ok ? 1800 : 4000);
    });
    return;
  }
  const open = (window as any).openSpawnFor;
  if (typeof open === 'function') open(provider, cwd);
  showToast(t(text ? 'card_resume_summary_copied' : 'card_resume_summary_opened'));
}


// ---- どの会話かを選んでもらう ------------------------------------------------------

function chooseConversation(candidates: ResumeCandidate[]): Promise<string> {
  return new Promise(resolve => {
    const overlay = document.createElement('div');
    overlay.className = 'card-resume-overlay card-resume-choose aac-wheel-overlay';
    overlay.innerHTML =
      `<section class="${uiModalClass('sm')} card-resume-choose-panel" role="dialog" aria-modal="true" aria-labelledby="card-resume-choose-title">`
      + `<div class="ui-modal__title" id="card-resume-choose-title">${escapeHtml(t('recent_choose_title'))}</div>`
      + `<p class="card-resume-note">${escapeHtml(t('recent_choose_note'))}</p>`
      + `<div class="card-resume-choices" data-wheel-native></div>`
      + `<div class="ui-modal__actions"></div></section>`;
    const origin = document.activeElement as HTMLElement | null;
    const finish = (id: string) => {
      document.removeEventListener('keydown', onKey, true);
      overlay.remove();
      if (origin?.isConnected) origin.focus();
      resolve(id);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      finish('');
    };
    const list = overlay.querySelector('.card-resume-choices') as HTMLElement;
    for (const candidate of candidates) {
      const when = candidate.started_at ? ` · ${formatLastOutputAt(candidate.started_at)}` : '';
      const b = actionButton(`${candidate.title || candidate.conversation_id}${when}`, 'secondary', () => finish(candidate.conversation_id), 'ui-button--menu-item');
      list.appendChild(b);
    }
    overlay.querySelector('.ui-modal__actions')!.appendChild(actionButton(confirmationLabels('close').accept, 'secondary', () => finish('')));
    overlay.addEventListener('click', event => { if (event.target === overlay) finish(''); });
    document.addEventListener('keydown', onKey, true);
    document.body.appendChild(overlay);
    (list.querySelector('button') as HTMLButtonElement | null)?.focus();
  });
}

// ---- 最近の会話タブ（plan_recent-conversations-tab.md の C3） --------------------------
//
// タブの列の 🕘 を押すと、一覧（#sessions）の代わりに閉じた物も含む全部の会話を出す。
// 中身は Hub の GET /api/session-cards?view=all が正本で、絞り込みも件数も Hub が決める。
// 絞り込みと件数の欄は一度だけ作り、下の一覧（results）だけを描き直す（日本語の変換を切らない）。
// カードを押すと前に居たタブ、タブの列へドラッグするとそのタブで、続きから開く。

const RECENT_DRAG = 'application/x-many-ai-cli-recent-conversation';
let recentOpen = false;
let recentCount = RECENT_DEFAULT_COUNT;
let recentQuery = '';
let recentList: RecentList | null = null;
let recentSignature = '';
let recentGeneration = 0;
let recentTimer: ReturnType<typeof setTimeout> | null = null;
// 取り直しても読み残しが減らなかった回数と、直前の読み残し。
let recentStalled = 0;
let recentPending = 0;
let recentDragged: RecentCard | null = null;
let recentOpening = false;

function recentPanel(): HTMLElement | null { return document.getElementById('recent-conversations'); }
function recentPart<T extends HTMLElement>(name: string): T | null {
  return recentPanel()?.querySelector<T>(`[data-recent="${name}"]`) || null;
}

function setRecentOpen(open: boolean): void {
  const panel = recentPanel();
  if (!panel || recentOpen === open) return;
  recentOpen = open;
  panel.hidden = !open;
  document.getElementById('session-list')?.classList.toggle('recent-open', open);
  document.getElementById('session-list-recent')?.setAttribute('aria-pressed', String(open));
  if (open) {
    if (!panel.firstChild) buildRecentShell(panel);
    recentSignature = '';
    recentStalled = 0;
    renderRecent();
    void loadRecent();
  } else if (recentTimer) {
    clearTimeout(recentTimer);
    recentTimer = null;
  }
}

function buildRecentShell(panel: HTMLElement): void {
  panel.innerHTML =
    `<div class="recent-head"><span class="recent-title">${escapeHtml(t('session_cards_heading'))}</span>`
    + `<label class="recent-count-label"><input type="number" class="ui-input recent-count" data-recent="count" min="1" step="1" aria-label="${escapeHtml(t('recent_count_label'))}">`
    + `<span data-recent="total"></span></label></div>`
    + `<input type="search" class="ui-input recent-search" data-recent="search" maxlength="200" placeholder="${escapeHtml(t('recent_search_placeholder'))}" aria-label="${escapeHtml(t('recent_search_placeholder'))}">`
    + `<p class="recent-hint">${escapeHtml(t('recent_hint'))}</p>`
    + `<div class="recent-results" data-recent="results"></div>`;
  const count = recentPart<HTMLInputElement>('count')!;
  const search = recentPart<HTMLInputElement>('search')!;
  count.value = String(recentCount);
  search.value = recentQuery;
  count.addEventListener('change', () => {
    recentCount = normalizeRecentCount(count.value);
    count.value = String(recentCount);
    recentStalled = 0;
    void loadRecent();
  });
  search.addEventListener('input', () => {
    recentQuery = search.value;
    recentStalled = 0;
    scheduleRecent(200);
  });
}

function scheduleRecent(delayMs: number): void {
  if (!recentOpen) return;
  if (recentTimer) clearTimeout(recentTimer);
  recentTimer = setTimeout(() => { recentTimer = null; void loadRecent(); }, delayMs);
}

async function loadRecent(): Promise<void> {
  if (recentTimer) { clearTimeout(recentTimer); recentTimer = null; }
  const mine = ++recentGeneration;
  try {
    const res = await apiFetch(recentQueryPath(recentCount, recentQuery));
    if (mine !== recentGeneration) return;
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const list = parseRecentResponse(await res.json());
    if (mine !== recentGeneration) return;
    recentList = list;
    renderRecent();
    // 記録を読み終えていない会話がある間は、少し待って取り直す。
    recentStalled = list.pending < recentPending ? 0 : recentStalled + 1;
    recentPending = list.pending;
    const delay = list.pending > 0 ? recentRetryDelay(recentStalled) : null;
    if (delay !== null) scheduleRecent(delay);
  } catch (_) {
    if (mine !== recentGeneration) return;
    if (!recentList) renderRecent(t('recent_load_failed'));
    else showToast(t('recent_load_failed'));
  }
}

function recentSection(text: string): HTMLElement {
  const el = document.createElement('div');
  el.className = 'recent-section';
  el.textContent = text;
  return el;
}

function renderRecent(failure = ''): void {
  const results = recentPart('results');
  // ドラッグ中に掴んでいるカードを作り直すと、dragend が届かなくなる。
  if (!recentOpen || !results || recentDragged) return;
  const total = recentPart('total')!;
  const list = recentList;
  if (!list) {
    total.textContent = '';
    results.replaceChildren(recentSection(failure || t('card_resume_loading')));
    return;
  }
  total.textContent = recentQuery.trim()
    ? t('recent_matched', { n: list.matched })
    : t('recent_total', { n: list.total });
  const all = [...list.pinned, ...list.cards];
  const tabs = sessionListTabsOfConversations(all);
  const signature = JSON.stringify([list.pinned, list.cards, list.matched, [...tabs]]);
  if (signature === recentSignature) return;
  recentSignature = signature;
  const focused = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('[data-recent-id]');
  const focusedId = focused && results.contains(focused) ? focused.dataset.recentId : '';
  const nodes: HTMLElement[] = [];
  const cardFor = (card: RecentCard) => recentCard(card, tabs.get(card.session_db_id) || null);
  if (list.pinned.length) {
    nodes.push(recentSection(t('recent_pinned')), ...list.pinned.map(cardFor));
    if (list.cards.length) nodes.push(recentSection(t('recent_newest')));
  }
  nodes.push(...list.cards.map(cardFor));
  if (!all.length) nodes.push(recentSection(t('recent_empty')));
  if (list.matched - list.pinned.length > list.cards.length) {
    nodes.push(actionButton(t('recent_more'), 'secondary', () => {
      recentCount = normalizeRecentCount(recentCount + RECENT_DEFAULT_COUNT);
      const input = recentPart<HTMLInputElement>('count');
      if (input) input.value = String(recentCount);
      void loadRecent();
    }, 'recent-more'));
  }
  results.replaceChildren(...nodes);
  if (focusedId) results.querySelector<HTMLElement>(`[data-recent-id="${focusedId}"]`)?.focus();
}

function recentCard(card: RecentCard, from: { id: string; name: string } | null): HTMLElement {
  const title = card.title.trim() || sessionCardTitle(card);
  const el = document.createElement('div');
  el.className = 'card recent-card';
  el.tabIndex = 0;
  el.draggable = true;
  el.setAttribute('role', 'button');
  el.dataset.recentId = String(card.session_db_id);
  el.title = [title, card.last_line, card.cwd].filter(Boolean).join('\n');
  const meta = [card.folder, card.activity_at ? formatLastOutputAt(card.activity_at) : ''].filter(Boolean).join(' · ');
  const skip = card.skips_confirmation
    ? `<span class="stopped-card-skip" title="${escapeHtml(t('session_cards_skip_tooltip'))}">${escapeHtml(t('session_cards_skip_badge'))}</span>`
    : '';
  const mark = from
    ? `<span class="recent-card-from" title="${escapeHtml(t('recent_from_tab', { name: from.name }))}">${escapeHtml(tabMark(from.name))}</span>`
    : '';
  el.innerHTML =
    `<span class="recent-card-icon">${card.provider ? providerIconHtml(card.provider, 14) : ''}</span>`
    + `<span class="recent-card-text"><span class="recent-card-title">${escapeHtml(title)}</span>`
    + `<span class="recent-card-meta"><span>${escapeHtml(meta)}</span>${skip}</span>`
    + (card.last_line ? `<span class="recent-card-last">${escapeHtml(card.last_line)}</span>` : '')
    + `</span>${mark}`;
  const pin = document.createElement('button');
  pin.type = 'button';
  pin.className = `${uiButtonClass('quiet', 'compact', { icon: true })} recent-card-pin`;
  pin.textContent = '📌';
  pin.title = t(card.pinned ? 'recent_unpin' : 'recent_pin');
  pin.setAttribute('aria-label', pin.title);
  pin.setAttribute('aria-pressed', String(card.pinned));
  pin.addEventListener('click', event => { event.stopPropagation(); void pinRecent(card); });
  pin.addEventListener('keydown', event => event.stopPropagation());
  el.appendChild(pin);
  el.addEventListener('click', () => { void openRecent(card, '', el); });
  el.addEventListener('keydown', event => {
    if (event.target !== el || !['Enter', ' ', 'Spacebar'].includes(event.key)) return;
    event.preventDefault();
    void openRecent(card, '', el);
  });
  el.addEventListener('dragstart', event => {
    if (!event.dataTransfer) return;
    recentDragged = card;
    // 本文を text/plain で載せない（端末や入力欄へ落ちて文字が入るのを避ける）。
    event.dataTransfer.setData(RECENT_DRAG, String(card.session_db_id));
    event.dataTransfer.effectAllowed = 'move';
    el.classList.add('recent-card--dragging');
    document.getElementById('session-list-tabs')?.classList.add('recent-drop-ready');
  });
  el.addEventListener('dragend', () => {
    el.classList.remove('recent-card--dragging');
    endRecentDrag();
  });
  return el;
}

function clearRecentDropMarks(): void {
  document.querySelectorAll('#session-list-tabs .drop-session').forEach(tab => tab.classList.remove('drop-session'));
}
function endRecentDrag(): void {
  if (!recentDragged) return;
  recentDragged = null;
  clearRecentDropMarks();
  document.getElementById('session-list-tabs')?.classList.remove('recent-drop-ready');
  renderRecent();
}

async function pinRecent(card: RecentCard): Promise<void> {
  try {
    const res = await apiFetch('/api/session-cards/pin', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ db_session_id: card.session_db_id, pinned: !card.pinned }),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
  } catch (_) {
    showToast(t('recent_pin_failed'));
  }
  await loadRecent();
}

/**
 * カードを続きから開く。tabId はドラッグで落としたタブ。空なら前に居たタブ、記録が無いか
 * 消えていれば直前に開いていた作業のタブ。続きから開けない物は前の画面（要約で始める）へ進む。
 */
async function openRecent(card: RecentCard, tabId: string, origin: HTMLElement | null): Promise<void> {
  if (recentOpening) return;
  const target = tabId
    || sessionListTabsOfConversations([card]).get(card.session_db_id)?.id
    || selectedSessionListTabId();
  const goToTarget = () => { setRecentOpen(false); showSessionListTab(target); };
  const showSummaryView = (from: SessionCard) => openSessionCardView(from, origin, { beforeSummary: goToTarget });
  if (!card.resumable) { showSummaryView(card); return; }
  recentOpening = true;
  try {
    const requestId = beginTrackedSpawn(1, target);
    const outcome = await resumeSessionCard(card, { requestId });
    if (outcome.started) {
      goToTarget();
      showToast(t('recent_opened_in_tab', { name: sessionListTabName(target) }));
    } else if (outcome.close) {
      // もう動いている会話は、そのセッションが居るタブが開く。
      setRecentOpen(false);
    } else if (outcome.refused) {
      showSummaryView({ ...card, resumable: false, resume_blocker: outcome.refused });
    } else if (outcome.message) {
      showToast(outcome.message, undefined, 4000);
    }
  } catch (error) {
    showToast(String(error instanceof Error ? error.message : error));
  } finally {
    recentOpening = false;
  }
}

// 配線。要素を探して listener を付けるだけで、他のモジュールの値は読まない（循環 import の TDZ）。
if (typeof document !== 'undefined') {
  document.getElementById('session-list-recent')?.addEventListener('click', () => setRecentOpen(true));
  // 名前は相手のモジュールの定数だが、読み込みの瞬間に読むと TDZ になりうるので 1 拍遅らせる。
  queueMicrotask(() => {
    document.addEventListener(SESSION_LIST_TAB_CHOSEN_EVENT, () => setRecentOpen(false));
    document.addEventListener(SESSION_CARDS_REFETCHED_EVENT, () => scheduleRecent(100));
  });
  document.addEventListener('i18n-ready', () => {
    document.getElementById('session-list-recent')?.setAttribute('aria-label', t('session_cards_heading'));
    const panel = recentPanel();
    if (!panel) return;
    panel.replaceChildren();
    if (recentOpen) { buildRecentShell(panel); recentSignature = ''; renderRecent(); }
  });
  const strip = document.getElementById('session-list-tabs');
  const tabUnder = (event: Event) => (event.target as Element).closest<HTMLElement>('[data-session-list-tab]');
  strip?.addEventListener('dragover', (event: DragEvent) => {
    if (!recentDragged || !event.dataTransfer?.types.includes(RECENT_DRAG)) return;
    clearRecentDropMarks();
    const tab = tabUnder(event);
    if (!tab) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = 'move';
    tab.classList.add('drop-session');
  });
  strip?.addEventListener('dragleave', (event: DragEvent) => {
    if (!strip.contains(event.relatedTarget as Node)) clearRecentDropMarks();
  });
  strip?.addEventListener('drop', (event: DragEvent) => {
    const card = recentDragged;
    const tab = tabUnder(event);
    if (!card || !tab || !event.dataTransfer?.types.includes(RECENT_DRAG)) return;
    event.preventDefault();
    event.stopPropagation();
    const id = tab.dataset.sessionListTab!;
    endRecentDrag();
    void openRecent(card, id, null);
  });
}
