import { initializeSessionListTabs, renderSessionListTabs, isSessionInSelectedListTab, preserveSessionListSelection, visibleSessionListTree, revealSessionListOwner, sessionListScrollBeforeRender, sessionListScrollAfterRender, isSessionListStopped, noteSessionListOpened } from './session-list-tabs.js';
import { isApprovalPending } from './approval-store.js';
import { createHeadlessProgressElement, isHeadlessSession, refreshHeadlessProgress } from './headless-progress-dom.js';
import { sessionStartups } from './session-startup.js';
// --- ESM imports (generated) ---
import { t } from '../i18n.js';
import { apiFetch, escapeHtml, ti18n } from './util.js';
import { activeSessionId, collapsedGroups, dragOverCardEl, dragOverGroupEl, dragSrcGroupKey, dragSrcId, groupOrder, openProjectKey, orderSessions, projectFavorites, saveCollapsedNodes, saveGroupOrder, saveProjectFavorites, saveSessionOrder, sessionOrder, sessions, set_actionBarFocusIdx, set_activeSessionId, set_dragOverCardEl, set_dragOverGroupEl, set_dragSrcGroupKey, set_dragSrcId, set_groupOrder, set_openProjectKey, terminals, isReconnectHeld } from './state.js';
import { NO_PROJECT_KEY, buildSidebarTree, deriveProjectKeyFromCwd, flattenSidebarTree, moveToSiblingFront, projectBoxKeyAfterSessionCardSelection, projectKeyForSession } from './sidebar-tree.js';
import { attachProjectPathPopover } from './project-group-path-popover.js';
import { collectCardNotes, computeBaselines, type CardBaselines, type CardNote } from './session-card-notes.js';
import { attachSessionCardPopover, hideSessionCardPopover, refreshSessionCardPopover } from './session-card-popover.js';
import { STORAGE_SIDEBAR_PIN_MIGRATED_KEY, isTurnEndBellOff, setTurnEndBellOff, setUserPref } from './user-prefs.js';
import { isApproveAllEverySession, isApproveAllOn, isApproveAllSessionOn, setApproveAll } from './approve-all.js';
import { dismissSession, inputEl, requestSessionHistoryReset, restoreInputStateFor, saveInputStateFor, updateInputAffordance } from '../app.js';
import { renderZeroSessionEmptyState } from './zero-session-empty-state.js';
import { attachTerminal, claimPtyResizeOwnership, ensureTerminal, refitAndStickTerminalToBottomAfterLayoutSettles, refitAndStickTerminalToBottomSoon, revealApprovalPromptForSession, scrollTerminalToBottomSoon, syncLiveStatusLongproc, syncPtySizeToViewportAfterLayout, updateScrollLockBtn } from './terminal.js';
import { appConfirm, applyActiveSessionViewMode, filterFirstMessage, getQuickCommand, openCardCtxMenu, renderSessionInfoChip, setActiveTab, updateChatCountBadge } from './settings.js';
import { pickRestoreSession } from './project-view-memory.js';
import { readOpenProjectKey, readProjectView, runWithProjectViewRestore, saveOpenProjectKey, saveProjectView } from './project-view-store.js';
import { openSessionWhenReady, syncElapsedTimer } from './ws-client.js';
import { renderApprovalSuppressedBannerFor } from './approval-ui.js';
import { isAIOrCustomProvider, releaseActionBarIfOwnedByOther, renderApprovalFromStore, setActionBarFocus } from './approval.js';
import { getSessionAgentInfo, getSessionCtxPct, onActiveSessionChanged } from './token-statusbar.js';
import { rewireChatHistorySub } from './chat-history.js';
import { doneSummaryDisplayText, doneSummaryKindSuffix, doneSummaryLine, getDoneSummary } from './done-summary.js';
import { setActiveSessionForPayload } from './chat-payload.js';
import { FilesTabManager } from './files-view.js';
import { dirnameForPath } from './path-links.js';
import { getHubWorkflowEntry, hasActiveHubWorkflow, isHubWorkflowAuthoritative } from './workflow-store.js';
import { formatLongprocDuration, longprocBadgeClass, longprocStatus } from './longproc.js';
import { openRelayDialog } from './relay-dialog.js';
import { openDeriveDialog } from './derive-dialog.js';
import { openHandoffListDialog } from './handoff.js';
import { openNextSpawnConfirmationFor, pendingSpawnConfirmationCount } from './spawn-confirm.js';
import { currentSessionStripTab, renderSessionStrip } from './session-strip.js';
import { captureTerminalView, restoreTerminalView, terminalViewFollows } from './session-view-position.js';
// C4 (plan_memo-panel.md): メモの件数バッジ。memo-panel.ts は spawn-panel.ts を import し、
// spawn-panel.ts は providerIconHtml のためこのファイルを import している。session-list.ts が
// memo-panel.ts を直接 import すると session-list → memo-panel → spawn-panel → session-list の
// 循環になる（scripts/check-web-module-init.mjs が拾う TDZ の型）ため、循環を作らない
// memo-model.ts（path-detect.js しか import しない葉モジュール）からだけ読む。
import { MEMOS_CHANGED_EVENT, openMemoCountForCwd } from './memo-model.js';
// 別窓タブモードの判定。何も import しない葉モジュール（循環を作らない）。
import { forwardDetachedActivate, isDetachedTabView } from './detached-view-mode.js';
// provider アイコンは末端モジュール provider-icon.ts が持つ（他モジュールを import しない）。
// このファイルの内部でも使うので import し、既存の import 元のために再 export する。
import { providerDisplayName, providerIconHtml, safeClassToken } from './provider-icon.js';
import { onProviderDeclarationsChanged, providerBadgeLetter, providerSortOrder } from './provider-declarations.js';
// 止まった × のカード。写しは session-cards.ts、前の画面と［続ける］、「最近の会話」の 🕘 タブは
// session-card-view.ts が持つ（一覧の末尾には会話の器を付けない）。
// 知らせの名前は何も import しない session-cards-model.ts から読む（読み込みの瞬間に
// listener を付けるため。循環 import の TDZ を避ける）。
import { SESSION_CARDS_CHANGED_EVENT } from './session-cards-model.js';
import { dismissCardOfStoppedLive, isStoppedLiveState, sessionCardForLive } from './session-cards.js';
import { openSessionCardView } from './session-card-view.js';
export { providerDisplayName, providerIconHtml, safeClassToken };

// Extracted from app.js. Keep classic-script global scope; no module wrapper.

// ---- セッション管理 ----

const SESSION_CARD_COLORS = ['blue', 'green', 'orange', 'red', 'purple'];
let activeSessionColorFilter = '';

// スマホ幅判定（他モジュールと同じ 720px 基準）。セッション切替時の入力欄
// 自動フォーカスを PC だけに限定するために使う。
const _mobileMql = (typeof window !== 'undefined' && typeof window.matchMedia === 'function')
  ? window.matchMedia('(max-width: 720px)') : null;
function isMobileViewport(): boolean { return !!_mobileMql?.matches; }

export async function patchSessionMeta(id: number, patch: Record<string, unknown>): Promise<boolean> {
  try {
    const res = await apiFetch(`/api/sessions/${encodeURIComponent(String(id))}/meta`, {
      method: 'PATCH',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(patch),
    });
    if (!res.ok) return false;
    const data = await res.json();
    const session = sessions.get(id) as any;
    if (session && data?.session_meta) Object.assign(session, data.session_meta);
    renderSessionList();
    return true;
  } catch (_) {
    return false;
  }
}

function sessionDisplayTitle(s: any): string {
  return String(s?.label || s?.auto_title || '');
}

// 起動時の権限モードの表示名。値は wrapper が申告した「実際に CLI へ付けた
// フラグ」で、語彙は各 CLI の --permission-mode 相当（段 attended/bounded/full
// とは別物）。表に無い値は Hub 側が増えたときにそのまま素通しする（ここで
// 握りつぶすと、画面だけ古いまま黙って値が消える）。
const PERMISSION_MODE_LABELS: Record<string, string> = {
  plan: 'Plan',
  acceptEdits: 'Accept edits',
  dontAsk: "Don't ask",
  auto: 'Auto',
  bypassPermissions: 'Bypass',
  bounded: 'Bounded',
};

function permissionModeLabel(mode: string): string {
  const known = PERMISSION_MODE_LABELS[mode];
  return ti18n(`permission_mode_${mode}`, known || mode);
}

// 上部のセッション情報チップに出す「起動時: <モード>」。**起動時の 1 点の値**
// であることを文言で言い切る（ライブ値を観測する経路はどの provider にも無い。
// claude の statusLine payload にも権限モードは無く、セッション中に CLI 側で
// 切り替えても Hub には届かない。実測は docs/local/reference/reference_usage-display.md）。
// 権限のフラグを 1 つも付けずに起動したセッションは値が空なので、空文字＝チップごと
// 出さない（「不明」を出さない・C5, plan_cross-provider-agent-ux-adoption.md）。
// 全許可（bypassPermissions）は取り違えると危ないので、modifier で色を変える。
export function permissionModeChipHtml(rawMode: unknown): string {
  const mode = String(rawMode || '').trim();
  if (!mode) return '';
  const label = permissionModeLabel(mode);
  const text = ti18n('card_permission_mode', `At launch: ${label}`, { mode: label });
  const tip = ti18n(
    'card_permission_mode_tooltip',
    `Permission mode this session was started with: ${label}. It is the value at launch, not a live one — a change made inside the CLI afterwards is not shown here.`,
    { mode: label },
  );
  const cls = mode === 'bypassPermissions' ? 'session-permission-chip bypass' : 'session-permission-chip';
  return `<span class="${cls}" data-tooltip="${escapeHtml(tip)}">${escapeHtml(text)}</span>`;
}

// 引き継ぎの後継を逆引きする（子 plan:
// docs/local/plan_derived-session-launch_c3_derive-launch.md 内部 C4）。
// 記録は後継側にしか無い（前任は止まっているので後から書けない）ので、生きている
// セッションの中から「自分を前任として立ったもの」を探す。終了した後継は
// ↪ 一覧（/api/handoff の handoff_to）が受け持つ。
// 2 本立てたことがあれば新しい方（ID が大きい方）を出す — Hub 側の
// fillHandoffSuccessors と同じ選び方。
function successorSessionIDOf(sessionID: number): number {
  let newest = 0;
  sessions.forEach((other: any) => {
    if (Number(other?.handoff_from || 0) !== sessionID) return;
    const id = Number(other?.id || 0);
    if (id > newest) newest = id;
  });
  return newest;
}

function appendSessionColorFilters(root: HTMLElement): void {
  const used = SESSION_CARD_COLORS.filter(color => Array.from(sessions.values()).some((s: any) => s.color === color));
  if (used.length === 0) return;
  const filters = document.createElement('div');
  filters.className = 'session-color-filters';
  const all = document.createElement('button');
  all.type = 'button';
  all.className = 'session-color-filter' + (!activeSessionColorFilter ? ' active' : '');
  all.textContent = ti18n('session_color_all', 'All');
  all.onclick = () => { activeSessionColorFilter = ''; renderSessionList(); };
  filters.appendChild(all);
  used.forEach(color => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = `session-color-filter color-${color}` + (activeSessionColorFilter === color ? ' active' : '');
    button.textContent = ti18n(`session_color_${color}`, color);
    button.setAttribute('aria-label', ti18n('session_color_filter', `Filter by ${color}`, { color }));
    button.onclick = () => { activeSessionColorFilter = activeSessionColorFilter === color ? '' : color; renderSessionList(); };
    filters.appendChild(button);
  });
  root.appendChild(filters);
}

export function updateSessionListActiveCard(id) {
  // 開いたセッションの「止まった後まだ開いていない」印（タブの数字・黄色い●）を消す。
  // セッションを開く 2 つの経路（activateSession / activateSessionForMultiPane）が
  // どちらもここを通る。
  const stoppedMarkCleared = noteSessionListOpened(id);
  revealSessionListOwner(id);
  const root = document.getElementById('sessions');
  if (!root) return;
  root.querySelectorAll('.card').forEach(card => {
    const cid = parseInt(card.dataset.sessionId, 10);
    card.classList.toggle('active', cid === id);
  });
  if (stoppedMarkCleared) updateSessionCardStateInPlace(id);
  // 帯の「いま開いているセッション」の印も同じタイミングで付け替える
  // （activateSession / activateSessionForMultiPane の両方がここを通る）。
  renderSessionStrip();
}

// 開いたまま別のアプリやタブへ移っている間に止まったセッションは、見ていないので印が付く。
// 画面へ戻った時点で目の前に出ているので、開いたのと同じに扱う。
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState !== 'visible' || activeSessionId === null) return;
  if (noteSessionListOpened(activeSessionId)) updateSessionCardStateInPlace(activeSessionId);
});

// C4: focusSlot → activateSession → focusSlot の無限ループ防止フラグ
export let _multiPaneFocusSyncing = false;

/**
 * C4: マルチペインのフォーカス切替用の軽量版 activateSession。
 * シングルビュー固有の処理（ensureTerminal / attachTerminal / FilesTabManager 等）は
 * 行わず、activeSessionId の更新と承認パネルの描き直し・サイドバー更新のみ実施する。
 * multi-pane.js の focusSlot() から呼ばれる。
 */
export function activateSessionForMultiPane(id) {
  if (activeSessionId !== null && activeSessionId !== id) {
    saveInputStateFor(activeSessionId);
  }
  set_activeSessionId(id);
  claimPtyResizeOwnership(id);
  if (typeof window.syncMobileLayoutState === 'function') window.syncMobileLayoutState();
  if (typeof window.closeMobileSessionDrawer === 'function') window.closeMobileSessionDrawer();
  restoreInputStateFor(id);
  const t = terminals.get(id);
  if (t) {
    t.autoScroll = true;
    const switchStartedAt = Date.now();
    scrollTerminalToBottomSoon(id, { force: true, passes: 4, startedAt: switchStartedAt });
    refitAndStickTerminalToBottomAfterLayoutSettles(id, {
      force: true,
      passes: 4,
      startedAt: switchStartedAt,
    });
  }
  // 承認 UI をフォーカスセッション向きに更新
  renderApprovalSuppressedBannerFor(id);
  // フォーカスセッションの実行中状態を入力欄／送信ボタンへ反映
  updateInputAffordance();
  // 直前のフォーカスセッションのパネルが残っていたら先に捨て、ストアの記録からその場で描く
  // （Hub の記録を写したストアは、見ていないセッションの承認も持っている）。
  releaseActionBarIfOwnedByOther(id);
  renderApprovalFromStore(id);
  revealApprovalPromptForSession(id);
  // サイドバーのアクティブカードを更新
  updateSessionListActiveCard(id);
  // チャット件数バッジ・セッション情報チップも更新
  if (typeof updateChatCountBadge === 'function') updateChatCountBadge();
  if (typeof renderSessionInfoChip === 'function') renderSessionInfoChip();
  if (typeof syncElapsedTimer === 'function') syncElapsedTimer();
  onActiveSessionChanged();
}
// multi-pane.js から参照できるよう window に公開
window.activateSessionForMultiPane = activateSessionForMultiPane;

