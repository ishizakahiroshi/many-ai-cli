import { isSessionInSelectedListTab, sessionListTapSuppressed, sessionListScrollBeforeRender, sessionListScrollAfterRender } from './session-list-tabs.js';
// mobile-home.ts
// スマホホーム画面（#mobile-home）と左ドロワーの描画モジュール。
// PC には一切副作用を与えない。全エントリーポイントは isMobileViewport() で early return する。

import { t } from '../i18n.js';
import { orderSessions, sessions, activeSessionId, set_activeSessionId } from './state.js';
import { isApprovalPending } from './approval-store.js';
import { activateSession, moveSessionToSiblingFront, providerIconHtml } from './session-list.js';
import { sessionTitle } from './approval-queue-tab.js';
import { openServerModal } from './server-modal.js';
import { escapeHtml } from './util.js';
import { getSessionAgentInfo } from './token-statusbar.js';
// 止まった会話のカード（「最近の会話」）。PC のサイドバーと同じ写し・同じ前の画面を使う。
import { SESSION_CARDS_CHANGED_EVENT } from './session-cards-model.js';
import { buildStoppedCardsSection, isStoppedLiveState, sessionCardForLive } from './session-cards.js';
import { openSessionCardView } from './session-card-view.js';
import { LAUNCH_PRESETS_CHANGED_EVENT, cwdBasename, launchPresetSubtitle } from './spawn-prompt-memory.js';
import { launchSpawnPreset, readSavedLaunchPresets } from './spawn-panel.js'; // doxguard: allow panel

const mobileMql = (typeof window !== 'undefined' && typeof window.matchMedia === 'function')
  ? window.matchMedia('(max-width: 720px)')
  : null;
function isMobileViewport(): boolean { return !!mobileMql?.matches; }

type SessionBucket = 'pending' | 'running' | 'waiting' | 'error';

let mobileHomeSearch = '';
let mobileDrawerSearch = '';
// This is deliberately not persisted: the default must remain "all sessions" every
// time a mobile monitoring home is opened.
let mobilePendingOnly = false;

// ─── Session row taps that survive mid-gesture drawer rebuilds ─────────────
// session_update / approval-queue が body.innerHTML を作り直すと、行 button が
// 指の下で消え、iOS は click を捨てる。pointerdown で id を覚え、window の
// pointerup で確定する（session-list.ts のカード pointer 処理と同思想）。
const MH_TAP_MOVE_LIMIT_PX = 18;
const MH_DUPLICATE_CLICK_MS = 700;

type MhPendingTap = {
  id: number;
  x: number;
  y: number;
  pointerId: number;
  mode: 'drawer' | 'home';
};

let mhPendingTap: MhPendingTap | null = null;
let mhLastActivated: { id: number; at: number; mode: 'drawer' | 'home' } | null = null;
let mhWindowTapBound = false;
let mhDrawerRenderTimer: number | null = null;

function mhSessionRowFromEvent(target: EventTarget | null, selector: string): HTMLElement | null {
  const el = target instanceof Element ? target : null;
  return (el?.closest?.(selector) as HTMLElement | null) || null;
}

// Hub が動いている間に止まった × のカードで、続きから開けるカードがある物は、PC のカードと同じく
// 押すと前の画面（［続ける］つき）を開く。AI はまだ立てない。
function openStoppedLiveCard(id: number): boolean {
  const s = sessions.get(id);
  if (!s || !isStoppedLiveState(s.state)) return false;
  const card = sessionCardForLive(id);
  if (!card) return false;
  openSessionCardView(card);
  return true;
}

function activateDrawerSession(id: number): void {
  if (openStoppedLiveCard(id)) {
    (window as any).closeMobileSessionDrawer?.();
    return;
  }
  activateSession(id);
  (window as any).closeMobileSessionDrawer?.();
}

function activateHomeSession(id: number): void {
  if (openStoppedLiveCard(id)) return;
  if (getSessionBucket(id) === 'pending') {
    (window as any).openMobileApprovalSheetForSession?.(id);
  } else {
    activateSession(id);
  }
}

