// session-cards.ts — 止まった会話のカード（「最近の会話」）の置き場と、一覧への描き方。
//
// 目指す形（plan_session-cards-resume-many-ai-cli.md の C3）:
//   - 閉じても落ちても、直近の会話（設定で 10・20・30 本、既定 20）がカードで一覧に残る
//   - カードを押すと前の画面が出る（session-card-view.ts）。AI はまだ立てない
//   - × を押したカードは一覧から外れる（履歴には残る）。Hub は AI を止めない
//
// 中身は Hub の GET /api/session-cards が正本。ここは写しを持つだけで、並べ方は
// sidebar-tree.ts の buildStoppedCardList が決める。
//
// 読み込みの瞬間に他のモジュールの値を読まない（循環 import の TDZ。design-principles.md）。
// 一覧の描き直しは document の SESSION_CARDS_CHANGED_EVENT（session-cards-model.ts）で知らせ、
// session-list.ts と mobile-home.ts が受ける（このファイルからそれらを import しない）。
import { t } from '../i18n.js';
import { apiFetch, escapeHtml, formatLastOutputAt, showToast } from './util.js';
import { sessions } from './state.js';
import { buildStoppedCardList } from './sidebar-tree.js';
import { providerDisplayName, providerIconHtml } from './provider-icon.js';
import { uiButtonClass } from './ui-components.js';
import {
  SESSION_CARDS_CHANGED_EVENT,
  SESSION_CARD_LIMIT_DEFAULT,
  normalizeSessionCardLimit,
  parseSessionCardsResponse,
  sessionCardFolderName,
  sessionCardTitle,
  type SessionCard,
} from './session-cards-model.js';

let cards: SessionCard[] = [];
let limit = SESSION_CARD_LIMIT_DEFAULT;
let loaded = false;
let refreshTimer: ReturnType<typeof setTimeout> | null = null;
let generation = 0;
let inflight: Promise<void> | null = null;

function notify(): void {
  if (typeof document === 'undefined') return;
  try { document.dispatchEvent(new CustomEvent(SESSION_CARDS_CHANGED_EVENT)); } catch (_) { /* 無ければ描き直さない */ }
}

/** 今の写し（Hub が返した順）。 */
export function sessionCardsSnapshot(): SessionCard[] { return cards.slice(); }
export function sessionCardsLoaded(): boolean { return loaded; }
export function sessionCardLimit(): number { return limit; }

/** 一覧に描く止まったカード。今の一覧（WebSocket）に居る物と重なる分は外してある。 */
export function stoppedCardsForList(): SessionCard[] {
  return buildStoppedCardList({ cards, liveSessionIds: sessions.keys(), limit });
}

/**
 * Hub が動いている間に止まった × のカード（今の一覧に居る止まったセッション）に対応する
 * カード。無ければ null（子・relay・shell・画面なしの実行など、カードにならない物）。
 */
export function sessionCardForLive(liveId: number): SessionCard | null {
  const id = Number(liveId);
  return cards.find(card => card.live_session_id === id) || null;
}

async function fetchCards(): Promise<void> {
  const mine = ++generation;
  try {
    const res = await apiFetch('/api/session-cards');
    if (mine !== generation) return;
    if (!res.ok) return;
    const parsed = parseSessionCardsResponse(await res.json());
    if (mine !== generation) return;
    // 取り直しは WebSocket の知らせのたびに走る。中身が同じなら一覧を描き直さない。
    const unchanged = loaded && parsed.limit === limit && JSON.stringify(parsed.cards) === JSON.stringify(cards);
    cards = parsed.cards;
    limit = parsed.limit;
    loaded = true;
    if (!unchanged) notify();
  } catch (_) {
    // Hub に届かない間は前の写しのまま（つながったときの snapshot で取り直す）。
  }
}

/** すぐ取り直す（× や［続ける］の直後など、答えを待ってから次へ進むとき）。 */
export function refreshSessionCardsNow(): Promise<void> {
  if (refreshTimer) { clearTimeout(refreshTimer); refreshTimer = null; }
  inflight = fetchCards().finally(() => { inflight = null; });
  return inflight;
}