export function activateSession(id) {
  // 別窓タブモード（/?view=detached-tab）では本体の処理を走らせない。PTY の大きさの主導権を
  // Hub へ名乗り出る・入力欄や承認パネルに触る・スポーン確認を開く、はどれも本体の窓の仕事。
  // 表示するセッションは detached-view.ts が決める（plan_detached-tab-windows.md C2）。
  if (isDetachedTabView()) { forwardDetachedActivate(id); return; }
  const wasWorkspace = document.getElementById('multi-view')?.dataset.paneMode === 'workspace' &&
    !document.getElementById('multi-view')?.hidden;
  const previousArea = document.getElementById('display-area');
  if (previousArea && !previousArea.hidden && previousArea.classList.contains('mode-terminal')) {
    captureTerminalView(terminals.get(activeSessionId));
  }
  // C3 (plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md): 「その親が
  // アクティブになったとき」に確認ダイアログを開く唯一のフック。関数の冒頭で
  // スケジュールしておくことで、この下の早期 return（マルチペイン委譲）を通っても
  // 通常ビューの経路を最後まで通っても、どちらの後でも実行される。queueMicrotask
  // にしているのは、この関数の残り（set_activeSessionId 等）が確実に終わってから
  // openNextSpawnConfirmationFor 内の activeSessionId 判定を走らせるため。
  // activateSessionForMultiPane には同じフックを足さない（別窓 Grid が直接呼ぶ経路
  // なので、そちらは Hub タブへ戻って親を選び直すまで割り込ませない）。
  queueMicrotask(() => openNextSpawnConfirmationFor(id));
  // C4: マルチタブが開いているとき、外部からの activateSession 呼び出し（承認自動移動等）は
  // 軽量版にリダイレクトし、シングルビュー固有の処理（attachTerminal 等）を実行しない。
  // _multiPaneFocusSyncing フラグが立っているときは再帰防止のためスキップ。
  if (!_multiPaneFocusSyncing) {
    const multiView = document.getElementById('multi-view');
    const mgr = window.multiPaneManager;
    if (multiView && !multiView.hidden && multiView.dataset.paneMode !== 'workspace' && mgr) {
      // フォーカス対象スロットのインデックスを探す
      const slotIdx = mgr.slots.findIndex(s => s && s.session && s.session.id === id);
      _multiPaneFocusSyncing = true;
      try {
        if (slotIdx >= 0) {
          // スロットが見つかった: フォーカスを移動（DOM + activeSessionId 更新）
          mgr.focusSlot(slotIdx);
        } else {
          // スロット外のセッション（表示数超過）: activeSessionId のみ更新
          activateSessionForMultiPane(id);
        }
      } finally {
        _multiPaneFocusSyncing = false;
      }
      return;
    }
  }
  if (activeSessionId !== null && activeSessionId !== id) {
    saveInputStateFor(activeSessionId);
  }
  set_activeSessionId(id);
  claimPtyResizeOwnership(id);
  if (typeof window.syncMobileLayoutState === 'function') window.syncMobileLayoutState();
  if (typeof window.closeMobileSessionDrawer === 'function') window.closeMobileSessionDrawer();
  // A3: スマホ簡易ターミナル（チャットトランスクリプト表示）を即時更新。
  // 1 秒間隔の定期更新を待たず、セッション切替直後に新セッションのバッファを描く。
  if (typeof (window as any).refreshMobileTerminalLite === 'function') {
    (window as any).refreshMobileTerminalLite();
  }
  restoreInputStateFor(id);
  // files/git 表示からセッションカードへ戻る場合、先にターミナルを表示してから
  // attach/fit/detect しないと、承認 UI 検出と最下部スナップが hidden レイアウトを基準に走る。
  FilesTabManager.switchToSessionView();
  ensureTerminal(id);
  attachTerminal(id);
  updateScrollLockBtn();
  // 切替先セッションの実行中状態に合わせて入力欄プレースホルダ／送信ボタンを更新
  updateInputAffordance();
  renderApprovalSuppressedBannerFor(id);
  // 切替元のパネルが残っていたら先に捨て、ストアの記録からその場で描く。タイマーも台帳の
  // 取り直しも待たない（別のセッションを見ている間に届いた承認が、切り替えても描かれない
  // 行き止まりがあった。bugfix_approval-panel-blank-on-switch_2026-09-23.md）。
  releaseActionBarIfOwnedByOther(id);
  renderApprovalFromStore(id);
  updateSessionListActiveCard(id);
  updateShellBadge(id);
  updateQuickCmdButtons(id);
  // C2: D11 セッション情報チップ更新 + D13 セッション毎モード復元 + チャット件数バッジ購読
  if (typeof renderSessionInfoChip === 'function') renderSessionInfoChip();
  if (wasWorkspace && window.multiPaneManager?.hasSessionWorkspace?.(id)) setActiveTab(id, 'terminal');
  else if (typeof applyActiveSessionViewMode === 'function') applyActiveSessionViewMode();
  if (typeof rewireChatHistorySub === 'function') rewireChatHistorySub(id);
  // chat-payload (内蔵プロキシ経由 payload 表示) のアクティブセッションを切替
  setActiveSessionForPayload(id);
  // スマホはセッションへ移動した瞬間にフォーカスするとソフトキーボードが立ち上がり、
  // 画面の下半分が隠れて本文が読めなくなる（2026-08-17 report）。PC はキーボードが
  // 常時出ているので従来どおり即入力できる状態にする。
  if (!isMobileViewport()) inputEl.focus();
  if (typeof window._wakewordSessionChanged === 'function') window._wakewordSessionChanged();
  const sessionInfo = sessions.get(id);
  if (sessionInfo) {
    const label = sessionInfo.label
      ? `[${sessionInfo.label}] #${id}`
      : `#${id}`;
    FilesTabManager.updateSessionTabLabel(label);
  }
  if (typeof syncElapsedTimer === 'function') syncElapsedTimer();
  onActiveSessionChanged();
  // A remembered history viewport must not be replaced by the old force-to-bottom path.
  const terminalEntry = terminals.get(id);
  if (!terminalViewFollows(terminalEntry)) {
    restoreTerminalView(terminalEntry);
    updateScrollLockBtn();
    return;
  }
  const switchStartedAt = Date.now();
  scrollTerminalToBottomSoon(id, { force: true, passes: 4, startedAt: switchStartedAt });
  requestAnimationFrame(() => {
    if (activeSessionId !== id) return;
    refitAndStickTerminalToBottomSoon(id, { force: true, passes: 4, startedAt: switchStartedAt });
  });
  refitAndStickTerminalToBottomAfterLayoutSettles(id, {
    force: true,
    passes: 4,
    startedAt: switchStartedAt,
  });
}

export function updateShellBadge(id) {
  const el = document.getElementById('terminal-shell-info');
  if (!el) return;
  const s = id !== null ? sessions.get(id) : null;
  const shell = s?.shell || '';
  const label = shell === 'direct' ? ti18n('session_shell_direct', 'Direct launch') : shell;
  el.textContent = label ? ' · ' + label : '';
}

// provider 別の quick コマンドボタン制御。
// Ollama REPL は `/model` を持たず（近いのは `/load`）、Hub 側のスラッシュピッカーも
// Claude/Codex 専用候補で構成されているため、Ollama セッションでは両方を非活性化する。
// Shell session も同様に `/model` とスラッシュピッカーを非活性化する。
// `/clear` は Ollama REPL にも実在し意味も一致するため活性のまま残す。
export function updateQuickCmdButtons(id) {
  const s = id !== null ? sessions.get(id) : null;
  const provider = s?.provider || '';
  const isOllama   = provider === 'ollama';
  const isLMStudio = s?.route === 'lm-studio';
  const isShell    = provider === 'shell';
  const shouldDisable = isOllama || isLMStudio || isShell;
  const modelBtn  = document.getElementById('quick-model-btn');
  const pickerBtn = document.getElementById('slash-picker-btn');
  // スロット 2 は歴史的に /model 用の別名だが、中身は利用者が自由に書き換えられる。
  // 「bug fix」のような普通の文言を入れたスロットまで shell / Ollama で無効にすると、
  // 送れるはずの定型文が #3 だけ押せなくなる。無効にするのは /model 系のときだけ。
  const modelSlotIsModelCmd = /^\/model(\s|$)/i.test(getQuickCommand(2));
  for (const btn of [modelBtn, pickerBtn]) {
    if (!btn) continue;
    const off = shouldDisable && (btn !== modelBtn || modelSlotIsModelCmd);
    btn.disabled = off;
    if (off) btn.setAttribute('aria-disabled', 'true');
    else btn.removeAttribute('aria-disabled');
  }
}

export function stateLabel(state) {
  return t('state_' + state) || state;
}

// 状態記号はテキストのグリフ（⚑ / ⌨ / ● / ◌ / ✕）ではなく SVG で描く。
// グリフは 1 文字ごとにフォールバック先のフォントが変わり、送り幅も墨の位置も
// 揃わない（実測: Segoe UI で ●=7.9px / ⚑=9.5px / ⌨=14.7px / ✕=10.7px）。
// 「同じ大きさに見えない・同じ高さに乗らない」はここが原因で、CSS の translateY を
// 足しても状態ごとにズレ量が違うため直らない。provider アイコンと同じ 16x16 viewBox
// に統一すると、墨の中心が座標で決まるので状態が変わっても位置と大きさが動かない。
const STATE_ICON_SVG = {
  flag: '<path d="M5 2.7v10.6" stroke-width="1.6" stroke-linecap="round"/><path d="M6.4 3.5 12.1 6.1 6.4 8.7Z" stroke="none"/>',
  keyboard: '<rect x="2.4" y="4.6" width="11.2" height="6.8" rx="1.6" fill="none" stroke-width="1.4"/><path d="M5 7.4h.01M7.6 7.4h.01M10.2 7.4h.01M5.6 9.6h4.8" stroke-width="1.4" stroke-linecap="round"/>',
  dot: '<circle cx="8" cy="8" r="3.6" stroke="none"/>',
  ring: '<circle cx="8" cy="8" r="3.5" fill="none" stroke-width="1.5" stroke-dasharray="2.3 1.9"/>',
  cross: '<path d="m4.7 4.7 6.6 6.6M11.3 4.7 4.7 11.3" stroke-width="1.7" stroke-linecap="round"/>',
  // 完了（ワークフローの各エージェント）。✓ のグリフを使うと他の記号とフォントが
  // 変わって高さも送り幅も揃わないので、同じ 16x16 の座標系で描く。
  check: '<path d="m3.9 8.4 2.9 2.9 5.3-6.3" fill="none" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>',
  // 子起動の確認待ち（pending-spawn-confirm）専用の記号。既存の awaiting_approval（flag）
  // と混同されないよう、あえて別の形にしている（角丸四角＋十字＝「新しい子を追加できる」の意匠）。
  spawnPending: '<rect x="3.2" y="3.2" width="9.6" height="9.6" rx="2" fill="none" stroke-width="1.4"/><path d="M8 5.6v4.8M5.6 8h4.8" stroke-width="1.4" stroke-linecap="round"/>',
};

export function stateIconSvgHtml(kind) {
  const body = STATE_ICON_SVG[kind] || STATE_ICON_SVG.dot;
  return `<svg class="card-state-svg" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" width="14" height="14" fill="currentColor" stroke="currentColor" aria-hidden="true">${body}</svg>`;
}

// セッション帯（session-strip.ts）も同じ記号と同じ状態の意味を使うため export する。
// 帯だけが別の規則で状態を描くと、サイドバーと帯で同じセッションが違う状態に見える。
export function stateActivityDecoration(s) {
  const state = s?.state || 'standby';
  const baseLabel = stateLabel(state);
  if (s.awaiting_approval) {
    const activityLabel = ti18n('card_activity_awaiting_approval', 'Awaiting approval');
    return { className: 'awaiting-approval', iconKind: 'flag', label: activityLabel === baseLabel ? baseLabel : `${baseLabel}: ${activityLabel}` };
  }
  // C3 (plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md): AI 本体の
  // 承認（awaiting_approval、上の分岐）が立っていないときに限って、子起動の確認待ちを
  // 出す。子起動の確認は AI 本体の承認より優先度を上げない。
  const pendingSpawnConfirmCount = pendingSpawnConfirmationCount(s.id);
  if (pendingSpawnConfirmCount > 0) {
    const activityLabel = pendingSpawnConfirmCount > 1
      ? ti18n('card_pending_spawn_confirm_count', '{count} pending child spawn confirmations', { count: pendingSpawnConfirmCount })
      : ti18n('card_activity_pending_spawn_confirm', 'Child spawn awaiting confirmation');
    return { className: 'pending-spawn-confirm', iconKind: 'spawnPending', label: `${baseLabel}: ${activityLabel}` };
  }
  if (s.awaiting_user) {
    const activityLabel = ti18n('card_activity_awaiting_input', 'Awaiting input');
    return { className: 'awaiting-input', iconKind: 'keyboard', label: `${baseLabel}: ${activityLabel}` };
  }
  if (state === 'waiting') return { className: 'awaiting-approval', iconKind: 'flag', label: baseLabel };
  // running を workflow_active より先に判定する。Hub 側は
  // internal/hub/idle_state.go で WorkflowActive = !OutputIdle && !AwaitingUser、
  // internal/hub/session_activity.go の DisplayState() が WorkflowActive のとき
  // "running" を返すので、running のセッションは必ず workflow_active も立っている。
  // 逆順にすると running の回転スピナーに到達できず、実行中がずっと workflow-active の
  // グレーのパルス（--muted-2）で描かれ「動いている感じがしない」表示になる。
  // running は workflow_active と同じ ring（破線円）を使うが、色（緑）と
  // アニメーション（state-spin の回転。workflow_active は state-pulse の拡大縮小）で区別する。
  if (state === 'running') return { className: '', iconKind: 'ring', label: baseLabel };
  if (s.workflow_active) {
    const activityLabel = ti18n('card_activity_workflow_active', 'Processing');
    return { className: 'workflow-active', iconKind: 'ring', label: `${baseLabel}: ${activityLabel}` };
  }
  if (state === 'error' || state === 'disconnected') return { className: '', iconKind: 'cross', label: baseLabel };
  // 「起動中…」の表示が端末の上に出ている間（登録済みで、最初の画面がまだ出ていない）は、
  // Hub がスタンバイと返していても実行中の回る輪で描く。起動中は最初の画面が出るまで出力が
  // 無い・途切れることがあり、Hub の「直近 3 秒に出力があるか」だけに任せると、起動を待って
  // いる最中のカードが静止した ● になる。表示が消える（画面が出る・失敗する）と、また Hub の
  // 状態だけで描く。クラス名に running を付けるのは、回転と緑がその名前の CSS にあるため
  // （カード・セッション帯・ステータスバーの 3 か所とも同じ名前を見る）。
  if (sessionStartups.forSession({ id: Number(s.id), startedAt: String(s.started_at || '') })?.phase === 'starting') {
    const activityLabel = ti18n('startup_pending', 'Starting…');
    return { className: 'running', iconKind: 'ring', label: `${stateLabel('running')}: ${activityLabel}` };
  }
  // 作業を終えて止まった後、まだ開いていないセッションは同じ ● を黄色で描く（開くと従来の
  // グレーに戻る）。タブの枠付きの数字と同じ記録（session-list-tabs.ts）を見るので、
  // タブの数字とカードの黄色い●は常に同じセッションを指す。
  if (isSessionListStopped(s)) {
    const activityLabel = ti18n('card_activity_stopped_unseen', 'Finished, not opened yet');
    return { className: 'stopped-unseen', iconKind: 'dot', label: `${baseLabel}: ${activityLabel}` };
  }
  // standby は塗りつぶし ● のまま。同じ状態を出す他の 2 箇所（サマリーチップの
  // .chip-dot / ステータスバーの .tsb-pdot）はどちらも state によらず塗りつぶしの
  // 丸で、色だけで区別している。ここだけ中空 ○ だと同じ状態が画面内で別の形になる。
  // running との区別は、色（--badge-running-text / --badge-standby-text）に加えて
  // 形（running は回転する破線の輪、standby は静止した塗りつぶし丸）も担う。
  return { className: '', iconKind: 'dot', label: baseLabel };
}