function markMhActivated(id: number, mode: 'drawer' | 'home'): void {
  mhLastActivated = { id, at: Date.now(), mode };
}

function isDuplicateMhClick(id: number, mode: 'drawer' | 'home'): boolean {
  if (!mhLastActivated) return false;
  if (mhLastActivated.id !== id || mhLastActivated.mode !== mode) return false;
  if (Date.now() - mhLastActivated.at > MH_DUPLICATE_CLICK_MS) return false;
  mhLastActivated = null;
  return true;
}

function ensureMhWindowTapHandlers(): void {
  if (mhWindowTapBound) return;
  mhWindowTapBound = true;
  // capture: 再描画で target が消えても window まで届く。id は pointerdown 時の値。
  window.addEventListener('pointerup', (e: PointerEvent) => {
    const tap = mhPendingTap;
    if (!tap || e.pointerId !== tap.pointerId) return;
    mhPendingTap = null;
    if (tap.mode === 'drawer' && sessionListTapSuppressed()) return;
    const moved = Math.hypot(e.clientX - tap.x, e.clientY - tap.y);
    if (moved > MH_TAP_MOVE_LIMIT_PX) return;
    markMhActivated(tap.id, tap.mode);
    if (tap.mode === 'drawer') activateDrawerSession(tap.id);
    else activateHomeSession(tap.id);
  }, true);
  window.addEventListener('pointercancel', (e: PointerEvent) => {
    if (mhPendingTap && e.pointerId === mhPendingTap.pointerId) mhPendingTap = null;
  }, true);
}

function bindMhSessionTapRoot(root: HTMLElement, mode: 'drawer' | 'home', rowSelector: string): void {
  if (root.dataset.mhTapBound === '1') return;
  root.dataset.mhTapBound = '1';
  ensureMhWindowTapHandlers();

  root.addEventListener('pointerdown', (e: PointerEvent) => {
    if (e.button !== 0) return;
    const row = mhSessionRowFromEvent(e.target, rowSelector);
    if (!row) return;
    const id = parseInt(row.dataset.sessionId || '', 10);
    if (isNaN(id)) return;
    mhPendingTap = { id, x: e.clientX, y: e.clientY, pointerId: e.pointerId, mode };
  });

  // キーボード (Enter/Space → 合成 click) と pointer 非対応環境のフォールバック。
  // pointerup 直後の合成 click は isDuplicateMhClick で二重発火を抑止する。
  root.addEventListener('click', (e: MouseEvent) => {
    const row = mhSessionRowFromEvent(e.target, rowSelector);
    if (!row) return;
    const id = parseInt(row.dataset.sessionId || '', 10);
    if (isNaN(id)) return;
    if (mode === 'drawer' && sessionListTapSuppressed()) { e.preventDefault(); return; }
    if (isDuplicateMhClick(id, mode)) {
      e.preventDefault();
      return;
    }
    markMhActivated(id, mode);
    if (mode === 'drawer') activateDrawerSession(id);
    else activateHomeSession(id);
  });
}

function getSessionBucket(id: number): SessionBucket {
  const s = sessions.get(id);
  if (isApprovalPending(id)) return 'pending';
  const state = s?.state || 'standby';
  if (state === 'error' || state === 'disconnected') return 'error';
  if (state === 'running') return 'running';
  return 'waiting';
}

function sessionSearchText(id: number): string {
  const s = sessions.get(id);
  return [
    String(id),
    sessionTitle(s),
    s?.label || '',
    s?.cwd || '',
    String(s?.cwd || '').replace(/\\/g, '/').split('/').filter(Boolean).pop() || '',
  ].join(' ').toLowerCase();
}

function matchesSearch(id: number, query: string): boolean {
  const q = query.trim().toLowerCase();
  return !q || sessionSearchText(id).includes(q);
}

function statusChipText(bucket: SessionBucket): string {
  if (bucket === 'pending') return t('mobile_state_pending');
  if (bucket === 'running') return t('mobile_state_running');
  if (bucket === 'error') return t('mobile_state_disconnected');
  return t('mobile_state_idle');
}