/**
 * 少し待ってから取り直す。セッションの終わり・新しい登録・つなぎ直しが続けて届くので、
 * まとめて 1 回にする。
 */
export function refreshSessionCards(delayMs = 250): void {
  if (refreshTimer) clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => {
    refreshTimer = null;
    void refreshSessionCardsNow();
  }, delayMs);
}

/**
 * Hub が立ち上がり直したとき（hub_instance が変わった）。セッションの番号は 1 から振り直されるので、
 * 写しの live_session_id は別のセッションを指しうる。取り直すまでの間に重なりを誤らないよう、
 * 番号だけ先に捨てる（止まった物は Hub を開き直したあとも /api/session-cards から戻る）。
 */
export function forgetLiveSessionIdsForHubRestart(): void {
  if (!cards.some(card => card.live_session_id !== null)) return;
  cards = cards.map(card => ({ ...card, live_session_id: null }));
  notify();
}

/** 写しから 1 枚を外す（× の直後に、Hub の答えを待たずに一覧から消すため）。 */
function forgetCard(dbId: number): void {
  const before = cards.length;
  cards = cards.filter(card => card.session_db_id !== dbId);
  if (cards.length !== before) notify();
}

/**
 * × で一覧から外す（POST /api/session-cards/dismiss）。AI は止めない（止まっている物だけが
 * ここへ来る）。履歴には残る。失敗したら写しを取り直し、知らせる。
 */
export async function dismissSessionCard(card: SessionCard): Promise<boolean> {
  forgetCard(card.session_db_id);
  try {
    const res = await apiFetch('/api/session-cards/dismiss', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ db_session_id: card.session_db_id }),
    });
    if (res.ok || res.status === 404) return true;
  } catch (_) { /* 下で知らせる */ }
  showToast(t('session_cards_dismiss_failed'));
  refreshSessionCards(0);
  return false;
}

/**
 * 今の一覧に居る止まったセッション（× のカード）を × で外すときの、カードの側の片付け。
 * WebSocket の dismiss は Hub の手元から外すだけで、終わった行には印を付けない。そのままだと
 * Hub を開き直したときにカードとして戻ってくるので、先にカードの側も外す。
 * カードの写しに無ければ取り直してから探す（終わった直後で、まだ取り直していないことがある）。
 */
export async function dismissCardOfStoppedLive(liveId: number): Promise<void> {
  let card = sessionCardForLive(liveId);
  if (!card) {
    await refreshSessionCardsNow();
    card = sessionCardForLive(liveId);
  }
  if (card) await dismissSessionCard(card);
}

/** 今の一覧の止まったセッション（error・disconnected）か。 */
export function isStoppedLiveState(state: unknown): boolean {
  return state === 'error' || state === 'disconnected';
}

// ---- 一覧（サイドバー・スマホ）に描く ------------------------------------------

export interface StoppedCardsSectionOptions {
  /** 'sidebar' は PC のサイドバーのカード、'mobile' はスマホのホームとドロワーの行。 */
  variant: 'sidebar' | 'mobile';
  /** 器を畳んでいるか（sidebar のみ）。 */
  collapsed?: boolean;
  /** 畳む・開くを押したとき（sidebar のみ）。 */
  onToggleCollapsed?: () => void;
  /** カードを押したとき（前の画面を開く）。 */
  onOpen: (card: SessionCard, origin: HTMLElement) => void;
}

function cardTimeText(card: SessionCard): string {
  return formatLastOutputAt(card.last_output_at || card.ended_at || card.started_at);
}

function skipBadgeHtml(card: SessionCard): string {
  if (!card.skips_confirmation) return '';
  const tip = t('session_cards_skip_tooltip');
  return `<span class="stopped-card-skip" data-tooltip="${escapeHtml(tip)}" title="${escapeHtml(tip)}">${escapeHtml(t('session_cards_skip_badge'))}</span>`;
}

function providerIconFor(card: SessionCard, size: number): string {
  return card.provider ? providerIconHtml(card.provider, size) : '';
}