// セッションカード（サイドバーの .card）に付ける状態クラスの単一ソース。一覧を描き直すとき（renderSessionList）と、
// その場で状態だけ書き換えるとき（updateSessionCardStateInPlace）の 2 か所が同じ規則で付け外しする。2 か所に別々に
// 書くと、片方だけに新しいクラスが足されて「描き直したときだけ枠が出る／状態更新では消えない」食い違いになる。
// 見た目（枠・左バー・色）は styles.css の「状態の枠」ブロックにある。
/** カードに付け外しする状態クラスの全部。updateSessionCardStateInPlace はこの全部を toggle する。 */
export const SESSION_CARD_STATE_CLASSES = ['running', 'waiting', 'awaiting-approval', 'stopped-unseen', 'pending-spawn-confirm'] as const;
type SessionCardStateClass = typeof SESSION_CARD_STATE_CLASSES[number];
/**
 * Hub の state と、stateActivityDecoration が返した付帯状態のクラス名から、カードに付ける状態クラスを返す。
 * running / waiting は Hub の state だけで決める（起動中の回る輪の activity.className 'running' はカードの枠に使わない）。
 */
export function sessionCardStateClasses(state: string, activityClassName: string): SessionCardStateClass[] {
  const classes: SessionCardStateClass[] = [];
  if (state === 'running' || state === 'waiting') classes.push(state);
  if (activityClassName === 'awaiting-approval' || activityClassName === 'stopped-unseen' || activityClassName === 'pending-spawn-confirm') {
    classes.push(activityClassName);
  }
  return classes;
}

// provider アイコンの定義（図形・頭文字・色）と表示名（providerDisplayName）は provider-icon.ts が単一ソース。
// 呼び出し元 10 ファイルの import を変えずに済ませるため、ここから再 export する。

// モデル名は provider が返す opaque な値をそのまま表示する。命名規則を推測して
// 略称・family・衝突回避を作ると、新しい provider/model のたびに保守が発生する。
function cardProviderModelHtml(s) {
  // モデル名・effort は getSessionAgentInfo が唯一の解決点（ステータスバー・
  // タブチップと同じ値。s.model だけを見ると relay しか値を持たない場面で
  // カードだけ空になる）。
  const info = getSessionAgentInfo(Number(s?.id));
  const modelName = info.model;
  const localRoute = (s?.route === 'ollama' || s?.route === 'lm-studio') ? s.route : '';
  const providerKey = localRoute || String(s?.provider || '').trim();
  if (!providerKey && !modelName) return '';
  const providerLabel = providerKey ? providerDisplayName(providerKey) : '';
  const effort = info.effort;
  const tooltip = [providerLabel, modelName, effort].filter(Boolean).join(' · ');
  const providerIcon = providerKey ? providerIconHtml(providerKey, 14) : '';
  const modelHtml = modelName
    ? `<span class="card-model-name" aria-hidden="true">${escapeHtml(modelName)}</span>`
    : '';
  return `<span class="card-provider-model" role="img" data-tooltip="${escapeHtml(tooltip)}" title="${escapeHtml(tooltip)}" aria-label="${escapeHtml(tooltip)}">${providerIcon}${modelHtml}</span>`;
}

// 旧ピン留め（sessions.pinned）を、1 度だけ兄弟順の先頭へ変換する。
//
// pinned は以前「プロジェクトから引き抜いて Pinned という別の箱へ移す」印だった。
// 箱を廃止したので、同じ意図（上に置いておきたい）を兄弟順で表し直す。変換後は
// pinned を読まない・書かない。列（internal/sessionstore/store.go）は残す。
//
// 2 回目以降の起動で利用者の並びを勝手に書き換えないよう、済みの印を user_prefs へ
// 置く（端末をまたいで共有される）。
export function migratePinnedSessionsOnce(): void {
  try {
    if (localStorage.getItem(STORAGE_SIDEBAR_PIN_MIGRATED_KEY) === '1') return;
  } catch (_) { /* localStorage が使えない環境では毎回スキップしない（下で印を立てる） */ }

  const pinned = (Array.from(sessions.values()) as any[]).filter(s => s && s.pinned);
  // 既存の並びの相対順を保つため、後ろのものから順に先頭へ送る。
  const ordered = pinned
    .map(s => ({ id: s.id, rank: sessionOrder.indexOf(s.id) }))
    .sort((a, b) => (b.rank === -1 ? Number.MAX_SAFE_INTEGER : b.rank) - (a.rank === -1 ? Number.MAX_SAFE_INTEGER : a.rank));
  for (const entry of ordered) {
    const next = moveToSiblingFront(sessionOrder, Array.from(sessions.values()) as any[], entry.id);
    sessionOrder.length = 0;
    sessionOrder.push(...next);
  }
  if (ordered.length > 0) saveSessionOrder();
  setUserPref('sidebar_pin_migrated', true);
}

// セッションを自分の器（プロジェクト、または親セッション）の中で兄弟順の先頭へ動かす。
// 入口はモバイルの行アクションだけ（PC のサイドバーは D&D で並べ替える）。
export function moveSessionToSiblingFront(id: number): void {
  const next = moveToSiblingFront(sessionOrder, Array.from(sessions.values()) as any[], id);
  // sessionOrder は他モジュールが同じ配列参照を見ているので、差し替えずに中身を入れ替える。
  sessionOrder.length = 0;
  sessionOrder.push(...next);
  saveSessionOrder();
  renderSessionList();
  // マルチタブが開いているときはペインスロット順も更新する。
  // render() → renderSessionList() の再帰を防ぐため _c5SidebarUpdating フラグを立てておく。
  const mv = document.getElementById('multi-view');
  if (mv && !(mv as any).hidden && window.multiPaneManager) {
    window._c5SidebarUpdating = true;
    try { window.multiPaneManager.render(); }
    finally { window._c5SidebarUpdating = false; }
  }
}

// カードの ⋯ メニュー（右クリックも同じ）に載せる、このセッション固有の操作。
// 以前はカード右上のボタンだったもの。出す条件はボタンだったときと同じ。
export interface CardSessionAction { action: string; icon: string; label: string; run: () => void; }
// 全部承認が効いているカードの印。セッションごとのオンなら押すとオフ、全体のオンだけなら
// 説明だけ（全体は画面上部の帯と設定から切る。1 枚のカードから全体を切らない）。
function approveAllBadgeHtml(s: any): string {
  if (!isAIOrCustomProvider(String(s.provider || '')) || !isApproveAllOn(s.id)) return '';
  if (isApproveAllSessionOn(s.id)) {
    const tip = t('approve_all_card_badge');
    return `<span class="card-approve-all" role="button" tabindex="0" data-tooltip="${escapeHtml(tip)}" aria-label="${escapeHtml(tip)}">✅</span>`;
  }
  const tip = isApproveAllEverySession() ? t('approve_all_card_badge_all') : t('approve_all_card_badge');
  return `<span class="card-approve-all" data-tooltip="${escapeHtml(tip)}" aria-label="${escapeHtml(tip)}">✅</span>`;
}

export function cardSessionActions(s: any): CardSessionAction[] {
  const items: CardSessionAction[] = [];
  const isAI = isAIOrCustomProvider(String(s.provider || ''));
  // 派生起動（引き継ぎ / 子）。relay と違い子カードにも出す: 子から子を立てても深さの
  // 上限に掛かるだけで、禁止する理由が無い（plan_derived-session-launch_c3_derive-launch.md 内部 C3）。
  if (isAI) items.push({ action: 'derive', icon: '🌱', label: t('derive_button_title'), run: () => { void openDeriveDialog(s.id); } });
  // relay は子ではない AI セッションから。進行中の relay があっても追加で開ける。
  if (isAI && !s.parent_session_id) items.push({ action: 'relay', icon: '🔁', label: t('relay_start'), run: () => openRelayDialog(s.id) });
  // board は conductor（orchestration_id あり・子ではない）で board がある場合だけ。
  if (s.orchestration_id && !s.parent_session_id && s.board_path) {
    items.push({
      action: 'board', icon: '📋', label: t('card_board_button_tooltip'),
      run: () => {
        const boardDir = dirnameForPath(s.board_path) || s.board_path;
        FilesTabManager.openFilesTabAtFile(s.id, s.orchestration_id, boardDir, boardDir, s.board_path);
      },
    });
  }
  // 作業終了通知のベル（セッションごとの ON/OFF）。localStorage のみで持ち、Hub 再起動時に
  // ws-client.ts の purgeLocalStateForHubRestart() から一括で消す（plan_ux-notify-palette-review_c1_notify.md 内部 C2）。
  if (isAI) {
    const muted = isTurnEndBellOff(s.id);
    items.push({
      action: 'turn-end-bell', icon: muted ? '🔔' : '🔕',
      label: muted ? t('card_menu_bell_unmute') : t('card_menu_bell_mute'),
      run: () => { setTurnEndBellOff(s.id, !muted); renderSessionList(); },
    });
  }
  // 全部承認（セッションごと）。状態は Hub が持ち、approve-all.ts が読み直して描き直す。
  if (isAI) {
    const on = isApproveAllSessionOn(s.id);
    items.push({
      action: 'approve-all', icon: '✅',
      label: on ? t('approve_all_menu_off') : t('approve_all_menu_on'),
      run: () => { void setApproveAll(s.id, !on); },
    });
  }
  // Hub が動いている間に止まったセッション（× のカード）で、続きから開けるカードがある物。
  // カードを押したときと同じ前の画面を開く（multi 表示ではカードを押すとペインへ移るだけなので、
  // その入口としても使う）。
  const stoppedCard = isStoppedLiveState(s.state) ? sessionCardForLive(s.id) : null;
  if (stoppedCard) {
    items.unshift({ action: 'session-card', icon: '↩', label: t('card_menu_resume'), run: () => openSessionCardView(stoppedCard, sessionCardElementFor(s.id)) });
  }
  items.push({ action: 'history-reset', icon: '↺', label: t('session_history_reset_tooltip'), run: () => requestSessionHistoryReset(s.id) });
  return items;
}

function sessionCardElementFor(id: number): HTMLElement | null {
  return document.querySelector<HTMLElement>(`#sessions .card[data-session-id="${Number(id)}"]`);
}

let dismissConfirmOpen = false;

async function confirmRunningDismiss(messageKey: string): Promise<boolean> {
  if (dismissConfirmOpen) return false;
  dismissConfirmOpen = true;
  try {
    return await appConfirm({ action: 'close', message: t(messageKey), kind: 'danger' });
  } finally {
    dismissConfirmOpen = false;
  }
}

function dismissListedSession(id: number): void {
  const s: any = sessions.get(id);
  if (!s) return;
  if (!isStoppedLiveState(s.state)) { dismissSession(id); return; }
  void dismissCardOfStoppedLive(id).finally(() => dismissSession(id));
}

/**
 * 一覧の × で外す。動いているセッションは、確認してから WebSocket の dismiss（AI も止まる）。
 * 止まったセッションは確認しない。Hub が動いている間に止まったセッション（× のカード）は、
 * Hub の手元から外すだけでは開き直したときにカードとして戻ってくるので、先にカードの側も
 * 外す（POST /api/session-cards/dismiss）。どちらも履歴には残る。
 * 終わったあとの自動の片付けは、この関数を通らない。
 */
export async function dismissFromList(id: number, opts?: { confirmed?: boolean }): Promise<void> {
  const s: any = sessions.get(id);
  if (!s) return;
  if (!opts?.confirmed && !isStoppedLiveState(s.state)) {
    const ok = await confirmRunningDismiss('dismiss_running_session_confirm');
    if (!ok) return;
  }
  dismissListedSession(id);
}

/** プロジェクトの ×。実行中が 1 件でもあれば、まとめて 1 回だけ確かめる。 */
export async function dismissGroupFromList(ids: number[]): Promise<void> {
  const running = ids.some((id) => {
    const s: any = sessions.get(id);
    return !!s && !isStoppedLiveState(s.state);
  });
  if (running) {
    const ok = await confirmRunningDismiss('dismiss_running_project_confirm');
    if (!ok) return;
  }
  for (const id of ids) await dismissFromList(id, { confirmed: true });
}

/**
 * 止まった × のカードを押したとき、続きから開けるカードがあれば前の画面を開く（true を返す）。
 * AI はまだ立てない。カードが無い物（子・relay・shell・画面なしの実行）は今までどおり端末を開く。
 */
function openStoppedLiveCard(id: number): boolean {
  const s: any = sessions.get(id);
  if (!s || !isStoppedLiveState(s.state)) return false;
  const card = sessionCardForLive(id);
  if (!card) return false;
  openSessionCardView(card, sessionCardElementFor(id));
  return true;
}

// C9: 整列ロジックは state.js の orderSessions に集約。getOrderedSessions は後方互換の薄い委譲。
export function getOrderedSessions() {
  return orderSessions();
}

export function switchSessionByTab(shift) {
  if (sessions.size <= 1) return;
  const all = getOrderedSessions();
  const currentIdx = all.findIndex(s => s.id === activeSessionId);
  if (currentIdx === -1) return;
  const nextIdx = shift
    ? (currentIdx - 1 + all.length) % all.length
    : (currentIdx + 1) % all.length;
  activateSession(all[nextIdx].id);
  const bar = document.getElementById('action-bar');
  if (bar && bar.classList.contains('visible') && !bar.classList.contains('batch')) {
    setActionBarFocus(0);
  } else {
    set_actionBarFocusIdx(-1);
  }
}

export function jumpToSessionByIndex(n) {
  const all = getOrderedSessions();
  const target = all[n - 1];
  if (!target) return;
  activateSession(target.id);
  requestAnimationFrame(() => {
    const card = document.querySelector(`.card[data-session-id="${target.id}"]`);
    card?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  });
}

document.addEventListener('keydown', (e) => {
  if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const n = parseInt(e.key, 10);
  if (!(n >= 1 && n <= 9)) return;
  const active = document.activeElement;
  const tag = active?.tagName;
  const isOtherInput = (tag === 'INPUT' || tag === 'TEXTAREA') && active.id !== 'input';
  if (isOtherInput) return;
  e.preventDefault();
  jumpToSessionByIndex(n);
});

// C4 (plan_memo-panel.md): メモの追加・完了・削除でセッション一覧のバッジを更新する。
// renderSessionList は関数宣言（hoisted）なので、この時点で参照しても TDZ にならない。
window.addEventListener(MEMOS_CHANGED_EVENT, () => { renderSessionList(); });

// 止まった会話のカードの写しが変わったら（取り直した・× で外した）一覧を描き直す。
// renderSessionList は関数宣言（hoisted）。知らせの名前は何も import しない
// session-cards-model.ts の定数なので、読み込みの瞬間に読んでも TDZ にならない。
document.addEventListener(SESSION_CARDS_CHANGED_EVENT, () => { renderSessionList(); });