function progressText(bucket: SessionBucket): string {
  if (bucket === 'pending') return t('mobile_status_waiting_approval');
  if (bucket === 'running') return t('mobile_status_running', { min: 0 });
  if (bucket === 'error') return t('mobile_status_disconnected');
  return t('mobile_status_idle');
}

function buildTitleHtml(id: number, iconSize = 20): string {
  const s = sessions.get(id);
  const iconHtml = s ? providerIconHtml(s.provider, iconSize) : '';
  return `${iconHtml}<span class="mh-session-id">#${id}</span><span class="mh-session-name">${escapeHtml(sessionTitle(s))}</span>`;
}

function buildSessionRow(id: number, compact = false): HTMLElement {
  const bucket = getSessionBucket(id);
  const row = document.createElement('button');
  row.type = 'button';
  row.className = `ui-button ui-button--secondary ui-button--regular mh-session-row mh-session-row--${bucket}${compact ? ' mh-session-row--compact' : ''}`;
  row.dataset.sessionId = String(id);
  row.classList.toggle('is-active', id === activeSessionId);

  const main = document.createElement('div');
  main.className = 'mh-row-main';

  const title = document.createElement('div');
  title.className = 'mh-row-title';
  title.innerHTML = buildTitleHtml(id, compact ? 16 : 18);

  const progress = document.createElement('div');
  progress.className = 'mh-row-progress';
  progress.textContent = progressText(bucket);

  main.append(title, progress);

  const chip = document.createElement('span');
  chip.className = `mh-state-chip mh-state-chip--${bucket}`;
  chip.textContent = statusChipText(bucket);

  row.append(main, chip);
  // タップは #mobile-drawer-content への委譲 (bindMhSessionTapRoot) が処理する。
  // 行ごとの click は付けない（再描画で消える・二重発火の元になるため）。
  return row;
}

function buildDrawerSessionEntry(id: number): HTMLElement {
  const entry = document.createElement('div');
  entry.className = 'mobile-drawer-session-entry';
  entry.appendChild(buildSessionRow(id, true));
  const place = document.createElement('button');
  place.type = 'button';
  place.className = 'ui-button ui-button--secondary ui-button--regular mobile-drawer-session-place';
  place.textContent = '＋';
  const translated = t('pane_show_in_pane');
  place.setAttribute('aria-label', translated === 'pane_show_in_pane' ? 'ペインに表示' : translated);
  place.addEventListener('click', () => {
    window.dispatchEvent(new CustomEvent('pane-placement-request', {
      detail: { kind: 'session', sessionId: id, anchor: place },
    }));
  });
  entry.appendChild(place);
  return entry;
}

function projectName(id: number): string {
  const cwd = sessions.get(id)?.cwd || '';
  const name = cwd.replace(/\\/g, '/').split('/').filter(Boolean).pop();
  return name || t('mobile_project_unknown');
}

function providerModelText(id: number): string {
  // PC 側（カード / タブチップ / ステータスバー）と同じ getSessionAgentInfo を通す。
  const info = getSessionAgentInfo(id);
  const provider = info.provider || 'unknown';
  return [provider, info.model, info.effort].filter(Boolean).join(' · ');
}