function dismissButton(card: SessionCard, variant: 'sidebar' | 'mobile'): HTMLButtonElement {
  const x = document.createElement('button');
  x.type = 'button';
  x.className = variant === 'sidebar'
    ? 'ui-button ui-button--quiet ui-button--compact ui-button--icon dismiss-btn'
    : `${uiButtonClass('quiet', 'regular', { icon: true })} stopped-card-row-dismiss`;
  x.textContent = t('remove');
  const label = t('session_cards_dismiss');
  x.title = t('session_cards_dismiss_tooltip');
  x.setAttribute('aria-label', label);
  x.addEventListener('click', (event) => {
    event.stopPropagation();
    event.preventDefault();
    void dismissSessionCard(card);
  });
  return x;
}

function sidebarCard(card: SessionCard, onOpen: StoppedCardsSectionOptions['onOpen']): HTMLElement {
  const title = sessionCardTitle(card);
  const folder = sessionCardFolderName(card.cwd);
  const provider = providerDisplayName(card.provider) || card.provider;
  const el = document.createElement('div');
  el.className = 'card stopped-card';
  el.tabIndex = 0;
  el.setAttribute('role', 'button');
  el.dataset.cardDbId = String(card.session_db_id);
  const tooltip = [title, card.cwd, t('session_cards_open_tooltip')].filter(Boolean).join('\n');
  el.dataset.tooltip = tooltip;
  el.setAttribute('aria-label', `${title} · ${provider} · ${t('session_cards_open_tooltip')}`);
  const meta = [folder && folder !== title ? folder : '', cardTimeText(card)].filter(Boolean).join(' · ');
  el.innerHTML =
    `<div class="card-title-row"><span class="card-provider-model">${providerIconFor(card, 14)}</span>` +
    `<span class="card-label">${escapeHtml(title)}</span></div>` +
    `<div class="card-meta-row"><span class="card-meta-content"><span class="stopped-card-meta">${escapeHtml(meta)}</span>${skipBadgeHtml(card)}</span></div>`;
  const actions = document.createElement('div');
  actions.className = 'card-actions';
  actions.appendChild(dismissButton(card, 'sidebar'));
  el.appendChild(actions);
  const open = () => onOpen(card, el);
  el.addEventListener('click', (event) => {
    if ((event.target as Element | null)?.closest('.card-actions')) return;
    open();
  });
  el.addEventListener('keydown', (event) => {
    if (event.target !== el) return;
    if (event.key === 'Enter' || event.key === ' ' || event.key === 'Spacebar') { event.preventDefault(); open(); }
  });
  return el;
}

function mobileRow(card: SessionCard, onOpen: StoppedCardsSectionOptions['onOpen']): HTMLElement {
  const title = sessionCardTitle(card);
  const folder = sessionCardFolderName(card.cwd);
  const row = document.createElement('div');
  row.className = 'stopped-card-row';
  row.dataset.cardDbId = String(card.session_db_id);
  const open = document.createElement('button');
  open.type = 'button';
  open.className = `${uiButtonClass('secondary', 'regular')} stopped-card-row-open`;
  const meta = [folder && folder !== title ? folder : '', cardTimeText(card)].filter(Boolean).join(' · ');
  open.innerHTML =
    `<span class="stopped-card-row-title">${providerIconFor(card, 16)}<span class="stopped-card-row-name">${escapeHtml(title)}</span></span>` +
    `<span class="stopped-card-row-meta">${escapeHtml(meta)}${skipBadgeHtml(card)}</span>`;
  open.setAttribute('aria-label', `${title} · ${t('session_cards_open_tooltip')}`);
  open.addEventListener('click', () => onOpen(card, open));
  row.append(open, dismissButton(card, 'mobile'));
  return row;
}

/**
 * 「最近の会話」の器を作る。止まったカードが 1 枚も無ければ null（器ごと出さない）。
 * 動いている物の印（状態の記号）は付けない。止まった物は印を持たない。
 */