// ─── C5: セッションカードクリック — マルチタブ時のフォーカス切替 ──────────
export function onSessionCardActivate(id) {
  // 残してある一覧のカードを押したときは、つながった時点でそのセッションを開く。
  if (isReconnectHeld()) { openSessionWhenReady(id); return; }
  const multiView = document.getElementById('multi-view');
  const isMultiOpen = multiView && !multiView.hidden && multiView.dataset.paneMode !== 'workspace';
  const projectKeyToOpen = projectBoxKeyAfterSessionCardSelection(
    id,
    openProjectKey,
    !!isMultiOpen,
    sessions.values(),
  );
  // 止まった × のカードは、押すと前の画面（［続ける］つき）を開く。multi 表示ではペインに
  // 端末が出ているので、今までどおりフォーカスを移すだけにする（前の画面は ⋯ から開ける）。
  if (!isMultiOpen && openStoppedLiveCard(id)) return;
  if (isMultiOpen) {
    // マルチタブが開いているとき: スロット内セッションへのフォーカス移動
    const mgr = window.multiPaneManager;
    if (mgr) {
      const slotIdx = mgr.slots.findIndex(slot => slot && slot.session && slot.session.id === id);
      if (slotIdx >= 0) {
        mgr.focusSlot(slotIdx);
      }
      // スロット外（表示数超過）のセッションは何もしない
    }
    return;
  }
  // シングルビュー: 既存の動作
  activateSession(id);
  if (projectKeyToOpen) {
    // 利用者が選んだセッションを保持するため、箱の通常復元（restoreProjectViewFor）は通さない。
    openProjectBox(projectKeyToOpen, { preserveActiveSessionId: id });
  }
}

// ─── セッションカードのライブ情報（ctx% / 応答経過 / 長時間バッジ）──────────
// 「応答経過時間」は running 状態に入った時刻をローカル追跡して算出する。
// プロトコルに「ターン開始」専用の時刻が無い（started_at は起動時刻、last_output_at は
// 最終出力時刻）ため。token-statusbar の turnStartAt と同方式。running を抜けたら破棄。
const cardRunningSince = new Map<number, number>();
// しきい値と重大度の判定は longproc.ts が正本（ライブ帯と同じ基準を使うため）。

// running 中の応答経過秒を返す（running でなければ null、追跡もクリアする）。
function cardTurnElapsedSec(id, state) {
  if (state !== 'running') { cardRunningSince.delete(id); return null; }
  let since = cardRunningSince.get(id);
  if (!since) { since = Date.now(); cardRunningSince.set(id, since); }
  return Math.max(0, Math.floor((Date.now() - since) / 1000));
}

function cardWorkflowProgressHtml(s) {
  const workflow = getHubWorkflowEntry(Number(s.id));
  if (!workflow || !isHubWorkflowAuthoritative(workflow) || !workflow.progress.detected ||
      workflow.progress.settled || workflow.progress.total <= 0) return '';
  const done = Math.max(0, Number(workflow.progress.done || 0));
  const total = Math.max(0, Number(workflow.progress.total || 0));
  const aria = ti18n('wf_progress_card_aria', `Workflow progress: ${done}/${total} done`, { done, total });
  return `<span class="card-workflow-progress" role="status" aria-label="${escapeHtml(aria)}" data-tooltip="${escapeHtml(aria)}">⚙ ${done}/${total}</span>`;
}

// カード 2 行目の状態情報を生成する。状態表示は 1 つに絞り、長時間・停滞、
// 終了理由、workflow 進捗の順で優先する。完了サマリーは別の伸縮スロットへ出し、
// 状態情報と補助メタデータが使った残り幅で表示する。
function cardStatusRowHtml(s) {
  const state = s.state || 'standby';
  const sec = cardTurnElapsedSec(s.id, state);
  // 稼働経過秒（⏱ 48s 等）はユーザー要望により非表示。長時間処理の⚠バッジのみ残す。
  // バッジには経過を併記する（5 分と 38 分が同じ見た目だと区別できないため）。
  const lp = longprocStatus(sec, s.transcript_grew_at, Date.now(), hasActiveHubWorkflow(Number(s.id)));
  if (lp.level !== 'none') {
    const stalled = lp.level === 'stalled';
    const label = stalled
      ? ti18n('card_stalled_label', 'Not progressing', {})
      : ti18n('card_longproc_label', 'Long-running', {});
    const lpTip = stalled
      ? ti18n('card_stalled_title', "The agent's own transcript has not grown for a while. The model is likely still emitting one long response. Send ESC in the terminal instead of resending.", {})
      : ti18n('card_longproc_title', 'This response has been running a long time. It may be stuck behind a heavy turn (large context × high effort). Send ESC to interrupt instead of resending.', {});
    const dur = formatLongprocDuration(stalled ? lp.stalledSec : lp.elapsedSec);
    const cls = longprocBadgeClass('card-longproc', lp.level);
    return `<span class="${cls}" data-tooltip="${escapeHtml(lpTip)}">⚠ ${escapeHtml(label)} ${escapeHtml(dur)}</span>`;
  }
  const providerName = providerDisplayName(s.provider);
  const isDeadState = state === 'error' || state === 'disconnected';
  if (isDeadState && s.end_reason) {
    const key = 'end_reason_' + s.end_reason;
    const translated = t(key, { provider: providerName || s.provider || '' });
    if (translated !== key) {
      return `<span class="card-end-reason" data-tooltip="${escapeHtml(translated)}">${escapeHtml(translated)}</span>`;
    }
  }
  return cardWorkflowProgressHtml(s);
}

// 直前ターンの完了サマリー。端末は今見ているセッションの今の画面しか映さないので、
// **見ていないセッション**の完了に気づける経路はここだけになる。
// 稼働中は 2 行目の状態表示のほうが今知りたい情報なので、待機側の状態でだけ出す。
// 2 行目の残り幅に合わせて CSS で省略する。文字数では切らず、全文は tooltip と
// aria-label にも残す。ctx・子トグル・branch は縮むテキスト領域の外に置く。
function cardDoneHtml(s) {
  const state = s.state || 'standby';
  if (state === 'running' || state === 'waiting') return '';
  const done = getDoneSummary(s.id);
  const line = doneSummaryDisplayText(done, 0);
  if (!line) return '';
  const full = doneSummaryLine(done?.text, 0); // tooltip には切らない全文を出す
  return `<span class="card-done card-done-${doneSummaryKindSuffix(done?.kind)}" data-tooltip="${escapeHtml(full)}" aria-label="${escapeHtml(line)}">${escapeHtml(line)}</span>`;
}

function cardCtxHtml(s, compact = false) {
  const ctx = getSessionCtxPct(Number(s.id));
  if (!ctx) return '';
  const pct = Math.max(0, Math.min(100, Number(ctx.pct) || 0));
  const severity = pct >= 90 ? 'crit' : (pct >= 75 ? 'warn' : '');
  const title = ti18n('card_ctx_title', 'Context window usage', { pct });
  return `<span class="card-ctx" data-tooltip="${escapeHtml(title)}" aria-label="${escapeHtml(title)}"><span class="card-ctx-gauge"><span class="card-ctx-fill ${severity}" style="width:${pct}%"></span></span><span class="card-ctx-pct ${severity}">${pct}%</span>${ctx.is1m && !compact ? '<span class="card-ctx-1m">1M</span>' : ''}</span>`;
}

// Informational spans use the delayed compact popover rather than instant tooltips.
function compactInfoHtml(html: string): string {
  return html.replace(/ (?:data-tooltip|title)="[^"]*"/g, '');
}

// The explanations compactInfoHtml removed from a row, so the details popover can still show them.
// Values are already escaped by the helper that built the span, so they go back into HTML as they are.
function compactInfoTooltips(html: string): string[] {
  const tips: string[] = [];
  for (const match of html.matchAll(/ data-tooltip="([^"]*)"/g)) if (match[1]) tips.push(match[1]);
  return tips;
}

// The project nodes exactly as the sidebar draws them (selected tab and color filter applied).
function displayedSidebarProjects() {
  const all = Array.from(sessions.values()) as any[];
  return visibleSessionListTree(buildSidebarTree({ sessions: all, order: sessionOrder, colorFilter: activeSessionColorFilter }), all);
}

// D1: the baseline group is the project node the sidebar draws, collapsed children included —
// the same sessions its header counts. While a color filter (or a tab) narrows the node, only
// the cards still visible are compared with each other. Parent membership stays with the tree.
function compactBaselinesBySession(projects = displayedSidebarProjects()): Map<number, CardBaselines> {
  const result = new Map<number, CardBaselines>();
  for (const project of projects) {
    const ids = flattenSidebarTree([project]);
    const baseline = computeBaselines(ids.map(id => sessions.get(id)).filter(Boolean));
    for (const id of ids) result.set(id, baseline);
  }
  return result;
}

function cardNoteText(note: CardNote): string {
  if (note.kind === 'permission') {
    return t(note.labelKey, { value: note.value ? permissionModeLabel(note.value) : t('card_note_unspecified') });
  }
  if (note.kind === 'branch') return t(note.labelKey, { value: note.value || t('card_branch_no_git') });
  if (note.kind === 'handoff-from' || note.kind === 'handoff-to') return t(note.labelKey, { id: note.value });
  return t(note.labelKey, { value: note.value });
}

function cardNotesHtml(s, baselines: CardBaselines): string {
  const notes = collectCardNotes(s, baselines, successorSessionIDOf(Number(s.id)));
  if (notes.length === 0) return '';
  const board = notes.some(note => note.kind === 'board' || note.kind === 'notice') ? ' board' : '';
  return `<span class="card-note-dot${board}" role="img" aria-label="${escapeHtml(notes.map(cardNoteText).join('; '))}">●</span>`;
}

function compactCardDetailsHtml(id: number): string {
  const s = sessions.get(id);
  if (!s) return '';
  const baseline = compactBaselinesBySession().get(id) || computeBaselines([s]);
  const notes = collectCardNotes(s, baseline, successorSessionIDOf(id));
  const info = getSessionAgentInfo(id);
  const title = sessionDisplayTitle(s) || filterFirstMessage(s.last_message || s.first_message || '');
  const state = stateActivityDecoration(s).label || stateLabel(s.state || 'standby');
  const done = cardDoneHtml(s);
  const status = cardStatusRowHtml(s);
  const memo = cardMemoBadgeHtml(s);
  const ctx = cardCtxHtml(s);
  // The row shows these without their instant tooltips; the details carry the explanations
  // instead (what to do about ⚠, workflow progress, the open-memo count). A tooltip that only
  // repeats the visible text (the end reason) is not listed twice.
  const statusHelp = compactInfoTooltips(status).filter(tip => !compactInfoHtml(status).includes(`>${tip}<`));
  const line = (html: string) => (html ? `<div>${html}</div>` : '');
  return `<div><b>${escapeHtml(info.model || providerDisplayName(s.provider))}</b></div>` +
    `<div>${escapeHtml(title)}</div><div>${escapeHtml(state)}</div>` +
    line(compactInfoHtml(done)) +
    line(compactInfoHtml(status)) + statusHelp.map(tip => line(tip)).join('') +
    compactInfoTooltips(memo).map(tip => line(tip)).join('') +
    line(compactInfoHtml(ctx)) +
    (notes.length ? `<ul>${notes.map(note => `<li>${escapeHtml(cardNoteText(note))}</li>`).join('')}</ul>` : '');
}

// B: only the compact mode uses this one-line markup; the standard row is unchanged.
function compactCardHtml(s, statePill: string, title: string, bell: string, children: string, baselines: CardBaselines): string {
  const info = getSessionAgentInfo(Number(s.id));
  const provider = (s.route === 'ollama' || s.route === 'lm-studio') ? s.route : s.provider;
  const name = [info.model, title].filter(Boolean).join(' ');
  return `<div class="card-compact-row">${compactInfoHtml(statePill)}<b>#${s.id}</b>${providerIconHtml(provider, 14)}` +
    `<span class="card-compact-name">${escapeHtml(name)}</span>` +
    `<span class="card-done-slot">${compactInfoHtml(cardDoneHtml(s))}</span>` +
    `<span class="card-status-slot">${compactInfoHtml(cardStatusRowHtml(s))}</span>${compactInfoHtml(cardMemoBadgeHtml(s))}${bell}${children}` +
    `<span class="card-notes-slot">${cardNotesHtml(s, baselines)}</span>` +
    `<span class="card-ctx-slot">${compactInfoHtml(cardCtxHtml(s, true))}</span></div>`;
}

// C4 (plan_memo-panel.md): そのセッションの cwd に属する未完了メモの件数。
// project_id ではなく cwd で判定する（memo-model.ts の openMemoCountForCwd に
// 集約した理由は同ファイルのコメント参照）。同じプロジェクトの複数セッションは
// 同じ件数になる（完了条件: プロジェクト単位のため）。0 件のときは出さない。
function cardMemoBadgeHtml(s) {
  const cwd = String(s?.cwd || '');
  if (!cwd) return '';
  const count = openMemoCountForCwd(cwd);
  if (count <= 0) return '';
  const label = count > 99 ? '99+' : String(count);
  const tip = ti18n('memo_session_open_count', `${count} open memos for this project`, { count });
  return ` <span class="card-memo-badge" data-tooltip="${escapeHtml(tip)}" aria-label="${escapeHtml(tip)}">${escapeHtml(label)}</span>`;
}

// 1 枚のカードの 2 行目を in-place で更新する（フル再描画を避け、スクロール位置・
// 入力フォーカス・D&D 状態を保つため）。各スロットは常に存在させる。
export function updateCardLiveInfo(id, baselines?: CardBaselines) {
  const root = document.getElementById('sessions');
  if (!root) return;
  const s = sessions.get(id);
  if (!s) return;
  const card = root.querySelector(`.card[data-session-id="${CSS.escape(String(id))}"]`);
  if (!card) return;
  const compact = card.classList.contains('card-compact');
  const infoHtml = compact ? compactInfoHtml : (html: string) => html;
  const statusSlot = card.querySelector('.card-status-slot');
  if (statusSlot) statusSlot.innerHTML = infoHtml(cardStatusRowHtml(s));
  const ctxSlot = card.querySelector('.card-ctx-slot');
  if (ctxSlot) ctxSlot.innerHTML = infoHtml(cardCtxHtml(s, compact));
  const doneSlot = card.querySelector('.card-done-slot');
  if (doneSlot) doneSlot.innerHTML = infoHtml(cardDoneHtml(s));
  if (compact) {
    const notesSlot = card.querySelector('.card-notes-slot');
    const baseline = baselines || compactBaselinesBySession().get(Number(id)) || computeBaselines([s]);
    if (notesSlot) notesSlot.innerHTML = cardNotesHtml(s, baseline);
    refreshSessionCardPopover(card as HTMLElement);
  }
}

// 全カードの 2 行目を更新する（1Hz タイマー等から呼ぶ）。
export function updateAllCardsLiveInfo() {
  const root = document.getElementById('sessions');
  if (!root) return;
  const baselines = root.classList.contains('density-compact') ? compactBaselinesBySession() : null;
  root.querySelectorAll('.card').forEach(card => {
    const id = parseInt((card as HTMLElement).dataset.sessionId || '', 10);
    if (!isNaN(id)) updateCardLiveInfo(id, baselines?.get(id));
  });
}

// One Git-view activation path for sidebar badges and the selected-session header.
export function openSessionGitTab(sid: number): void {
  if (!Number.isFinite(sid)) return;
  const sess = sessions.get(sid);
  if (!sess) return;
  const root = sess.git_root || sess.cwd || '';
  if (!root) return;
  activateSession(sid);
  FilesTabManager.openGitTab(sid, root, sess.branch || '');
}

export let _sessionListClickDelegated = false;
export let _sessionCardPointerDown = null;
let _sessionCardPointerActivatedAt = 0;
let _sessionCardPointerActivatedId = null;

function isSessionCardInteractiveTarget(target) {
  return target?.closest?.('.card-actions, .card-branch, .card-bell-muted, .card-approve-all, .card-compact .card-children-toggle');
}