// P-25 monitoring home deliberately has no direct Yes/No controls. A pending
// row opens the approval sheet, leaving P-09's high-risk confirmation gate as
// the single approval path once it is introduced.
function buildMonitoringRow(id: number): HTMLElement {
  const bucket = getSessionBucket(id);
  const s = sessions.get(id);
  const row = document.createElement('button');
  row.type = 'button';
  row.className = `ui-button ui-button--secondary ui-button--regular mh-monitor-row mh-monitor-row--${bucket}${s?.color ? ` mh-monitor-row--${s.color}` : ''}`;
  row.dataset.sessionId = String(id);
  row.classList.toggle('is-active', id === activeSessionId);
  row.setAttribute('aria-label', `${sessionTitle(s)}, ${providerModelText(id)}, ${statusChipText(bucket)}`);

  const main = document.createElement('div');
  main.className = 'mh-monitor-main';
  const title = document.createElement('div');
  title.className = 'mh-monitor-title';
  title.innerHTML = buildTitleHtml(id, 16);
  if (s?.note) {
    const note = document.createElement('span');
    note.className = 'mh-note-indicator';
    note.textContent = '•';
    note.title = s.note;
    note.setAttribute('aria-label', s.note);
    title.appendChild(note);
  }
  const meta = document.createElement('div');
  meta.className = 'mh-monitor-meta';
  meta.textContent = providerModelText(id);
  main.append(title, meta);

  const status = document.createElement('div');
  status.className = 'mh-monitor-status';
  if (bucket === 'pending') {
    const approval = document.createElement('span');
    approval.className = 'mh-approval-badge';
    approval.textContent = t('mobile_state_pending');
    status.appendChild(approval);
  }
  const chip = document.createElement('span');
  chip.className = `mh-state-chip mh-state-chip--${bucket}`;
  chip.textContent = statusChipText(bucket);
  status.appendChild(chip);

  // スマホには D&D が無いので、優先度をいじる手段はここだけになる。
  // 器（プロジェクト、または親セッション）の中で先頭へ動かす。
  const front = document.createElement('span');
  front.className = 'mh-front-btn';
  front.setAttribute('role', 'button');
  front.setAttribute('tabindex', '0');
  front.textContent = '⇧';
  front.title = t('session_move_front');
  front.setAttribute('aria-label', front.title);
  front.addEventListener('click', (e) => {
    e.stopPropagation();
    e.preventDefault();
    moveSessionToSiblingFront(id);
    renderMobileHome();
  });
  status.appendChild(front);

  row.append(main, status);
  // タップは #mobile-home への委譲 (bindMhSessionTapRoot) が処理する。
  return row;
}

function buildSectionHeader(labelKey: string, count?: number): HTMLElement {
  const h = document.createElement('h3');
  h.className = 'mh-section-header';
  h.textContent = count == null ? t(labelKey) : t(labelKey, { n: count });
  return h;
}

// C7: unified-tab-bar は常時表示のバー行を廃止し(モバイルはハンバーガー/展開アイコンのみを
// フロート表示)、ビュー切り替え自体はドロワー内のこのセクションへ移した。既存の .view-tab
// ボタンをそのまま click() することで、承認バッジ等の状態管理ロジックは重複させない。
function buildViewSwitchSection(): HTMLElement | null {
  if (!document.body.classList.contains('mobile-has-session')) return null;
  const bar = document.getElementById('unified-tab-bar');
  const tabs = bar ? Array.from(bar.querySelectorAll<HTMLButtonElement>('.view-tab')) : [];
  if (tabs.length === 0) return null;

  const section = document.createElement('section');
  section.className = 'mobile-drawer-section mobile-drawer-views';
  section.appendChild(buildSectionHeader('mobile_drawer_section_views'));
  const grid = document.createElement('div');
  grid.className = 'mobile-drawer-views-grid';
  for (const tab of tabs) {
    const entry = document.createElement('div');
    entry.className = 'mobile-drawer-view-entry';
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'ui-button ui-button--secondary ui-button--regular mobile-drawer-view-btn';
    if (tab.classList.contains('active')) btn.classList.add('active');
    btn.innerHTML = tab.innerHTML;
    btn.addEventListener('click', () => {
      tab.click();
      (window as any).closeMobileSessionDrawer?.();
    });
    entry.appendChild(btn);
    const tabName = tab.dataset.tab || '';
    if (tabName && tabName !== 'multi') {
      const place = document.createElement('button');
      place.type = 'button';
      place.className = 'ui-button ui-button--secondary ui-button--regular mobile-drawer-pane-place';
      place.textContent = '＋';
      const translated = t('pane_show_in_pane');
      place.setAttribute('aria-label', translated === 'pane_show_in_pane' ? 'ペインに表示' : translated);
      place.addEventListener('click', () => {
        window.dispatchEvent(new CustomEvent('pane-placement-request', {
          detail: { kind: 'tab', tabName, sessionId: activeSessionId ?? undefined, anchor: place },
        }));
      });
      entry.appendChild(place);
    }
    grid.appendChild(entry);
  }
  section.appendChild(grid);
  return section;
}