export function buildStoppedCardsSection(options: StoppedCardsSectionOptions): HTMLElement | null {
  const list = stoppedCardsForList();
  if (list.length === 0) return null;
  const heading = t('session_cards_heading');
  if (options.variant === 'mobile') {
    const section = document.createElement('section');
    section.className = 'mh-section stopped-cards stopped-cards--mobile';
    const h = document.createElement('h3');
    h.className = 'mh-project-header';
    h.textContent = `${heading} · ${list.length}`;
    section.appendChild(h);
    for (const card of list) section.appendChild(mobileRow(card, options.onOpen));
    return section;
  }
  const collapsed = !!options.collapsed;
  const group = document.createElement('div');
  group.className = 'project-group stopped-cards';
  const header = document.createElement('div');
  header.className = 'project-group-header stopped-cards-header' + (collapsed ? ' project-group-header--collapsed' : '');
  const titleEl = document.createElement('span');
  titleEl.className = 'project-group-title';
  const chevron = document.createElement('span');
  chevron.className = 'project-group-chevron';
  chevron.textContent = '▼';
  chevron.setAttribute('role', 'button');
  chevron.tabIndex = 0;
  const chevronTip = collapsed ? t('project_group_expand') : t('project_group_collapse');
  chevron.dataset.tooltip = chevronTip;
  chevron.setAttribute('aria-label', chevronTip);
  chevron.setAttribute('aria-expanded', collapsed ? 'false' : 'true');
  const toggle = (event: Event) => {
    event.stopPropagation();
    event.preventDefault();
    options.onToggleCollapsed?.();
  };
  chevron.addEventListener('click', toggle);
  chevron.addEventListener('keydown', (event: KeyboardEvent) => {
    if (event.key === 'Enter' || event.key === ' ' || event.key === 'Spacebar') toggle(event);
  });
  const name = document.createElement('span');
  name.className = 'project-group-name';
  name.textContent = heading;
  name.title = t('session_cards_heading_tooltip');
  titleEl.append(chevron, name);
  const count = document.createElement('span');
  count.className = 'project-group-meta stopped-cards-count';
  count.textContent = String(list.length);
  header.append(titleEl, count);
  header.addEventListener('click', toggle);
  const body = document.createElement('div');
  body.className = 'project-group-body' + (collapsed ? ' hidden' : '');
  for (const card of list) body.appendChild(sidebarCard(card, options.onOpen));
  group.append(header, body);
  return group;
}

// ---- 設定: 一覧に残す本数（10・20・30） --------------------------------------------

function limitSelect(): HTMLSelectElement | null {
  return document.getElementById('session-card-limit') as HTMLSelectElement | null;
}

/** 設定の画面を開いたときに、Hub の値を読んで選択へ写す。 */
export async function loadSessionCardLimitSetting(): Promise<void> {
  const select = limitSelect();
  if (!select) return;
  try {
    const res = await apiFetch('/api/session-card-limit');
    if (!res.ok) return;
    const data = await res.json();
    select.value = String(normalizeSessionCardLimit(data?.session_card_limit));
  } catch (_) { /* 読めなければ前の値のまま */ }
}

/** 選択を Hub へ保存し、カードを取り直す。 */
export async function saveSessionCardLimitSetting(): Promise<void> {
  const select = limitSelect();
  if (!select) return;
  const value = normalizeSessionCardLimit(select.value);
  select.value = String(value);
  try {
    const res = await apiFetch('/api/session-card-limit', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ session_card_limit: value }),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    limit = value;
    refreshSessionCards(0);
  } catch (_) {
    showToast(t('settings_session_card_limit_failed'));
    void loadSessionCardLimitSetting();
  }
}

/** 設定の「すべて既定に戻す」で、選択だけを既定へ戻す（保存は呼び出し側の一括保存が行う）。 */
export function resetSessionCardLimitSetting(): void {
  const select = limitSelect();
  if (select) select.value = String(SESSION_CARD_LIMIT_DEFAULT);
}

// 設定の選択の配線。要素を探して listener を付けるだけで、他のモジュールの値は読まない。
if (typeof document !== 'undefined') {
  limitSelect()?.addEventListener('change', () => { void saveSessionCardLimitSetting(); });
  document.getElementById('settings-btn')?.addEventListener('click', () => {
    const panel = document.getElementById('settings-panel');
    if (panel && !panel.hidden) void loadSessionCardLimitSetting();
  });
}