function sessionCardTapMoveLimit() {
  try {
    return window.matchMedia?.('(pointer: coarse)')?.matches ? 18 : 8;
  } catch (_) {
    return 8;
  }
}

function markSessionCardPointerActivated(id) {
  _sessionCardPointerActivatedId = id;
  _sessionCardPointerActivatedAt = Date.now();
}

function consumeDuplicateSessionCardClick(id) {
  if (_sessionCardPointerActivatedId !== id) return false;
  if (Date.now() - _sessionCardPointerActivatedAt > 700) return false;
  _sessionCardPointerActivatedId = null;
  _sessionCardPointerActivatedAt = 0;
  return true;
}

// ---- 箱を開く / 箱ごとの記憶の復元（C4）----------------------------------
//
// 由来: docs/local/plan_project-box-open-and-session-strip_c4_state-memory.md
//
// 記憶の保存先・検証・復元中の保存抑止は project-view-store.ts と
// project-view-memory.ts が持つ。ここは「利用者がヘッダを押したのと同じ操作」を
// 組み立てるだけ＝内部状態を直接書き換えない（setActiveTab は mgr.teardown() を
// 呼んでおり、迂回すると後始末が飛ぶ）。

// 起動時の復元は 1 回だけ。再接続のたびに走らせると、利用者がその場で選んだ箱を
// 記憶で上書きしてしまう。
let _openProjectRestoreDone = false;
// サーバー値が localStorage へ写る前に読むと、この端末の古い値で復元してしまう。
let _userPrefsMirroredForRestore = false;

document.addEventListener('user-prefs-mirrored', () => {
  _userPrefsMirroredForRestore = true;
  maybeRestoreLastOpenProject();
});

/** その箱に属するセッション ID を orderSessions() の順で返す。帯と同じ並び。 */
function sessionIdsInProject(key: string): number[] {
  const all = Array.from(sessions.values());
  return orderSessions()
    .filter((s: any) => projectKeyForSession(s, all as any) === key)
    .map((s: any) => s.id);
}

/**
 * 箱の記憶を復元する。記憶が無ければ先頭のセッションを開く。
 *
 * **記憶していたセッションが消えていたときだけ保存を上書きする。** それ以外で保存を
 * 呼ぶと、落とした先の値（先頭セッション・既定タブ）が記憶を潰す。
 */
function restoreProjectViewFor(key: string): void {
  const ids = sessionIdsInProject(key);
  const pick = pickRestoreSession(readProjectView(key), ids);
  const sid = pick.sessionId;
  if (sid === null) return;
  runWithProjectViewRestore(() => {
    activateSession(sid);
    // tab が null なら記憶が無い＝今のタブを変えない。既定へ落とすと、multi タブを
    // 開いたまま箱を渡り歩く使い方（C3）が、初めて開く箱で毎回途切れる。
    if (pick.tab && pick.tab !== 'terminal' && pick.tab !== 'chat') setActiveTab(sid, pick.tab);
  });
  // 記憶が無かったときに保存する「今のタブ」は、帯が持っている現在のタブ名から取る
  // （setActiveTab の全分岐がここを更新している＝画面に出ているタブと必ず一致する）。
  if (pick.fallback) saveProjectView(key, sid, pick.tab || currentSessionStripTab());
  // 復元では帯の出入りとタブの切り替えが重なるので、実寸の送信は最後に 1 回だけ。
  // syncPtySizeToViewportAfterLayout は前の予約を解除してから張り直す＝二重に動かない。
  syncPtySizeToViewportAfterLayout(sid, true, 400, 'project-view-restore');
}

/**
 * 箱を開く。ヘッダのクリックと起動時の復元が共有する唯一の入口。
 *
 * fromRestore=true のときは「最後に開いていた箱」を保存し直さない（読んだ値をそのまま
 * 書き戻すだけの PUT を起動のたびに出さない）。
 */
export function openProjectBox(
  key: string,
  opts: { fromRestore?: boolean; preserveActiveSessionId?: number } = {},
): void {
  if (!key) return;
  set_openProjectKey(key);
  // multi タブを開いたまま別の箱へ移ったとき、範囲が「この箱だけ」ならペインも
  // 追従させる（そうしないと前の箱のセッションが並んだまま残る）。
  // multi-pane.js は window 経由で触る＝import の循環を作らない。
  const mgr = (window as any).multiPaneManager;
  if (mgr && typeof mgr.onOpenProjectChanged === 'function') mgr.onOpenProjectChanged();
  // 印（--open）を出すのに全再構築が要る。renderSessionList は差分更新しない。
  // 折りたたみ（collapsedGroups）はここで触らない＝畳んだままでも箱は開く。
  renderSessionList();
  const preserveID = opts.preserveActiveSessionId;
  const preserved = preserveID === undefined ? null : sessions.get(preserveID);
  const canPreserve = preserved
    && activeSessionId === preserveID
    && projectKeyForSession(preserved, sessions.values()) === key;
  if (canPreserve) {
    // 明示選択したセッションをこの箱の記憶にし、クリックしたセッションのまま開く。
    saveProjectView(key, preserveID, currentSessionStripTab());
  } else {
    restoreProjectViewFor(key);
  }
  if (!opts.fromRestore) saveOpenProjectKey(key);
}

/**
 * 起動時に「最後に開いていた箱」を開き直す。1 回だけ。
 *
 * **切断中には走らせない。** ws-client.ts:222 は接続が切れると sessions.clear() して
 * 一覧を描き直す。この瞬間を「箱が消えた」と読んで何かを保存すると、切断のたびに
 * 記憶が消える。ここは読むだけだが、0 件のときは判断材料が無いので何もしない。
 *
 * どの箱も開いていない状態は壊れた状態ではない（保存値が無い・箱が消えた、も同じ）。
 */
export function maybeRestoreLastOpenProject(): void {
  if (_openProjectRestoreDone) return;
  if (!_userPrefsMirroredForRestore) return;
  if (sessions.size === 0) return;
  // openProjectBox が renderSessionList を呼び返すので、先に立てて再入を止める。
  _openProjectRestoreDone = true;
  const key = readOpenProjectKey();
  if (!key) return;
  if (sessionIdsInProject(key).length === 0) return;
  preserveSessionListSelection(() => openProjectBox(key, { fromRestore: true }));
}

/**
 * 箱の見出しからコピーするフォルダのフルパス。git の箱はキー自体が本体リポジトリの
 * フルパス（project_id）。git 管理外の箱はキーがフォルダ名だけなので、そのフォルダ名を持つ
 * セッションの cwd を使う。どちらでもない（プロジェクトなし等）なら空。
 */
function projectGroupFullPath(key: string, groupSessions: any[]): string {
  if (key === NO_PROJECT_KEY) return '';
  if (groupSessions.some(s => String(s.project_id || '').trim() === key)) return key;
  const owner = groupSessions.find(s => !String(s.project_id || '').trim() && deriveProjectKeyFromCwd(s.cwd) === key);
  return owner ? String(owner.cwd) : '';
}