function buildSearchInput(value: string, onChange: (value: string) => void, placeholderKey = 'mobile_home_search_placeholder'): HTMLElement {
  const wrap = document.createElement('label');
  wrap.className = 'mh-search';
  const icon = document.createElement('span');
  icon.className = 'mh-search-icon';
  icon.setAttribute('aria-hidden', 'true');
  icon.textContent = '⌕';
  const input = document.createElement('input');
  input.classList.add('ui-input');
  input.type = 'search';
  input.value = value;
  input.placeholder = t(placeholderKey);
  input.addEventListener('input', () => onChange(input.value));
  wrap.append(icon, input);
  return wrap;
}

function ensureSearchInput(parent: HTMLElement, id: string, value: string, onChange: (value: string) => void, placeholderKey = 'mobile_home_search_placeholder'): void {
  let search = parent.querySelector<HTMLElement>(`#${id}`);
  if (search) return;
  search = buildSearchInput(value, onChange, placeholderKey);
  search.id = id;
  parent.prepend(search);
}

function filteredOrderedIds(query: string, pendingOnly = false): number[] {
  return orderSessions()
    .filter(Boolean)
    .map(s => s.id)
    .filter(id => matchesSearch(id, query))
    .filter(id => !pendingOnly || getSessionBucket(id) === 'pending');
}

function ensurePendingOnlyToggle(parent: HTMLElement): void {
  let toggle = parent.querySelector<HTMLButtonElement>('#mobile-pending-only-toggle');
  if (!toggle) {
    toggle = document.createElement('button');
    toggle.id = 'mobile-pending-only-toggle';
    toggle.type = 'button';
    toggle.className = 'ui-button ui-button--secondary ui-button--regular mh-pending-filter';
    toggle.addEventListener('click', () => {
      mobilePendingOnly = !mobilePendingOnly;
      renderMobileHomeResults();
    });
    parent.appendChild(toggle);
  }
  toggle.setAttribute('aria-pressed', String(mobilePendingOnly));
  toggle.textContent = t('mobile_pending_only');
  toggle.classList.toggle('is-active', mobilePendingOnly);
}

function appendProjectGroup(parent: HTMLElement, name: string, ids: number[]): void {
  const section = document.createElement('section');
  section.className = 'mh-section mh-project-group';
  const header = document.createElement('h3');
  header.className = 'mh-project-header';
  header.textContent = name;
  section.appendChild(header);
  for (const id of ids) section.appendChild(buildMonitoringRow(id));
  parent.appendChild(section);
}

function ensureMobilePresetsSection(parent: HTMLElement, closeDrawer: boolean): void {
  let section = parent.querySelector<HTMLElement>('.mh-presets-section');
  const presets = readSavedLaunchPresets();
  if (presets.length === 0) {
    section?.remove();
    return;
  }
  if (!section) {
    section = document.createElement('section');
    section.className = 'mh-section mh-presets-section';
    const routinesBtn = parent.querySelector('[data-open-routines]');
    if (routinesBtn && routinesBtn.parentElement === parent) {
      routinesBtn.insertAdjacentElement('afterend', section);
    } else {
      parent.prepend(section);
    }
  }
  section.innerHTML = '';
  const heading = document.createElement('div');
  heading.className = 'mh-presets-title';
  heading.textContent = t('spawn_presets_quick_title');
  section.appendChild(heading);

  const strip = document.createElement('div');
  strip.className = 'mh-presets-strip';
  for (const preset of presets) {
    const chip = document.createElement('button');
    chip.type = 'button';
    chip.className = 'ui-button ui-button--secondary ui-button--regular mh-preset-chip';
    chip.title = launchPresetSubtitle(preset);
    chip.innerHTML =
      `<span class="mh-preset-icon" aria-hidden="true">${providerIconHtml(preset.provider, 16)}</span>` +
      `<span class="mh-preset-text">` +
      `<span class="mh-preset-name">${escapeHtml(preset.name)}</span>` +
      `<span class="mh-preset-sub">${escapeHtml(cwdBasename(preset.cwd))}</span>` +
      `</span>`;
    chip.addEventListener('click', () => {
      if (closeDrawer) (window as any).closeMobileSessionDrawer?.();
      void launchSpawnPreset(preset);
    });
    strip.appendChild(chip);
  }
  section.appendChild(strip);
}