export function renderSessionList() {
  hideSessionCardPopover();
  // つなぎ直しの間は sessions が一時的に空になる。空の一覧と「セッションがない」案内へ
  // 置き換えず、直前の一覧を残す（ws-client.ts の beginReconnectHold）。
  if (isReconnectHeld()) return;
  initializeSessionListTabs({ sessions: () => Array.from(sessions.values()), render: renderSessionList,
    cardMenu: openCardCtxMenu, resetDrag: () => { set_dragSrcId(null); set_dragSrcGroupKey(null); }, pending: id => isApprovalPending(id) || pendingSpawnConfirmationCount(id) > 0,
    // On a phone the tabs live in the drawer for browsing; opening a session there would close it.
    activate: id => { if (!isMobileViewport()) onSessionCardActivate(id); },
    activeId: () => activeSessionId,
    order: () => flattenSidebarTree(buildSidebarTree({ sessions: Array.from(sessions.values()) as any[], order: sessionOrder,
      groupOrder, projectFavorites, colorFilter: activeSessionColorFilter })) });
  renderSessionListTabs();
  const root = document.getElementById('sessions');
  const compact = root.classList.contains('density-compact');
  const scrollEl = document.getElementById('sessions');
  // innerHTML クリアで scrollTop が 0 に戻るのを防ぐ。経過時間更新の 1Hz 再描画や
  // session_update 受信のたびにユーザのスクロール位置がトップへ吹き飛ぶのを避ける。
  const prevScrollTop = sessionListScrollBeforeRender(scrollEl);
  if (!_sessionListClickDelegated) {
    _sessionListClickDelegated = true;
    root.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      const card = e.target.closest('.card');
      if (!card || isSessionCardInteractiveTarget(e.target)) {
        _sessionCardPointerDown = null;
        return;
      }
      _sessionCardPointerDown = {
        id: parseInt(card.dataset.sessionId, 10),
        x: e.clientX,
        y: e.clientY,
      };
    });
    root.addEventListener('pointerup', (e) => {
      const down = _sessionCardPointerDown;
      _sessionCardPointerDown = null;
      if (!down || isNaN(down.id)) return;
      const card = e.target.closest('.card');
      if (!card || isSessionCardInteractiveTarget(e.target)) return;
      const id = parseInt(card.dataset.sessionId, 10);
      if (id !== down.id) return;
      const moved = Math.hypot(e.clientX - down.x, e.clientY - down.y);
      if (moved <= sessionCardTapMoveLimit()) {
        markSessionCardPointerActivated(id);
        onSessionCardActivate(id);
      }
    });
    root.addEventListener('pointercancel', () => {
      _sessionCardPointerDown = null;
    });
    root.addEventListener('click', (e) => {
      const card = e.target.closest('.card');
      if (!card || e.target.closest('.card-actions')) return;
      // branch バッジクリックは git タブ open（stopPropagation 役）
      const branchEl = e.target.closest('.card-branch');
      if (branchEl) {
        e.stopPropagation();
        if (branchEl.getAttribute('data-disabled') === 'true') return;
        const sid = parseInt(branchEl.dataset.sid, 10);
        openSessionGitTab(sid);
        return;
      }
      const id = parseInt(card.dataset.sessionId, 10);
      if (!isNaN(id) && !consumeDuplicateSessionCardClick(id)) onSessionCardActivate(id);
    });
    // branch バッジのキーボード操作 (Enter / Space)
    root.addEventListener('keydown', (e) => {
      const card = e.target.closest && e.target.closest('.card');
      if (card && !isSessionCardInteractiveTarget(e.target) && (e.key === 'Enter' || e.key === ' ' || e.key === 'Spacebar')) {
        e.preventDefault();
        const id = parseInt(card.dataset.sessionId, 10);
        if (!isNaN(id)) onSessionCardActivate(id);
        return;
      }
      const branchEl = e.target.closest && e.target.closest('.card-branch');
      if (!branchEl) return;
      if (e.key !== 'Enter' && e.key !== ' ' && e.key !== 'Spacebar') return;
      e.preventDefault();
      e.stopPropagation();
      if (branchEl.getAttribute('data-disabled') === 'true') return;
      const sid = parseInt(branchEl.dataset.sid, 10);
      openSessionGitTab(sid);
    });
    // カード右クリック context menu
    root.addEventListener('contextmenu', (e) => {
      const card = e.target.closest('.card');
      if (!card) return;
      const id = parseInt(card.dataset.sessionId, 10);
      if (isNaN(id)) return;
      e.preventDefault();
      openCardCtxMenu(e.clientX, e.clientY, id, card as HTMLElement);
    });
  }
  root.innerHTML = '';
  renderZeroSessionEmptyState(sessions.values());
  if (sessions.size === 0) {
    const p = document.createElement('div');
    p.className = 'no-sessions';
    p.textContent = t('no_sessions');
    root.appendChild(p);
    sessionListScrollAfterRender(scrollEl, prevScrollTop);
    return;
  }

  appendSessionColorFilters(root);

  // 配置の正本は sidebar-tree.ts の buildSidebarTree。器（プロジェクト）は Hub が配る
  // project_id から決まり、親子は parent_session_id から決まる。ここで状態（承認待ち等）や
  // provider による並べ替えを足してはいけない。足すと sessionOrder が毎レンダー上書きされ、
  // D&D の結果が画面へ反映されなくなる。規則は sidebar-tree-fixtures.ts が固定している。
  const fullTree = buildSidebarTree({
    sessions: Array.from(sessions.values()) as any[],
    order: sessionOrder,
    groupOrder,
    projectFavorites,
    colorFilter: activeSessionColorFilter,
  });

  // 未登録のプロジェクトキーを groupOrder に追記し、以降のレンダーで並び順を固定する。
  // ここで append しないと、両プロジェクトとも未登録の状態で比較関数が 0 を返し、
  // あるプロジェクトの先頭セッションを ✕ で削除した瞬間に他プロジェクトのグループが
  // 上下にジャンプする（削除で並び順が変わって見える）。
  let _groupOrderChanged = false;
  for (const project of fullTree) {
    if (!groupOrder.includes(project.key)) {
      groupOrder.push(project.key);
      _groupOrderChanged = true;
    }
  }
  if (_groupOrderChanged) saveGroupOrder();

  const tree = visibleSessionListTree(fullTree, Array.from(sessions.values()));
  const compactBaselines = compact ? compactBaselinesBySession(tree) : new Map<number, CardBaselines>();
  if (!tree.length) {
    const empty = document.createElement('div'); empty.className = 'no-sessions';
    empty.textContent = t('session_list_tab_empty'); root.append(empty);
  }
  tree.forEach(project => {
    const key = project.key;
    // 状態チップ・⊞・✕ は畳んでいる子も含めた全件を対象にする。
    const groupSessions = flattenSidebarTree([project])
      .map(id => sessions.get(id))
      .filter(Boolean) as any[];
    const projectDisplayName = key === NO_PROJECT_KEY ? t('no_project') : (project.label || key);
    const isCollapsed = collapsedGroups.has(key);
    // 箱を開く操作の対象になるのは、セッションを 1 件以上持つ箱だけ
    // （plan_project-box-open-and-session-strip_c1_box-open.md の決定 A2）。
    // NO_PROJECT_KEY も特別扱いしない（決定 A3）。
    const isEmptyGroup = groupSessions.length === 0;
    const isOpenGroup = openProjectKey === key;
    const groupEl = document.createElement('div');
    groupEl.className = 'project-group' + (project.favorite ? ' project-group--pinned' : '');

    const header = document.createElement('div');
    header.className = 'project-group-header'
      + (isCollapsed ? ' project-group-header--collapsed' : '')
      + (isOpenGroup ? ' project-group-header--open' : '')
      + (isEmptyGroup ? ' project-group-header--empty' : '');
    header.dataset.project = key;

    // 折りたたみの開閉はこの矢印だけが持つ。ヘッダ本体のクリックは「箱を開く」へ割り当てた
    // ので、矢印側は必ず stopPropagation する。span のままだとキーボードで開閉できないため、
    // card-children-toggle と同じ role / tabindex / Enter・Space を付ける。
    const chevron = document.createElement('span');
    chevron.className = 'project-group-chevron';
    chevron.textContent = '▼';
    chevron.setAttribute('role', 'button');
    chevron.tabIndex = 0;
    const chevronTip = isCollapsed
      ? ti18n('project_group_expand', 'Show session list')
      : ti18n('project_group_collapse', 'Collapse session list');
    chevron.dataset.tooltip = chevronTip;
    chevron.setAttribute('aria-label', chevronTip);
    chevron.setAttribute('aria-expanded', isCollapsed ? 'false' : 'true');
    const toggleGroupCollapsed = (e: Event) => {
      e.stopPropagation();
      e.preventDefault();
      if (collapsedGroups.has(key)) {
        collapsedGroups.delete(key);
      } else {
        collapsedGroups.add(key);
      }
      saveCollapsedNodes();
      renderSessionList();
    };
    chevron.addEventListener('click', toggleGroupCollapsed);
    chevron.addEventListener('keydown', (e: KeyboardEvent) => {
      if (e.key === 'Enter' || e.key === ' ' || e.key === 'Spacebar') toggleGroupCollapsed(e);
    });
    // 見出しは「▼ と名前」と「状態チップと ⊞ ☆ ✕」を 1 行に収める。
    // 名前は残りの幅まで表示し、収まらない部分だけ省略する。全文はマウスを載せると出る
    // 吹き出しで読め、そこからフォルダのフルパスをコピーできる。
    const titleEl = document.createElement('span');
    titleEl.className = 'project-group-title';
    titleEl.appendChild(chevron);

    const nameSpan = document.createElement('span');
    nameSpan.className = 'project-group-name';
    nameSpan.textContent = projectDisplayName;
    const projectPath = projectGroupFullPath(key, groupSessions);
    if (projectPath) attachProjectPathPopover(nameSpan, projectDisplayName, projectPath);
    else nameSpan.title = projectDisplayName;
    titleEl.appendChild(nameSpan);
    header.appendChild(titleEl);

    const metaEl = document.createElement('span');
    metaEl.className = 'project-group-meta';

    // Files 導線はステータスバーの 📁project セグメントへ移設（plan_statusbar-files-open.md C1）。
    // ここ（プロジェクトグループ header）の「📁 Files」ボタンは廃止した。
    // C3: "Open running sessions in grid" ボタンは projActions（☆ の左隣）へ配置する。
    let gridBtn: HTMLButtonElement | null = null;
    if (key !== NO_PROJECT_KEY) {
      const runningSessionsInGroup = groupSessions.filter(s => s.state === 'running' || s.state === 'waiting' || (s.state || 'standby') === 'standby');
      if (runningSessionsInGroup.length > 0) {
        gridBtn = document.createElement('button');
      gridBtn.className = 'ui-button ui-button--quiet ui-button--compact ui-button--icon project-group-grid-btn';
        gridBtn.textContent = '⊞';
        gridBtn.title = t('ctx_open_project_in_grid');
        gridBtn.setAttribute('aria-label', t('ctx_open_project_in_grid'));
        gridBtn.addEventListener('click', (e) => {
          e.stopPropagation();
          openDetachedGridForSessions(runningSessionsInGroup.map(s => s.id));
        });
      }
    }

    const runningCount  = groupSessions.filter(s => s.state === 'running').length;
    const waitingCount  = groupSessions.filter(s => s.state === 'waiting').length;
    const standbyCount  = groupSessions.filter(s => (s.state || 'standby') === 'standby').length;
    const chipsEl = document.createElement('span');
    chipsEl.className = 'group-status-chips';
    chipsEl.innerHTML =
      `<span class="status-chip status-chip--running">${runningCount}</span>` +
      `<span class="status-chip status-chip--waiting${waitingCount > 0 ? ' status-chip--attention' : ''}">${waitingCount}</span>` +
      `<span class="status-chip status-chip--standby">${standbyCount}</span>`;
    metaEl.appendChild(chipsEl);

    // プロジェクト ☆/✕ ボタン
    const projActions = document.createElement('div');
    projActions.className = 'project-group-actions';

    // ☆ の左隣にグリッド起動ボタンを置く
    if (gridBtn) projActions.appendChild(gridBtn);

    const projStarBtn = document.createElement('button');
    {
      const isProjFav = projectFavorites.includes(key);
      projStarBtn.className = 'star-btn' + (isProjFav ? ' starred' : '');
      projStarBtn.textContent = isProjFav ? '★' : '☆';
      projStarBtn.title = isProjFav ? t('project_favorite_remove') : t('project_favorite_add');
      projStarBtn.onclick = (e) => {
        e.stopPropagation();
        const idx = projectFavorites.indexOf(key);
        if (idx !== -1) { projectFavorites.splice(idx, 1); } else { projectFavorites.push(key); }
        saveProjectFavorites();
        renderSessionList();
      };
      projActions.appendChild(projStarBtn);

      const projXBtn = document.createElement('button');
      projXBtn.className = 'ui-button ui-button--quiet ui-button--compact ui-button--icon dismiss-btn';
      projXBtn.textContent = t('remove');
      // C5 (plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md): グループ内に
      // 子起動の確認待ちを抱えたセッションが 1 件でもあれば、グループ ✕ ごと無効化する。
      // requestSessionDismiss 側の先回りガードもあるが、押せる見た目のまま弾かれるのは
      // 分かりにくいので、ボタン自体を disabled にしておく。
      const groupHasPendingSpawnConfirm = groupSessions.some(s => pendingSpawnConfirmationCount(s.id) > 0);
      projXBtn.title = groupHasPendingSpawnConfirm ? t('dismiss_disabled_pending_spawn_tooltip') : t('project_dismiss');
      projXBtn.disabled = groupHasPendingSpawnConfirm;
      projXBtn.onclick = (e) => {
        e.stopPropagation();
        void dismissGroupFromList(groupSessions.map(s => s.id));
      };
      projActions.appendChild(projXBtn);
    }

    metaEl.appendChild(projActions);
    header.appendChild(metaEl);

    // ヘッダのクリックは「この箱を開く」。折りたたみの開閉は上の矢印が持つ
    // （plan_project-box-open-and-session-strip_c1_box-open.md の決定 B1）。
    // dragSrcGroupKey の早期 return はドラッグ中の誤発火を防いでいるのでそのまま残す。
    // ⊞ ☆ ✕ は既に stopPropagation 済みなのでここへは伝播しない。
    header.addEventListener('click', () => {
      if (dragSrcGroupKey) return;
      // セッション 0 件の箱は開かない（開いても中身が無い）。
      if (isEmptyGroup) return;
      openProjectBox(key);
    });

    // グループD&D
    header.draggable = true;
    header.addEventListener('dragstart', (e) => {
      set_dragSrcGroupKey(key);
      set_dragSrcId(null);
      groupEl.classList.add('dragging');
      e.dataTransfer.effectAllowed = 'move';
      e.stopPropagation();
    });
    header.addEventListener('dragend', () => {
      set_dragSrcGroupKey(null);
      if (dragOverGroupEl) { dragOverGroupEl.classList.remove('drag-over'); set_dragOverGroupEl(null); }
      root.querySelectorAll('.project-group').forEach(el => el.classList.remove('dragging'));
    });
    groupEl.addEventListener('dragover', (e) => {
      if (!dragSrcGroupKey || dragSrcGroupKey === key) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = 'move';
      if (dragOverGroupEl !== groupEl) {
        if (dragOverGroupEl) dragOverGroupEl.classList.remove('drag-over');
        set_dragOverGroupEl(groupEl);
        groupEl.classList.add('drag-over');
      }
    });
    groupEl.addEventListener('dragleave', (e) => {
      if (!groupEl.contains(e.relatedTarget)) groupEl.classList.remove('drag-over');
    });
    groupEl.addEventListener('drop', (e) => {
      e.preventDefault();
      groupEl.classList.remove('drag-over');
      if (!dragSrcGroupKey || dragSrcGroupKey === key) return;
      const srcKey = dragSrcGroupKey;
      set_dragSrcGroupKey(null);
      const treeKeys = tree.map(node => node.key);
      if (!groupOrder.length) set_groupOrder([...treeKeys]);
      treeKeys.forEach(k => { if (!groupOrder.includes(k)) groupOrder.push(k); });
      const srcIdx = groupOrder.indexOf(srcKey);
      const dstIdx = groupOrder.indexOf(key);
      if (srcIdx !== -1) groupOrder.splice(srcIdx, 1);
      groupOrder.splice(dstIdx, 0, srcKey);
      saveGroupOrder();
      renderSessionList();
    });

    groupEl.appendChild(header);

    const body = document.createElement('div');
    body.className = 'project-group-body' + (isCollapsed ? ' hidden' : '');

    // 親の直下に子を並べる。畳んでいる親の子は entries に入れない（数だけ親に出す）。
    const entries: Array<{ s: any; depth: number; childCount: number }> = [];
    for (const top of project.children) {
      const topSession: any = sessions.get(top.id);
      if (!topSession) continue;
      entries.push({ s: topSession, depth: 0, childCount: top.children.length });
      if (collapsedGroups.has('session:' + top.id)) continue;
      for (const child of top.children) {
        const childSession: any = sessions.get(child.id);
        if (childSession) entries.push({ s: childSession, depth: 1, childCount: 0 });
      }
    }

    entries.forEach(entry => {
      const s = entry.s;
      const childCollapsed = collapsedGroups.has('session:' + s.id);
      const c = document.createElement('div');
      const state = s.state || 'standby';
      const activity = stateActivityDecoration(s);
      const stateClasses = sessionCardStateClasses(state, activity.className).map(name => ' ' + name).join('');
      const orchClass = entry.depth > 0 ? ' orchestration-child' : (entry.childCount > 0 || s.orchestration_id ? ' orchestration-parent' : '');
      const colorClass = s.color ? ` card-color-${safeClassToken(s.color)}` : '';
      c.className = 'card' + stateClasses + orchClass + colorClass + (s.id === activeSessionId ? ' active' : '');
      if (compact) c.classList.add('card-compact');
      c.tabIndex = isCollapsed ? -1 : 0;
      c.setAttribute('role', 'button');
      const label = stateLabel(state);
      const filteredMsg = filterFirstMessage(s.last_message || s.first_message || '');
      const title = sessionDisplayTitle(s);
      const displayTitle = title || filteredMsg;
      const titleTooltipParts = [title, filteredMsg].filter((value, index, values) => value && values.indexOf(value) === index);
      if (!compact && titleTooltipParts.length > 0) c.dataset.tooltip = titleTooltipParts.join('\n');
      const taskTitleHtml = displayTitle ? `<span class="card-label">${escapeHtml(displayTitle)}</span>` : '<span class="card-label" aria-hidden="true"></span>';
      const noteHtml = s.note ? `<span class="card-note" data-tooltip="${escapeHtml(s.note)}">${escapeHtml(s.note)}</span>` : '';
      const roleLabel = s.role ? String(s.role) : (s.orchestration_id ? 'conductor' : '');
      const roleHtml = roleLabel
        ? `<span class="card-role-chip ${s.parent_session_id ? 'child' : 'parent'}" data-tooltip="${escapeHtml(s.parent_session_id ? `Parent #${s.parent_session_id}` : 'Orchestration conductor')}">${escapeHtml(roleLabel)}</span>`
        : '';
      const branchRoleHtml = s.worktree_branch
        ? `<span class="card-worktree-chip" data-tooltip="${escapeHtml(s.worktree_branch)}">${escapeHtml(s.worktree_branch)}</span>`
        : '';
      // 子を持つ親にだけ出す折りたたみトグル。畳んでいる間も件数は見える。
      const childToggleTip = childCollapsed
        ? ti18n('card_children_expand', '子セッションを表示')
        : ti18n('card_children_collapse', '子セッションを畳む');
      const childToggleHtml = entry.childCount > 0
        ? `<span class="card-children-toggle" role="button" tabindex="0" data-tooltip="${escapeHtml(childToggleTip)}" aria-label="${escapeHtml(childToggleTip)}">${childCollapsed ? '▶' : '▼'} ${entry.childCount}</span>`
        : '';
      const boardPendingHtml = s.board_notify_pending
        ? `<span class="card-role-chip parent" data-tooltip="${escapeHtml(t('card_board_update_pending_tooltip'))}">${escapeHtml(t('card_board_update_pending'))}</span>`
        : '';
      const lastNoticeBadgeKey = s.last_notice_reason === 'child_start_input_failed'
        ? 'card_notice_error_badge'
        : 'card_notice_held_badge';
      const lastNoticeHtml = s.last_notice
        ? `<span class="card-role-chip parent" data-tooltip="${escapeHtml(String(s.last_notice))}">${escapeHtml(t(lastNoticeBadgeKey))}</span>`
        : '';
      // 非対話（headless）で動いているセッション。値は wrapper の申告が正本で、
      // 対話セッションは空を送るので、このチップが出るのは headless のときだけ。
      // 端末へ打ち込めないことが見た目で分かるようにするための 1 枚
      // （子 plan: docs/local/plan_child_execution_modes_headless.md 内部 C6）。
      const headlessHtml = s.execution_mode === 'headless'
        ? `<span class="card-headless-chip" data-tooltip="${escapeHtml(ti18n('card_headless_tooltip', 'Headless: the provider runs non-interactively, so this terminal is read-only'))}">${escapeHtml(ti18n('card_headless', 'Headless'))}</span>`
        : '';
      // 起動時の権限モードはカードには出さない（セッション名と幅を取り合うため）。
      // 上部のセッション情報チップ（settings.ts の renderSessionInfoChip）へ移した
      // （plan_permission-mode-to-session-header.md）。
      // 引き継ぎのリンク。**画面上の親子は作らない**（後継は対等な新しい親）ので、
      // 表示だけの一方向リンクを両側のカードへ出す
      // （子 plan: docs/local/plan_derived-session-launch_c3_derive-launch.md 内部 C4）。
      // 前任が終了済みで session 表に居ないときは ↪ 一覧を開く。
      const handoffFromID = Number(s.handoff_from || 0);
      const handoffToID = successorSessionIDOf(s.id);
      const handoffFromHtml = handoffFromID
        ? `<span class="card-handoff-chip" role="button" tabindex="0" data-handoff-open="${handoffFromID}" data-tooltip="${escapeHtml(ti18n('card_handoff_from_tooltip', `Continues #${handoffFromID}`, { id: handoffFromID }))}">↪ #${handoffFromID}</span>`
        : '';
      const handoffToHtml = handoffToID
        ? `<span class="card-handoff-chip" role="button" tabindex="0" data-handoff-open="${handoffToID}" data-tooltip="${escapeHtml(ti18n('card_handoff_to_tooltip', `Handed off to #${handoffToID}`, { id: handoffToID }))}">${escapeHtml(ti18n('card_handoff_to', `Successor #${handoffToID}`, { id: handoffToID }))}</span>`
        : '';
      c.dataset.sessionId = s.id;
      const branchStr = s.branch || '';
      const branchTip = branchStr
        ? ti18n('card_branch_tooltip', `Open Git view (${branchStr})`, { branch: branchStr })
        : ti18n('card_branch_disabled_tooltip', 'No git repository');
      const branchDisabledAttr = branchStr ? '' : ' data-disabled="true"';
      // 空 branch でも常に span を表示（git 外であることが分かるよう "(no git)" を表示）
      const branchLabel = branchStr || ti18n('card_branch_no_git', '(no git)');
      const branchBadge = ` <span class="card-branch" role="button" tabindex="0" data-sid="${s.id}"${branchDisabledAttr} data-tooltip="${escapeHtml(branchTip)}" aria-label="${escapeHtml(branchTip)}">${escapeHtml(branchLabel)}</span>`;
      // 2 行目の文字情報を伸縮する領域へまとめ、ctx・子トグル・右端 branch の幅を守る。
      // サマリーの器は常設し、追加・消去でもカードの行数を変えない。
      const metaExtra = `${noteHtml}${roleHtml}${headlessHtml}${branchRoleHtml}${boardPendingHtml}${lastNoticeHtml}${handoffFromHtml}${handoffToHtml}`;
      // 作業終了のベルは既定が ON なので、OFF のときだけ 🔕 を出す（押すと ON に戻る）。
      // 切り替えの入口は ⋯ メニューにもある。
      const bellMutedTip = t('turn_end_bell_off_tooltip');
      const bellMutedHtml = (isAIOrCustomProvider(String(s.provider || '')) && isTurnEndBellOff(s.id)
        ? `<span class="card-bell-muted" role="button" tabindex="0" data-tooltip="${escapeHtml(bellMutedTip)}" aria-label="${escapeHtml(bellMutedTip)}">🔕</span>`
        : '') + approveAllBadgeHtml(s);
      const metaRow = `<div class="card-meta-row"><span class="card-meta-content"><span class="card-status-slot">${cardStatusRowHtml(s)}</span><span class="card-done-slot">${cardDoneHtml(s)}</span><span class="card-meta-extra">${metaExtra}</span></span><span class="card-ctx-slot">${cardCtxHtml(s)}</span>${bellMutedHtml}${childToggleHtml}${branchBadge}</div>`;
      // 状態は記号だけを表示し、名前は tooltip / aria-label へ残す。#N より前に置く
      // （#N の桁数はカードごとに違うため、後ろに置くとアイコンの横位置がカードごとにズレる。
      // 先頭に固定すると全カードで同じX座標に揃い、縦に並ぶ実行中セッションを一直線で拾える）。
      const stateDescription = activity.label || label;
      const statePillHtml = `<span class="card-state-pill ${safeClassToken(state)} ${activity.className}" title="${escapeHtml(stateDescription)}" data-tooltip="${escapeHtml(stateDescription)}" aria-label="${escapeHtml(stateDescription)}"><span class="card-pdot"></span><span class="card-state-icon" aria-hidden="true">${stateIconSvgHtml(activity.iconKind)}</span><span class="card-state-text">${escapeHtml(label)}</span></span>`;
      if (compact) {
        c.innerHTML = compactCardHtml(s, statePillHtml, displayTitle, bellMutedHtml, childToggleHtml,
          compactBaselines.get(Number(s.id)) || computeBaselines([s]));
        attachSessionCardPopover(c, () => compactCardDetailsHtml(Number(s.id)));
      } else {
      c.innerHTML =
		`<div class="card-title-row">${statePillHtml} <b>#${s.id}</b> ${cardProviderModelHtml(s)}${taskTitleHtml}${cardMemoBadgeHtml(s)}</div>` +
	        metaRow;
      }
      // 画面なしの実行は、ターン・道具・経過・費用・最後の発言をカードの下段に出す。
      // コンパクト表示でも出す（画面なしの実行は端末を持たず、進みを読む場所がここと開いた画面だけのため）。
      if (isHeadlessSession(s)) c.appendChild(createHeadlessProgressElement(s.id));

      const childToggleEl = c.querySelector('.card-children-toggle') as HTMLElement | null;
      if (childToggleEl) {
        const toggleChildren = (e: Event) => {
          e.stopPropagation();
          const nodeKey = 'session:' + s.id;
          if (collapsedGroups.has(nodeKey)) collapsedGroups.delete(nodeKey);
          else collapsedGroups.add(nodeKey);
          saveCollapsedNodes();
          renderSessionList();
        };
        childToggleEl.addEventListener('click', toggleChildren);
        childToggleEl.addEventListener('keydown', (e: any) => {
          if (e.key === 'Enter' || e.key === ' ') toggleChildren(e);
        });
      }

      const approveAllEl = c.querySelector('.card-approve-all[role="button"]') as HTMLElement | null;
      if (approveAllEl) {
        const turnOff = (e: Event) => {
          e.stopPropagation();
          void setApproveAll(s.id, false);
        };
        approveAllEl.addEventListener('click', turnOff);
        approveAllEl.addEventListener('keydown', (e: any) => {
          if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); turnOff(e); }
        });
      }
      const bellMutedEl = c.querySelector('.card-bell-muted') as HTMLElement | null;
      if (bellMutedEl) {
        const unmute = (e: Event) => {
          e.stopPropagation();
          setTurnEndBellOff(s.id, false);
          renderSessionList();
        };
        bellMutedEl.addEventListener('click', unmute);
        bellMutedEl.addEventListener('keydown', (e: any) => {
          if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); unmute(e); }
        });
      }

      c.querySelectorAll('[data-handoff-open]').forEach((chip) => {
        const targetID = Number((chip as HTMLElement).dataset.handoffOpen || 0);
        const openTarget = (e: Event) => {
          e.stopPropagation();
          if (!targetID) return;
          // 生きていればそのセッションへ切り替える。終了済み（session 表に無い）なら
          // ↪ 一覧を開く — 看板ディレクトリは Hub 再起動後も残るので、そこからなら
          // 前任の記録に辿り着ける。
          if (sessions.has(targetID)) activateSession(targetID);
          else void openHandoffListDialog();
        };
        chip.addEventListener('click', openTarget);
        chip.addEventListener('keydown', (e: any) => {
          if (e.key === 'Enter' || e.key === ' ') openTarget(e);
        });
      });

      const actions = document.createElement('div');
      actions.className = 'card-actions';
      c.appendChild(actions);

      // カードに置くボタンは ⋯（メニュー）と × だけにする。以前は ⇧ ↺ 📋 🔁 🌱 🔔 も
      // 並べていたが、右上からタイトル行の上へ重なって状態・#N・タイトルを隠していた。
      // それらの操作は cardSessionActions() に集め、⋯ と右クリックのメニューから開く。
      // 先頭へ動かすのは D&D で足りるので、メニューにも載せない。
      const metaBtn = document.createElement('button');
      metaBtn.className = 'ui-button ui-button--quiet ui-button--compact ui-button--icon session-meta-btn';
      metaBtn.textContent = '⋯';
      metaBtn.title = ti18n('session_edit_meta', 'Edit session details');
      metaBtn.setAttribute('aria-label', metaBtn.title);
      metaBtn.onclick = (e) => {
        e.stopPropagation();
        const rect = metaBtn.getBoundingClientRect();
        openCardCtxMenu(rect.left, rect.bottom, s.id);
      };
      actions.appendChild(metaBtn);

      const xBtn = document.createElement('button');
      xBtn.className = 'ui-button ui-button--quiet ui-button--compact ui-button--icon dismiss-btn';
      xBtn.textContent = t('remove');
      // C5 (plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md): 子起動の
      // 確認待ちを抱えている親は × を無効化する。requestSessionDismiss 側にも同じガードが
      // あるが、押せる見た目のまま弾かれるのは分かりにくいのでボタン自体を disabled にする。
      const hasPendingSpawnConfirm = pendingSpawnConfirmationCount(s.id) > 0;
      xBtn.title = hasPendingSpawnConfirm ? t('dismiss_disabled_pending_spawn_tooltip') : t('dismiss_session');
      xBtn.disabled = hasPendingSpawnConfirm;
      xBtn.onclick = (e) => { e.stopPropagation(); void dismissFromList(s.id); };
      actions.appendChild(xBtn);

      // D&Dドラッグ順序変更
      c.draggable = true;
      c.setAttribute('aria-keyshortcuts', 'Shift+Enter');
      c.addEventListener('keydown', (e) => {
        if (e.target !== c || e.key !== 'Enter' || !e.shiftKey) return;
        e.preventDefault();
        e.stopPropagation();
        window.dispatchEvent(new CustomEvent('pane-placement-request', {
          detail: { kind: 'session', sessionId: s.id },
        }));
      });
      c.addEventListener('dragstart', (e) => {
        set_dragSrcId(s.id);
        set_dragSrcGroupKey(null);
        c.classList.add('dragging');
        if (e.dataTransfer) {
          e.dataTransfer.effectAllowed = 'move';
          // sidebar の兄弟順変更とペイン配置を受け手側で識別する。
          // Firefox でもドラッグを開始できるようデータを載せる。
          try { e.dataTransfer.setData('application/x-many-ai-cli-pane', JSON.stringify({ kind: 'session', sessionId: s.id })); } catch (_) { /* noop */ }
        }
      });
      c.addEventListener('dragend', () => {
        set_dragSrcId(null);
        c.classList.remove('dragging');
        if (dragOverCardEl) {
          dragOverCardEl.classList.remove('drag-over', 'drop-before', 'drop-after');
          set_dragOverCardEl(null);
        }
        setTimeout(() => inputEl.focus(), 0);
      });
      c.addEventListener('dragover', (e) => {
        if (dragSrcGroupKey) { e.dataTransfer.dropEffect = 'none'; return; }
        if (!dragSrcId || dragSrcId === s.id) return;
        // C5: グループ跨ぎドロップを許可（Pinned ⇄ 通常グループはピン状態を自動切替）
        e.preventDefault();
        e.dataTransfer.dropEffect = 'move';
        if (dragOverCardEl !== c) {
          if (dragOverCardEl) dragOverCardEl.classList.remove('drag-over', 'drop-before', 'drop-after');
          set_dragOverCardEl(c);
        }
        // C5: 上半分 → drop-before、下半分 → drop-after
        const rect = c.getBoundingClientRect();
        const pos = e.clientY < rect.top + rect.height / 2 ? 'before' : 'after';
        c.classList.remove('drag-over', 'drop-before', 'drop-after');
        c.classList.add(pos === 'before' ? 'drop-before' : 'drop-after');
      });
      c.addEventListener('dragleave', () => {
        c.classList.remove('drag-over', 'drop-before', 'drop-after');
      });
      c.addEventListener('drop', (e) => {
        e.preventDefault();
        c.classList.remove('drag-over', 'drop-before', 'drop-after');
        if (!dragSrcId || dragSrcId === s.id) return;
        const srcId = dragSrcId;
        set_dragSrcId(null);
        // C5: ドロップ位置（上半分=before / 下半分=after）を判定
        const rect = c.getBoundingClientRect();
        const dropAfter = e.clientY >= rect.top + rect.height / 2;
        // 並び順は sessionOrder に一本化して更新する
        if (!sessionOrder.includes(srcId)) sessionOrder.push(srcId);
        if (!sessionOrder.includes(s.id)) sessionOrder.push(s.id);
        const srcIdx = sessionOrder.indexOf(srcId);
        let dstIdx = sessionOrder.indexOf(s.id);
        sessionOrder.splice(srcIdx, 1);
        // srcIdx 削除後に dstIdx がずれる場合を補正
        if (srcIdx < dstIdx) dstIdx--;
        const insertAt = dropAfter ? dstIdx + 1 : dstIdx;
        sessionOrder.splice(insertAt, 0, srcId);
        saveSessionOrder();
        // ドラッグは兄弟順を変えるだけ。ここでセッションの属性を書き換えない
        // （以前は Pinned の箱へ落とすと pinned が黙って true になっていた）。
        // C5: マルチタブが開いているときはペインスロット順も更新
        // render() → renderSessionList() の再帰を防ぐため _c5SidebarUpdating フラグを立てておく
        const _mv = document.getElementById('multi-view');
        if (_mv && !_mv.hidden && window.multiPaneManager) {
          window._c5SidebarUpdating = true;
          try { window.multiPaneManager.render(); }
          finally { window._c5SidebarUpdating = false; }
        }
        renderSessionList();
      });

      // C5: マルチタブが開いているとき、スロット内セッションに P<n> バッジを追加
      const multiView = document.getElementById('multi-view');
      const isMultiOpen = multiView && !multiView.hidden;
      if (isMultiOpen) {
        const mgr = window.multiPaneManager;
        if (mgr && mgr.slots) {
          const slotIdx = mgr.slots.findIndex(slot => slot && slot.session && slot.session.id === s.id);
          if (slotIdx >= 0) {
            c.classList.add('in-pane');
          }
        }
      }

      body.appendChild(c);
    });

    groupEl.appendChild(body);
    root.appendChild(groupEl);
  });

  sessionListScrollAfterRender(scrollEl, prevScrollTop);

  updateMainTabStatus();
  // 帯はここで作り直さない。renderSessionStrip は中身が変わったときだけ DOM に触る
  // （renderSessionList のような全再構築を帯まで巻き込まない）。
  renderSessionStrip();
  // 起動時の 1 回だけ、最後に開いていた箱を開き直す（C4）。セッションが揃ってから
  // でないと「箱が消えている」と読んでしまうので、ここ（一覧を描いた後）で試す。
  maybeRestoreLastOpenProject();
}


export function updateMainTabStatus() {
  // 画面なし実行の進み（経過の時計を含む）も同じ 1Hz で描き直す。
  refreshHeadlessProgress();
  // D11: セッション情報チップも同タイミングで更新 (state badge を反映)
  if (typeof renderSessionInfoChip === 'function') renderSessionInfoChip();
  // カードのライブ情報（ctx% / 応答経過 / 長時間バッジ）も毎秒・state 変化時に追従させる。
  // syncElapsedTimer の 1Hz interval がここを呼ぶため、応答経過が毎秒伸びる。
  updateAllCardsLiveInfo();
  window.refreshMobileElapsed?.();
  // ライブ帯（入力欄上）の「長時間処理中」も同じ 1Hz で更新する。応答が無音のまま
  // 長時間続く場合は PTY フレームが来ず renderLiveStatusDom が呼ばれないため、ここで
  // しきい値超過を毎秒判定して帯の右側へ出す。
  if (typeof syncLiveStatusLongproc === 'function') syncLiveStatusLongproc();
}

// ---- タブ通知（保留バッジ） ----

export let _faviconCanvas = null;
export let _faviconCtx = null;
export let _faviconBaseImg = null;
export let _faviconBaseLoaded = false;
export let _faviconPendingCount = 0;
export let _faviconRenderedPendingCount = null;
// 環境略号（L/W/V/T）。タイトルに出さず favicon に焼き込む。
export let _faviconEnvShort = '';
export let _faviconEnvColor = '';

export let _titleBlinkInterval = null;
export let _titleBlinkState = false;
export let _titleBlinkCount = 0;

export function startTitleBlink(pendingCount) {
  if (_titleBlinkInterval && _titleBlinkCount === pendingCount) return;
  stopTitleBlink();
  _titleBlinkCount = pendingCount;
  _titleBlinkState = true;
  _titleBlinkInterval = setInterval(() => {
    _titleBlinkState = !_titleBlinkState;
    document.title = _titleBlinkState ? `(${_titleBlinkCount}) MANY-AI-CLI` : 'MANY-AI-CLI';
  }, 800);
}

export function stopTitleBlink() {
  if (_titleBlinkInterval) {
    clearInterval(_titleBlinkInterval);
    _titleBlinkInterval = null;
  }
}

export function initFaviconCanvas() {
  if (_faviconCanvas) return;
  _faviconCanvas = document.createElement('canvas');
  _faviconCanvas.width = 32;
  _faviconCanvas.height = 32;
  _faviconCtx = _faviconCanvas.getContext('2d');
  _faviconBaseImg = new Image();
  _faviconBaseImg.onload = () => {
    _faviconBaseLoaded = true;
    drawFavicon(_faviconPendingCount, true);
  };
  _faviconBaseImg.src = '/icon.svg';
}