export function renderMobileHome() {
  if (!isMobileViewport()) return;
  const container = document.getElementById('mobile-home');
  if (!container) return;

  bindMhSessionTapRoot(container, 'home', '.mh-monitor-row');
  let routines = container.querySelector<HTMLButtonElement>('[data-open-routines]');
  if (!routines) {
    routines = document.createElement('button');
    routines.type = 'button'; routines.className = 'ui-button ui-button--secondary ui-button--regular routine-button mh-routines-entry';
    routines.setAttribute('data-open-routines', ''); container.prepend(routines);
  }
  routines.textContent = t('routines_title');
  ensureMobilePresetsSection(container, false);
  ensureSearchInput(container, 'mobile-home-search', mobileHomeSearch, (value) => {
    mobileHomeSearch = value;
    renderMobileHomeResults();
  });
  ensurePendingOnlyToggle(container);
  renderMobileHomeResults();
}

function renderMobileHomeResults(): void {
  if (!isMobileViewport()) return;
  const container = document.getElementById('mobile-home');
  if (!container) return;
  let results = container.querySelector<HTMLElement>('.mh-results');
  if (!results) {
    results = document.createElement('div');
    results.className = 'mh-results';
    container.appendChild(results);
  }
  results.innerHTML = '';

  const allIds = filteredOrderedIds(mobileHomeSearch, mobilePendingOnly);
  const pendingCount = filteredOrderedIds(mobileHomeSearch).filter(id => getSessionBucket(id) === 'pending').length;

  if (sessions.size === 0) {
    // 動いている物が無くても、止まった会話のカードは残る（Hub を閉じた・落ちたあと）。
    const stopped = stoppedCardsSection();
    if (stopped) { results.appendChild(stopped); return; }
    const empty = document.createElement('div');
    empty.className = 'mh-empty';
    empty.textContent = t('no_sessions');
    results.appendChild(empty);
    return;
  }

  const summary = document.createElement('div');
  summary.className = 'mh-monitor-summary';
  summary.textContent = t('mobile_home_section_pending_count', { n: pendingCount });
  results.appendChild(summary);

  // ピン留めだけを集めた節は廃止した。所属（どのプロジェクトの下か）を画面から
  // 消してしまうため。優先度は各行の「先頭へ」でプロジェクトの中を並べ替える。
  const remainingIds = allIds;
  if (remainingIds.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'mh-empty mh-empty--compact';
    empty.textContent = t('mobile_home_search_empty');
    results.appendChild(empty);
  } else {
    const groups = new Map<string, number[]>();
    for (const id of remainingIds) {
      const name = projectName(id);
      const group = groups.get(name) || [];
      group.push(id);
      groups.set(name, group);
    }
    groups.forEach((ids, name) => appendProjectGroup(results, name, ids));
  }
  const stopped = stoppedCardsSection();
  if (stopped) results.appendChild(stopped);
}

/** スマホの「最近の会話」。止まったカードが無ければ null。 */
function stoppedCardsSection(): HTMLElement | null {
  return buildStoppedCardsSection({
    variant: 'mobile',
    onOpen: (card, origin) => {
      (window as any).closeMobileSessionDrawer?.();
      openSessionCardView(card, origin);
    },
  });
}