export function drawFavicon(pendingCount, force = false) {
  initFaviconCanvas();
  if (!force && _faviconRenderedPendingCount === pendingCount) return;
  const ctx = _faviconCtx;
  const SIZE = 32;
  ctx.clearRect(0, 0, SIZE, SIZE);
  // ベースは常に CLI ロゴ。環境（local/wsl/remote…）が設定されているときは、
  // ロゴを潰さずに済むよう略号 1 文字のバッジを左下隅へ小さく重ねる。
  // 左右半分ずつ並べる旧方式は中央で重なって見えた（「センターマン」）ため隅オーバーレイに変更。
  if (_faviconBaseLoaded) {
    ctx.drawImage(_faviconBaseImg, 0, 0, SIZE, SIZE);
  }
  if (_faviconEnvShort && _faviconEnvColor) {
    const BW = 18, BH = 18;           // バッジ箱（32 のうち左下に配置）
    const bx = 0, by = SIZE - BH;
    const R = 5;
    // ロゴから分離して見えるよう白縁を一段敷く
    ctx.fillStyle = '#ffffff';
    ctx.beginPath();
    ctx.roundRect(bx, by, BW, BH, R);
    ctx.fill();
    ctx.fillStyle = _faviconEnvColor;
    ctx.beginPath();
    ctx.roundRect(bx + 1.5, by + 1.5, BW - 3, BH - 3, R - 1);
    ctx.fill();
    ctx.fillStyle = '#ffffff';
    ctx.font = 'bold 13px sans-serif';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(_faviconEnvShort, bx + BW / 2, by + BH / 2 + 1);
  }

  if (pendingCount > 0) {
    const R = 9;
    const cx = SIZE - R, cy = R;
    ctx.beginPath();
    ctx.arc(cx, cy, R, 0, Math.PI * 2);
    ctx.fillStyle = '#ef4444';
    ctx.fill();
    ctx.fillStyle = '#ffffff';
    ctx.font = `bold ${pendingCount > 9 ? 10 : 12}px sans-serif`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(pendingCount > 9 ? '9+' : String(pendingCount), cx, cy);
  }

  let link = document.querySelector("link[rel~='icon']");
  if (!link) { link = document.createElement('link'); link.rel = 'icon'; document.head.appendChild(link); }
  link.type = 'image/png';
  link.href = _faviconCanvas.toDataURL('image/png');
  _faviconRenderedPendingCount = pendingCount;
}

// 環境略号バッジ（L/W/V/T）を favicon に焼き込む。タイトル文字列には出さず favicon 側で表現する。
export function setFaviconEnvBadge(short, color) {
  _faviconEnvShort = String(short || '').trim();
  _faviconEnvColor = String(color || '').trim();
  drawFavicon(_faviconPendingCount, true);
}

export function updateTabNotification(pendingCount, approvalCount = pendingCount) {
	const faviconChanged = _faviconPendingCount !== approvalCount;
	_faviconPendingCount = approvalCount;

	if (pendingCount > 0 || approvalCount > 0) {
		stopTitleBlink();
		document.title = `待機 ${pendingCount} · 承認 ${approvalCount} | MANY-AI-CLI`;
	} else {
		stopTitleBlink();
		document.title = 'MANY-AI-CLI';
	}

	if (faviconChanged) drawFavicon(approvalCount);
}

export let _summaryResizeObserver = null;
export function ensureSummaryResizeObserver() {
  if (_summaryResizeObserver) return;
  const el = document.getElementById('summary');
  if (!el) return;
  _summaryResizeObserver = new ResizeObserver(() => updateSummaryCompactMode());
  _summaryResizeObserver.observe(el);
  const parent = el.parentElement;
  if (parent) _summaryResizeObserver.observe(parent);
}

export function updateSummaryCompactMode() {
  const el = document.getElementById('summary');
  if (!el) return;
  // scrollWidth > clientWidth は #summary が flex-wrap:nowrap + overflow:hidden の前提でのみ意味を持つ。
  el.classList.remove('summary--compact');
  const overflow = el.scrollWidth > el.clientWidth + 1;
  if (overflow) el.classList.add('summary--compact');
}

export function renderSummaryAndNotifications() {
  renderSessionListTabs();
  const stateCounts = { running: 0, waiting: 0, standby: 0 };
  // groupKey -> { provider, model, localRoute, count }
  // Local backend (Ollama / LM Studio) sessions are split per-model so each model gets its own chip.
  const providerGroups = new Map();
  sessions.forEach(s => {
    const provider = s.provider || 'unknown';
    const route = s.route || '';
    const model = s.model || '';
    const localRoute = (route === 'ollama' || route === 'lm-studio') ? route : null;
    const key = localRoute ? `${localRoute}::${model}` : provider;
    const g = providerGroups.get(key);
    if (g) g.count++;
    else providerGroups.set(key, { provider, model, localRoute, count: 1 });
    const st = s.state || 'standby';
    if (st === 'running') stateCounts.running++;
    else if (st === 'waiting') stateCounts.waiting++;
    else stateCounts.standby++;
  });
	const totalWaiting = stateCounts.waiting;
	const totalApprovals = Array.from(sessions.values()).filter(s => s.awaiting_approval === true).length;

  // 並び順は provider の宣言（presentation.order）。ollama・lm-studio は provider ではなく画面だけの経路で、
  // claude の次（宣言の順 1 の次）に置く。
  const LOCAL_ROUTE_ORDER: Record<string, number> = { ollama: 2, 'lm-studio': 3 };
  const orderOfKey = (key: string): number => (key in LOCAL_ROUTE_ORDER ? LOCAL_ROUTE_ORDER[key] : providerSortOrder(key));
  const sortedGroups = Array.from(providerGroups.values()).sort((a, b) => {
    const ka = a.localRoute || a.provider;
    const kb = b.localRoute || b.provider;
    const oa = orderOfKey(ka);
    const ob = orderOfKey(kb);
    if (oa !== ob) return oa - ob;
    return (a.model || '').localeCompare(b.model || '');
  });
  const providerParts = sortedGroups.map(g => {
    if (g.localRoute) {
      const label = providerDisplayName(g.localRoute);
      const modelHtml = g.model ? `<span class="summary-ollama-model">${escapeHtml(g.model)}</span>` : '';
      const tip = g.model ? `${label} · ${g.model} : ${g.count}` : `${label} : ${g.count}`;
      return `<span class="summary-provider-chip" data-tooltip="${escapeHtml(tip)}">${providerIconHtml(g.localRoute)}<span class="compact-hide"><span class="summary-provider-name ${safeClassToken(g.localRoute)}">${escapeHtml(label)}</span>${modelHtml}<span class="summary-provider-count">: ${g.count}</span></span><span class="compact-count">${g.count}</span></span>`;
    }
    const provider = g.provider;
    const label = providerDisplayName(provider);
    const tip = `${label} : ${g.count}`;
    return `<span class="summary-provider-chip" data-tooltip="${escapeHtml(tip)}">${providerIconHtml(provider)}<span class="compact-hide"><span class="summary-provider-name ${safeClassToken(provider)}">${escapeHtml(label)}</span><span class="summary-provider-count">: ${g.count}</span></span><span class="compact-count">${g.count}</span></span>`;
  }).join('');

  // session-chip は通常「N 実行中」等のフルラベル。#summary が狭いときは
  // summary--compact で .compact-hide を消し数字だけ残す（provider chip と同じ方式）。
  // white-space:nowrap 無しだと日本語が1文字ずつ縦折りしてヘッダが崩れる。
  const stateChip = (cls, count, label) => {
    const full = `${count} ${label}`;
    return `<span class="session-chip ${cls}" title="${escapeHtml(full)}"><span class="chip-dot"></span><span class="compact-hide">${escapeHtml(full)}</span><span class="compact-count">${count}</span></span>`;
  };
  let summary = '';
  if (stateCounts.running > 0) {
    summary += stateChip('running', stateCounts.running, t('state_running'));
  }
  if (stateCounts.waiting > 0) {
    summary += stateChip('waiting', stateCounts.waiting, t('state_waiting'));
  }
  if (stateCounts.standby > 0) {
    summary += stateChip('standby', stateCounts.standby, t('state_standby'));
  }
  if (providerParts) summary += `<span class="summary-sep">|</span>${providerParts}`;
  document.getElementById('summary').innerHTML = summary;
  const drawerSummary = document.getElementById('mobile-drawer-summary');
  if (drawerSummary) drawerSummary.innerHTML = summary;
  ensureSummaryResizeObserver();
  updateSummaryCompactMode();
	updateTabNotification(totalWaiting, totalApprovals);
}

// 器のキーの導出は sidebar-tree.ts が正本。ここで別の規則を持つと、状態チップの
// 部分更新だけが別の見出しを探しに行って静かに外れる。
export function sessionProjectKey(s) {
  return projectKeyForSession(s, sessions.values() as any);
}

export function updateProjectGroupStatusChipsForSession(s) {
  const root = document.getElementById('sessions');
  if (!root || !s) return false;
  const key = sessionProjectKey(s);
  const header = root.querySelector(`.project-group-header[data-project="${CSS.escape(key)}"]`);
  const chipsEl = header ? header.querySelector('.group-status-chips') : null;
  if (!chipsEl) return false;
  const groupSessions = getOrderedSessions().filter(sess => sessionProjectKey(sess) === key && isSessionInSelectedListTab(sess.id));
  const counts = { running: 0, waiting: 0, standby: 0 };
  groupSessions.forEach(sess => {
    const state = sess.state || 'standby';
    if (state === 'running') counts.running++;
    else if (state === 'waiting') counts.waiting++;
    else counts.standby++;
  });
  const running = chipsEl.querySelector('.status-chip--running');
  const waiting = chipsEl.querySelector('.status-chip--waiting');
  const standby = chipsEl.querySelector('.status-chip--standby');
  if (running) running.textContent = String(counts.running);
  if (waiting) {
    waiting.textContent = String(counts.waiting);
    waiting.classList.toggle('status-chip--attention', counts.waiting > 0);
  }
  if (standby) standby.textContent = String(counts.standby);
  return true;
}

export function updateSessionCardStateInPlace(id) {
  // ペイン見出しの状態記号も、カードと同じ入口・同じタイミングで追従させる。起動中の表示が
  // 出る・消える、終わって未読の印が付く・消える、も Hub の状態更新を待たずここを通るので、
  // ここで描き直さないと、カードだけが先に変わって見出しが古い記号のまま残る。
  // 下の早期 return（サイドバーが無い別窓・カードが無い）より前に置く。
  window.multiPaneManager?.refreshSlotBadge?.(id);
  window.detachedGridManager?.refreshSlotBadge?.(id);
  const root = document.getElementById('sessions');
  const s = sessions.get(id);
  if (!root || !s) return false;
  const card = root.querySelector(`.card[data-session-id="${CSS.escape(String(id))}"]`);
  if (!card) return false;
  const state = s.state || 'standby';
  const activity = stateActivityDecoration(s);
  // 一覧の描き直し（renderSessionList）と同じ規則で、状態クラスを全部付け外しする（sessionCardStateClasses）。
  const stateClasses = sessionCardStateClasses(state, activity.className);
  for (const name of SESSION_CARD_STATE_CLASSES) card.classList.toggle(name, stateClasses.includes(name));
  card.classList.toggle('active', id === activeSessionId);
  const pill = card.querySelector('.card-state-pill');
  if (pill) {
    pill.className = `card-state-pill ${safeClassToken(state)} ${activity.className}`;
    const stateDescription = activity.label || stateLabel(state);
    if (!card.classList.contains('card-compact')) {
      pill.setAttribute('title', stateDescription);
      pill.setAttribute('data-tooltip', stateDescription);
    }
    pill.setAttribute('aria-label', stateDescription);
    const icon = pill.querySelector('.card-state-icon');
    if (icon) icon.innerHTML = stateIconSvgHtml(activity.iconKind);
    const txt = pill.querySelector('.card-state-text');
    if (txt) txt.textContent = stateLabel(state);
  }
  updateProjectGroupStatusChipsForSession(s);
  // セッションの状態が変わったら帯の状態アイコンも追従させる。
  renderSessionStrip();
  return true;
}

// 「起動中…」の表示が始まる・終わるとき、そのセッションのカードを描き直す。起動中のカードは
// Hub の状態ではなく起動の記録（sessionStartups）で描き分けるため、Hub から次の状態が届く
// のを待つと、最初の画面が出た後も回る輪のまま、または起動中なのに静止した ● のままになる。
let startingCards = new Map<string, number>();
sessionStartups.subscribe(() => {
  const now = new Map<string, number>();
  for (const request of sessionStartups.requests.values()) {
    if (request.session && request.phase === 'starting') now.set(`${request.session.id}:${request.session.startedAt}`, request.session.id);
  }
  const changed = new Set<number>();
  for (const [key, id] of now) if (!startingCards.has(key)) changed.add(id);
  for (const [key, id] of startingCards) if (!now.has(key)) changed.add(id);
  startingCards = now;
  for (const id of changed) updateSessionCardStateInPlace(id);
});

export function renderSessionStateUpdate(id) {
  renderSummaryAndNotifications();
  if (typeof window.syncMobileLayoutState === 'function') window.syncMobileLayoutState();
  const updated = updateSessionCardStateInPlace(id);
  updateMainTabStatus();
  if (typeof syncElapsedTimer === 'function') syncElapsedTimer();
  window.updateMobileHomeCard?.(id);
  return updated;
}

export function render() {
  renderSummaryAndNotifications();
  if (typeof window.syncMobileLayoutState === 'function') window.syncMobileLayoutState();

  // C9: 初回アクティブ化の早期 return を明示。まだアクティブセッションが無く候補が
  // 現れた場合、最初のセッションをアクティブ化してこのパスを終える。activateSession()
  // 自身がアクティブカード描画（updateSessionListActiveCard）まで行うため、ここで
  // renderSessionList() は呼ばない（フル描画は次の render() 呼び出しで追従する）。
  // activateSession() は render() を再帰呼び出ししない（DOM を直接更新する）点に注意。
  if (activeSessionId === null && sessions.size > 0) {
    preserveSessionListSelection(() => activateSession(sessions.keys().next().value));
    return;
  }
  renderSessionList();
  window.renderOrchestrationDashboard?.();
  window.renderMobileHome?.();
  // C5: マルチタブが開いているときはペインスロット配列も更新
  // （セッション削除などで slots が古くなった場合に P<n> バッジと整合させる）
  const _mv5 = document.getElementById('multi-view');
  if (_mv5 && !_mv5.hidden && window.multiPaneManager && !window._c5SidebarUpdating) {
    window._c5SidebarUpdating = true;
    try { window.multiPaneManager.render(); }
    finally { window._c5SidebarUpdating = false; }
  }
  if (typeof syncElapsedTimer === 'function') syncElapsedTimer();
}

// ─── C3: Detached Grid 導線ヘルパー ──────────────────────────────────────

/**
 * session 数からグリッドレイアウト文字列を自動算出する。
 * 1→1x1, 2→1x2, 3-4→2x2, 5-6→2x3, 7-9→3x3, 10-12→4x3, 13-18→6x3
 */
export function calcDetachedLayout(count: number): string {
  if (count <= 1) return '1x1';
  if (count <= 2) return '1x2';
  if (count <= 4) return '2x2';
  if (count <= 6) return '2x3';
  if (count <= 9) return '3x3';
  if (count <= 12) return '4x3';
  return '6x3';
}

/**
 * 指定した session id 群を Detached Grid で別窓に開く。
 * layout は count から自動算出。
 */
export function openDetachedGridForSessions(sessionIds: number[]): void {
  if (sessionIds.length === 0) return;
  const layout = calcDetachedLayout(sessionIds.length);
  const idsStr = sessionIds.join(',');
  // Cookie session / localStorage bootstrap — no &token= in shared navigation URL (F-WEB-07).
  const url = `/?view=detached-grid&layout=${encodeURIComponent(layout)}&session_ids=${idsStr}`;
  window.open(url, '_blank');
}