export function updateMobileHomeCard(id: number) {
  if (!isMobileViewport()) return;
  const container = document.getElementById('mobile-home');
  if (!container) return;
  // A session can cross the project/filter boundaries, so a complete
  // monitoring-list refresh is safer than replacing one row in place.
  renderMobileHome();
}

/**
 * モバイル左ドロワーを描画する。
 * @param force true: 閉じているときでも描画（open 直前）。false: 開いているときだけ。
 *   session_update 経路から毎回フル再描画されるとタップ中に button が消えるため、
 *   閉じている間はスキップし、開いている間は短く debounce する。
 */
export function renderMobileSessionDrawer(force = false) {
  if (!isMobileViewport()) return;
  const drawerOpen = document.body.classList.contains('mobile-drawer-open');
  if (!force && !drawerOpen) return;

  if (force) {
    if (mhDrawerRenderTimer !== null) {
      clearTimeout(mhDrawerRenderTimer);
      mhDrawerRenderTimer = null;
    }
    paintMobileSessionDrawer();
    return;
  }

  // ライブ更新はまとめて描画。タップ中の DOM 破棄頻度を下げる。
  if (mhDrawerRenderTimer !== null) clearTimeout(mhDrawerRenderTimer);
  mhDrawerRenderTimer = window.setTimeout(() => {
    mhDrawerRenderTimer = null;
    if (!document.body.classList.contains('mobile-drawer-open')) return;
    paintMobileSessionDrawer();
  }, 120);
}

function paintMobileSessionDrawer(): void {
  if (!isMobileViewport()) return;
  const root = document.getElementById('mobile-drawer-content');
  if (!root) return;
  root.hidden = false;
  bindMhSessionTapRoot(root, 'drawer', '.mh-session-row');
  ensureSearchInput(root, 'mobile-drawer-search', mobileDrawerSearch, (value) => {
    mobileDrawerSearch = value;
    renderMobileDrawerResults();
  }, 'mobile_drawer_search_placeholder');
  renderMobileDrawerResults();
}

function renderMobileDrawerResults(): void {
  if (!isMobileViewport()) return;
  const root = document.getElementById('mobile-drawer-content');
  if (!root) return;
  // 再描画でスクロール位置がトップへ戻るとタップが別行にずれる。
  const scrollEl = root.querySelector<HTMLElement>('.mobile-drawer-body');
  const prevScrollTop = sessionListScrollBeforeRender(scrollEl, true);
  let body = root.querySelector<HTMLElement>('.mobile-drawer-body');
  if (!body) {
    body = document.createElement('div');
    body.className = 'mobile-drawer-body';
    root.appendChild(body);
  }
  body.innerHTML = '';

  // 新規セッションはドロワー最上部（セッション一覧より前）。
  // 末尾だとセッションが多いときにスクロールが必要で押しにくい。
  const spawnTop = document.createElement('section');
  spawnTop.className = 'mobile-drawer-section mobile-drawer-spawn-top';
  const spawn = document.createElement('button');
  spawn.type = 'button';
  spawn.className = 'ui-button ui-button--primary ui-button--regular mobile-drawer-action mobile-drawer-action--primary';
  spawn.textContent = t('mobile_new_session');
  spawn.addEventListener('click', () => {
    document.getElementById('new-session-btn')?.click();
  });
  spawnTop.appendChild(spawn);
  ensureMobilePresetsSection(spawnTop, true);
  body.appendChild(spawnTop);

  const viewSection = buildViewSwitchSection();
  if (viewSection) body.appendChild(viewSection);

  const ids = filteredOrderedIds(mobileDrawerSearch).filter(isSessionInSelectedListTab);
  const pendingIds = ids.filter(id => getSessionBucket(id) === 'pending');
  const sessionIds = ids.filter(id => getSessionBucket(id) !== 'pending');

  const pending = document.createElement('section');
  pending.className = 'mobile-drawer-section';
  pending.appendChild(buildSectionHeader('mobile_home_section_pending_count', pendingIds.length));
  for (const id of pendingIds) pending.appendChild(buildDrawerSessionEntry(id));
  body.appendChild(pending);

  const list = document.createElement('section');
  list.className = 'mobile-drawer-section';
  list.appendChild(buildSectionHeader('mobile_home_section_sessions'));
  if (ids.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'mh-empty mh-empty--compact';
    empty.textContent = t('mobile_home_search_empty');
    list.appendChild(empty);
  } else {
    for (const id of sessionIds) list.appendChild(buildDrawerSessionEntry(id));
  }
  body.appendChild(list);

  const stopped = stoppedCardsSection();
  if (stopped) {
    stopped.classList.add('mobile-drawer-section');
    body.appendChild(stopped);
  }

  const actions = document.createElement('section');
  actions.className = 'mobile-drawer-section mobile-drawer-actions';
  const home = document.createElement('button');
  home.type = 'button';
  home.className = 'ui-button ui-button--secondary ui-button--regular mobile-drawer-action';
  home.textContent = t('mobile_back');
  home.addEventListener('click', () => {
    set_activeSessionId(null);
    (window as any).closeMobileSessionDrawer?.();
    (window as any).syncMobileLayoutState?.();
    renderMobileHome();
  });
  const expose = document.createElement('button');
  expose.type = 'button';
  expose.className = 'ui-button ui-button--secondary ui-button--regular mobile-drawer-action';
  expose.textContent = `🌐 ${t('expose_btn')}`;
  expose.addEventListener('click', () => {
    (window as any).closeMobileSessionDrawer?.();
    document.getElementById('expose-btn')?.click();
  });
  const settings = document.createElement('button');
  settings.type = 'button';
  settings.className = 'ui-button ui-button--secondary ui-button--regular mobile-drawer-action';
  settings.textContent = t('mobile_drawer_settings_server');
  settings.addEventListener('click', (e) => {
    // 設定パネルは settings.ts が document の click で「外側クリック → 閉じる」を見ている。
    // ここで自分の click を止めないと、転送した click でパネルが開いた直後に
    // 元の click が document まで上がって同じ dispatch 内で閉じられる（＝押しても何も起きない）。
    // 同じ理由で usage-panel.ts の転送元も stopPropagation している。
    e.stopPropagation();
    (window as any).closeMobileSessionDrawer?.();
    document.getElementById('settings-btn')?.click();
  });
  const server = document.createElement('button');
  server.type = 'button';
  server.className = 'ui-button ui-button--secondary ui-button--regular mobile-drawer-action';
  server.textContent = t('server_btn');
  server.addEventListener('click', () => {
    (window as any).closeMobileSessionDrawer?.();
    openServerModal();
  });
  actions.append(home, expose, settings, server);
  body.appendChild(actions);

  sessionListScrollAfterRender(body, prevScrollTop, true);
}

window.addEventListener('approval-queue-updated', () => {
  if (!isMobileViewport()) return;
  renderMobileHome();
  // 閉じているドロワーを毎回フル再描画しない（open 時に force 描画する）。
  if (document.body.classList.contains('mobile-drawer-open')) {
    renderMobileSessionDrawer();
  }
});

// 止まった会話のカードの写しが変わったら（取り直した・× で外した）描き直す。
document.addEventListener(SESSION_CARDS_CHANGED_EVENT, () => {
  if (!isMobileViewport()) return;
  renderMobileHome();
  if (document.body.classList.contains('mobile-drawer-open')) renderMobileSessionDrawer();
});
for (const evName of ['user-prefs-mirrored', LAUNCH_PRESETS_CHANGED_EVENT, 'i18n-ready']) {
  document.addEventListener(evName, () => {
    if (!isMobileViewport()) return;
    renderMobileHome();
    if (document.body.classList.contains('mobile-drawer-open')) {
      renderMobileSessionDrawer();
    }
  });
}

window.renderMobileHome = renderMobileHome;
window.updateMobileHomeCard = updateMobileHomeCard;
(window as any).renderMobileSessionDrawer = renderMobileSessionDrawer;
