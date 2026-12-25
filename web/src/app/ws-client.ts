import { noteSpawnCorrelation, noteSpawnDisconnected, noteSpawnSessions, noteSpawnSnapshot } from './session-spawn-tracker.js';
import { noteSessionListTurnEnd, preserveSessionListSelection } from './session-list-tabs.js';
// --- ESM imports (generated) ---
import { t } from '../i18n.js';
import { PROVIDERS_UPDATED_EVENT, providersUpdatedDetail } from './providers-updated.js';
import { checkProviderConfirmations } from './provider-confirm.js';
import { apiFetch, ensureHubVerified, resetHubProof, showToast, token, webSocketTicketQuery } from './util.js';
import { APPROVE_ALL_RULE_ID, noteApproveAllApplied, refreshApproveAll } from './approve-all.js';
import { isDetachedTabView } from './detached-view-mode.js';
import { CHAT_HISTORY_USER_TURN_MARKER, _elapsedTimerInterval, activeSessionId, addToSessionOrder, autoDismissTimers, chatHistory, deriveProjectKeyFromCwd, isReconnectHeld, isSessionLiveRenderedInMultiPane, maybeAutoSwitchToNextApproval, pendingAutoSwitch, removeApprovalAutoSwitchTarget, sessions, set__elapsedTimerInterval, set_activeSessionId, set_pendingAutoSwitch, setReconnectHeld, terminals, utf8Decoder, utf8Encoder } from './state.js';
import { dismissSession, removeLocalSession, requestSessionDismiss, resetAllLocalSessionHistory, resetLocalSessionHistory, saveInputStateFor, updateInputAffordance } from '../app.js';
import { migratePinnedSessionsOnce, activateSession, render, renderSessionList, renderSessionStateUpdate, updateCardLiveInfo, updateMainTabStatus, updateShellBadge, updateTabNotification } from './session-list.js';
import { applyRemotePtyResize, clearTerminalsWithoutReplay, ensureTerminal, forgetSentPtySize, isLiveOutputBatching, markCompactActivity, queuePendingTerminalChunk, scheduleLiveStatusExtract, showReplayedTerminal, syncLiveStatusDomForActive, writePTYChunk } from './terminal.js';
import { captureTerminalView } from './session-view-position.js';
import { checkApprovalOnStartup, isSessionCurrentlyViewed, playNotificationSound, showDesktopTurnEndNotification } from './settings.js';
import { mergeLaunchDeclaration } from './session-launch-declaration.js';
import { receiveHeadlessProgress, setHeadlessConnected } from './headless-progress.js';
import { isHeadlessSession, refreshHeadlessProgress } from './headless-progress-dom.js';
import { forgetTurnEndNotify, observeStoppedMarkCandidate, observeTurnEndCandidate, shouldNotifyTurnEnd, turnEndRunningStartedAt } from './turn-end-notify-store.js';
import { clearAllTurnEndBellMutes, isTurnEndBellOff, isTurnEndNotifyEnabled } from './user-prefs.js';
import { clearApprovalMarkerSuppressed, noteApprovalMarkerSuppressed } from './approval-ui.js';
import { hideActionBar, isAIProvider, renderApprovalAfterSnapshot } from './approval.js';
import { applyApprovalSnapshot, applyApprovalState, resetApprovalStore, setApprovalFoldScope } from './approval-store.js';
import { notifyDeferredEnterOutput } from './deferred-enter.js';
import { notifyResidueSweepOutput } from './residue-sweep.js';
import { chatHistoryAppendOutput, chatHistoryCommitOutputOrSeed, isTranscriptBackedProvider, pushAgentChatMessage } from './chat-history.js';
import { clearChatPayloadForSession, handleChatTurnMessage, initChatPayloadUI } from './chat-payload.js';
import { handleUsageStatMessage, removeUsageCacheEntry, resetUsageCache } from './token-statusbar.js';
import { checkHandoffNotifyFromUsageStat, handleHandoffNoteMessage } from './handoff.js';
import { refreshGitLockNotice, scheduleGitLockCheck } from './git-lock-notice.js';
import { refreshSaveLeftoverNotice } from './save-leftover-notice.js';
import { receiveSubagentTree, receiveWorkflowProgress, removeWorkflowSnapshot } from './workflow-modal.js';
import { removeSubagentTree, setSubagentTree } from './workflow-store.js';
import { dropDoneSummary, setDoneSummary } from './done-summary.js';
import { clearAllSpawnConfirmationsForHubRestart, closeSpawnConfirmation, noteSpawnConfirmationRequested, openNextSpawnConfirmationFor } from './spawn-confirm.js';
import { forgetLiveSessionIdsForHubRestart, refreshSessionCards, sessionCardForLive } from './session-cards.js';

// Extracted from app.js. Keep classic-script global scope; no module wrapper.

// ---- WebSocket 自動再接続（指数バックオフ） ----
export let ws = null;
export let _wsIntentionalClose = false; // ページ遷移など意図的クローズ時は再接続しない
export let _wsRetryDelay = 500; // 初期バックオフ ms
export const _wsRetryMax = 10000; // 上限 ms
let _wsReconnectTimer = null;
let _lastActiveSessionIdBeforeDisconnect = 0;
// 切れたときに開いていたセッション。入力欄の書きかけの持ち主で、つなぎ直した一覧が届くまで覚える。
let _draftSessionId = 0;
// 監査 K06: WebSocket を開く前に、ポートの相手が本物の Hub かを確かめる（util.ts の
// ensureHubVerified）。開くと読み取り専用の券を、開いた後は最初のメッセージで token を送るため。
let _wsConnectSeq = 0;
let _wsVerifying = false;
let _hubProofWarned = false;

// ---- WS 死活監視（モバイルの half-open / ゾンビ接続対策） ----
// スマホは画面ロック・アプリ切替・Wi-Fi⇄モバイル回線のハンドオーバ等で、
// onclose を発火しないまま接続が半オープン状態になることがある。その場合
// ws.readyState は OPEN のまま固まり、session_update 等のライブ通知が届かず
// 「新規セッションが出ない（リロードすると出る）」という症状になる。
// サーバは uiPingInterval(30s) ごとに {type:'ping'} を送るため、健全な接続なら
// 最低30秒に1回は何らかのメッセージが届く。直近受信からの経過で死活判定する。
let _lastMsgAt = Date.now();
let _wsWatchdog = null;
const WS_STALE_MS = 75000; // ping 約2.5回分。これを超える無通信はゾンビとみなす
const WS_WATCHDOG_INTERVAL_MS = 15000;

// ---- つなぎ直しの間、直前の画面を残す ----
// ブラウザは裏に置いたタブを止め（freeze）、戻った瞬間に WebSocket を自分で切る（close code 1001。
// 2026-12-25 に Chrome 159 で確認）。画面側では防げず、切れた瞬間に端末と一覧を空にすると、戻る
// たびに履歴が届くまでの 1〜2 秒が暗い画面になる。直前の表示を残し、新しい一覧（snapshot）と
// 履歴が届いた時点で差し替える。
// 期限までにつながらなければ、本当に切れていると分かるよう今までどおり空にする。
const RECONNECT_HOLD_MS = 5000;
let _reconnectHoldTimer = null;

function beginReconnectHold(): void {
  // 残している間にもう一度切れても、期限は最初に切れた時点から数える。
  if (_reconnectHoldTimer || sessions.size === 0) return;
  setReconnectHeld(true);
  _reconnectHoldTimer = setTimeout(() => {
    releaseReconnectHold();
    clearHeldScreenWithoutSession();
    renderSessionList();
  }, RECONNECT_HOLD_MS);
}

function releaseReconnectHold(): boolean {
  if (!_reconnectHoldTimer) return false;
  clearTimeout(_reconnectHoldTimer);
  _reconnectHoldTimer = null;
  setReconnectHeld(false);
  return true;
}

// 残していた端末のセッションがもう無い（つながらなかった・終わっていた）ときに空へ戻す。
function clearHeldScreenWithoutSession(): void {
  if (activeSessionId !== null) return;
  const area = document.getElementById('terminal-area');
  if (area) area.innerHTML = '';
  if (typeof window.syncMobileLayoutState === 'function') window.syncMobileLayoutState();
}

// ステータスバー等から Hub 接続状態を参照するための getter。
//   'open'        : WS 接続中
//   'connecting'  : 接続試行中 / 再接続待ち
//   'closed'      : 切断（再接続予定なし）
export function wsConnectionState(): 'open' | 'connecting' | 'closed' {
  if (ws && ws.readyState === WebSocket.OPEN) return 'open';
  if (ws && ws.readyState === WebSocket.CONNECTING) return 'connecting';
  if (_wsReconnectTimer || _wsVerifying) return 'connecting';
  return 'closed';
}

// Hub プロセス起動毎の ID（snapshot の hub_instance）。Hub が再起動すると
// live session ID が 1 から振り直されるため、再接続先が別インスタンスだった
// 場合は旧 ID キーのローカル状態（chatHistory / terminals 等）を破棄しないと
// 同じ番号の別セッションに旧セッションのチャット・バッファが混入する。
let _hubInstance = null;
let _pendingOpenSessionId = parseInt(new URLSearchParams(location.search).get('session_id') || '0', 10) || 0;
let pendingOpenFromReconnect = false;

const REGISTER_DEFAULT_COLS = 200;
const REGISTER_DEFAULT_ROWS = 50;
const REGISTER_MIN_USABLE_COLS = 80;
const REGISTER_MIN_USABLE_ROWS = 20;
const REGISTER_APPROX_CELL_WIDTH = 7.5;
const REGISTER_APPROX_CELL_HEIGHT = 16;

/** 今つながっていればすぐ、つなぎ直しの途中なら一覧が届いた時点で、そのセッションを開く。 */
export function openSessionWhenReady(sessionId) {
  const id = Number(sessionId || 0);
  if (!id) return;
  if (sessions.has(id)) {
    activateSession(id);
    return;
  }
  _pendingOpenSessionId = id;
  pendingOpenFromReconnect = false;
}

if ('serviceWorker' in navigator) {
  navigator.serviceWorker.addEventListener('message', (event) => {
    const data = event.data || {};
    if (data.type === 'many-ai-cli-open-session') {
      openSessionWhenReady(data.session_id);
    }
  });
}

// Hub 再起動検出時に live session ID をキーとするローカル状態を全破棄する。
// removeLocalSession がターミナル dispose・チャット・承認系キャッシュ等の
// 個別クリーンアップを一括で行うため、既知の全 ID に対して呼ぶ。
function purgeLocalStateForHubRestart() {
  const ids = new Set([
    ...terminals.keys(),
    ...chatHistory.keys(),
    ...sessions.keys(),
  ]);
  ids.forEach(id => {
    try {
      removeLocalSession(id);
      removeWorkflowSnapshot(id);
      dropDoneSummary(id);
      forgetTurnEndNotify(id);
    } catch (_) {}
  });
  resetUsageCache();
  // C2/C3 (plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md):
  // Hub 再起動で保留していた spawn 確認も消えている。ローカルの保留ストアと、
  // 開いたままのダイアログがあれば理由付きで閉じる。
  clearAllSpawnConfirmationsForHubRestart();
  // 子 plan (plan_ux-notify-palette-review_c1_notify.md): 作業終了通知のベル
  // （セッションごとの OFF 一覧）も旧 ID を前提にしているため丸ごと消す。
  clearAllTurnEndBellMutes();
  // 止まった会話のカード（plan_session-cards-resume-many-ai-cli.md の C3）: 画面の記録は上で
  // 消したが、止まった物は Hub のデータベースに残っている。旧 ID の重なりを捨ててから
  // /api/session-cards で取り直し、一覧の「最近の会話」へ戻す。
  forgetLiveSessionIdsForHubRestart();
  refreshSessionCards();
}

export function syncElapsedTimer() {
  const shouldRun = !!(ws && ws.readyState === WebSocket.OPEN && activeSessionId !== null && !document.hidden);
  if (shouldRun) {
    if (!_elapsedTimerInterval) {
      set__elapsedTimerInterval(setInterval(() => updateMainTabStatus(), 1000));
    }
    updateMainTabStatus();
    return;
  }
  if (_elapsedTimerInterval) {
    clearInterval(_elapsedTimerInterval);
    set__elapsedTimerInterval(null);
  }
}

document.addEventListener('visibilitychange', syncElapsedTimer);

// 直近受信からの経過が WS_STALE_MS を超えていたらゾンビ接続とみなして張り直す。
// OPEN のまま固まった half-open ソケットを能動的に検出する唯一の手段。
function _wsWatchdogTick() {
  if (_wsIntentionalClose) return;
  if (!ws || ws.readyState !== WebSocket.OPEN) return;
  if (Date.now() - _lastMsgAt > WS_STALE_MS) {
    // close() → onclose ハンドラが後片付け＋自動再接続をスケジュールする。
    try { ws.close(); } catch (_) {}
  }
}

// フォアグラウンド復帰／オンライン復帰時に接続の生死を確認し、
// 死んでいれば即時に張り直す（ウォッチドッグの最大75秒待ちを回避）。
function _ensureWsAlive() {
  if (_wsIntentionalClose) return;
  // 監査 K06 (R1-7): スリープ・バックグラウンド復帰時は同じポートに別プロセスが
  // 居座っている可能性があるため、次の通信の前に相手を確かめ直す。
  resetHubProof();
  // 相手を確かめている途中は、その結果で開く（二重に始めない）。
  if (_wsVerifying) return;
  if (!ws || ws.readyState === WebSocket.CLOSED || ws.readyState === WebSocket.CLOSING) {
    // 再接続待ちが入っていれば前倒しして即接続する。
    if (_wsReconnectTimer) { clearTimeout(_wsReconnectTimer); _wsReconnectTimer = null; }
    _wsRetryDelay = 500;
    _connectWs();
    return;
  }
  // OPEN でも復帰直後はゾンビの可能性がある。無通信が続いていれば張り直す。
  if (ws.readyState === WebSocket.OPEN && Date.now() - _lastMsgAt > WS_STALE_MS) {
    try { ws.close(); } catch (_) {}
  }
}

document.addEventListener('visibilitychange', () => { if (!document.hidden) _ensureWsAlive(); });
window.addEventListener('online', _ensureWsAlive);
window.addEventListener('pageshow', _ensureWsAlive);

export function _sendRegister() {
  // 別窓タブモード（/?view=detached-tab）は端末を表示しないので、PTY の大きさの主導権も
  // 新規セッションの既定サイズも名乗らない（Hub の claimResizeOwnership は session 0 と
  // 寸法 0 を無視する）。plan_detached-tab-windows.md C2
  if (isDetachedTabView()) {
    ws.send(JSON.stringify({ type: 'register', role: 'ui', token, cols: 0, rows: 0, ui_active_session_id: 0 }));
    return;
  }
  const { cols, rows } = estimateRegisterTerminalSize();
  ws.send(JSON.stringify({ type: 'register', role: 'ui', token, cols, rows, ui_active_session_id: activeSessionId || _lastActiveSessionIdBeforeDisconnect || 0 }));
}

function estimateRegisterTerminalSize(): { cols: number; rows: number } {
  const active = activeSessionId !== null ? terminals.get(activeSessionId) : null;
  const termCols = Number(active?.term?.cols || 0);
  const termRows = Number(active?.term?.rows || 0);
  if (termCols >= REGISTER_MIN_USABLE_COLS && termRows >= REGISTER_MIN_USABLE_ROWS) {
    return { cols: termCols, rows: termRows };
  }

  const area = document.getElementById('terminal-area');
  // clientWidth/Height が「ゼロではないが極小（レイアウト未確定 / 親が
  // display:none 直後など）」のときに、小さい cols が Hub の lastUICols として
  // 記録されると、新規セッションの初期 PTY 幅まで狭くなる。Provider CLI は
  // その幅でテキストをハード改行するため、後から resize しても過去行は直らない。
  const cw = area ? area.clientWidth : 0;
  const ch = area ? area.clientHeight : 0;
  const approxCols = cw > 0 ? Math.floor(cw / REGISTER_APPROX_CELL_WIDTH) : 0;
  const approxRows = ch > 0 ? Math.floor(ch / REGISTER_APPROX_CELL_HEIGHT) : 0;
  return {
    cols: approxCols >= REGISTER_MIN_USABLE_COLS ? approxCols : REGISTER_DEFAULT_COLS,
    rows: approxRows >= REGISTER_MIN_USABLE_ROWS ? approxRows : REGISTER_DEFAULT_ROWS,
  };
}

export function sessionLayoutSnapshot(s) {
  if (!s) return '';
  return [
    s.provider || '',
    s.display_name || '',
    s.cwd || '',
    s.project || '',
    s.branch || '',
    s.label || '',
    s.shell || '',
    s.started_at || '',
    s.first_message || '',
    s.last_message || '',
    s.log_path || '',
    s.jsonl_path || '',
    s.model || '',
    s.effort || '',
    s.route || '',
    s.end_reason || '',
  ].join('\x1f');
}

// 記事書き等の長寿命セッションが席を離れた数分〜数十分の隙に消えていた事故
// (docs/local/bugfix_session-silent-auto-dismiss_2026-07-21.md) を受け、
// 元の 5s から 24h へ延長。実質「席を戻したときはまだ残っている」を確保しつつ、
// 何日も放置した死セッションは翌日には自動で片付く。
//
// 止まった会話のカード（ops の plan_session-cards-resume-many-ai-cli.md の A2）: Hub が動いている間に
// 止まった物のうち、続きから開けるカードがある物（session-cards.ts の sessionCardForLive）は、
// 24 時間でも片付けない。止まった物は人が × を押すまでカードとして残す。カードにならない物
// （子・relay・shell・画面なしの実行）は今までどおり翌日に片付ける。
function scheduleDeadSessionDismiss(sessionId: number): void {
  if (autoDismissTimers.has(sessionId)) return;
  const timer = setTimeout(() => {
    autoDismissTimers.delete(sessionId);
    if (sessionCardForLive(sessionId)) return;
    dismissSession(sessionId);
  }, 24 * 60 * 60 * 1000);
  autoDismissTimers.set(sessionId, timer);
}

export function _connectWs() {
  // 監査 K06: Hub が止まっている間に同じポートで待ち受けた別のプログラムへ、券・token・PIN を
  // 渡さない。相手が同じ token を持つと確かめられたときだけ WebSocket を開く。
  const seq = ++_wsConnectSeq;
  _wsVerifying = true;
  void ensureHubVerified().then((proof) => {
    if (seq !== _wsConnectSeq) return;
    _wsVerifying = false;
    if (_wsIntentionalClose) return;
    if (proof.outcome === 'verified' || proof.outcome === 'no-token') {
      _hubProofWarned = false;
      // WebSocket の画面の印（Hub が出した UI cookie）は、開くときの要求に載る。Hub を
      // 起動し直すと前の cookie は効かなくなるので、開く前に token で取り直しておく。
      // 取り直せなくても開く（印の無い画面は、危険度の高い確認にだけ答えられない）。
      void refreshUiCookie().finally(() => {
        if (seq !== _wsConnectSeq || _wsIntentionalClose) return;
        _openWs();
      });
      return;
    }
    _retryUnverified(proof.outcome);
  });
}

// /api/auth/status は、token を持つ要求に、効く UI cookie が無ければ新しく出す（Hub の pin.rs）。
async function refreshUiCookie(): Promise<void> {
  if (!token) return;
  try {
    await apiFetch('/api/auth/status');
  } catch (_) { /* 届かなければそのまま開く */ }
}

// 相手を確かめられなかった（届かない・答えが合わない・確かめの窓口が無い）。何も送らずに、
// つなぎ直しと同じ間隔でもう一度確かめる。本物の Hub が同じポートに戻れば、そのままつながる。
function _retryUnverified(outcome: string) {
  if (outcome !== 'unreachable') {
    const summary = document.getElementById('summary');
    if (summary) summary.textContent = t('hub_proof_failed');
    if (!_hubProofWarned) {
      _hubProofWarned = true;
      showToast(t('hub_proof_failed'), undefined, 6000);
    }
  }
  // 新しいセッションの入力欄は初めから隠れていて、切断のとき（onclose）にも隠す。ここではボタンを
  // 押せなくするだけで、つながるまで開けない。
  const nsBtn = document.getElementById('new-session-btn') as HTMLButtonElement | null;
  if (nsBtn) nsBtn.disabled = true;
  const reconnectBtn = document.getElementById('reconnect-btn');
  if (reconnectBtn) reconnectBtn.hidden = false;
  const delay = Math.min(_wsRetryMax, _wsRetryDelay) + Math.random() * 200;
  _wsRetryDelay = Math.min(_wsRetryMax, _wsRetryDelay * 2);
  if (_wsReconnectTimer) clearTimeout(_wsReconnectTimer);
  _wsReconnectTimer = setTimeout(() => {
    _wsReconnectTimer = null;
    if (_wsIntentionalClose) return;
    _connectWs();
  }, delay);
}

function _openWs() {
  // HTTPS（Tailscale serve / リモート公開）経由では平文 ws:// が mixed-content で
  // ブロックされ snapshot を受信できずセッションカードが出ない。ページの protocol に
  // 合わせて wss:// / ws:// を選ぶ。
  const wsProto = location.protocol === 'https:' ? 'wss://' : 'ws://';
  const _ws = new WebSocket(`${wsProto}${location.host}/ws${webSocketTicketQuery()}`);
  ws = _ws;
  _ws.onerror = () => { document.getElementById('summary').textContent = t('ws_error'); };
  _ws.onclose = (e) => {
    if (ws !== _ws) return;
    // 切れた後のポートの相手は、もう Hub とは限らない。次に token を送る前に確かめ直す（K06）。
    resetHubProof();
    if (_wsWatchdog) { clearInterval(_wsWatchdog); _wsWatchdog = null; }
    if (_elapsedTimerInterval) { clearInterval(_elapsedTimerInterval); set__elapsedTimerInterval(null); }
    if (activeSessionId !== null) _lastActiveSessionIdBeforeDisconnect = activeSessionId;
    if (activeSessionId !== null) _draftSessionId = activeSessionId;
    if (!_wsIntentionalClose) beginReconnectHold();
    const held = isReconnectHeld();
    // 履歴を読んでいた位置は、送り直された履歴を書いた後に戻す（terminal.ts の showReplayedTerminal）。
    if (held && activeSessionId !== null && document.getElementById('display-area')?.classList.contains('mode-terminal')) {
      captureTerminalView(terminals.get(activeSessionId));
    }
    // 切れている間は画面なし実行の時計を止め、古い数字を進行中に見せない。
    setHeadlessConnected(false);
    sessions.clear();
    refreshHeadlessProgress();
    noteSpawnDisconnected();
    resetUsageCache();
    autoDismissTimers.forEach(t => clearTimeout(t));
    autoDismissTimers.clear();
    set_activeSessionId(null);
    updateShellBadge(null);
    updateTabNotification(0);
    if (!held) clearHeldScreenWithoutSession();
    hideActionBar(undefined);
    // 切断中の記録は当てにならない。再接続すると Hub がまとめ（approval_snapshot）を送り直す。
    resetApprovalStore();
    renderSessionList();
    if (_wsIntentionalClose) return;
    document.dispatchEvent(new Event('remote-auth-check'));
    // 指数バックオフで自動再接続
    document.getElementById('summary').textContent = t('ws_close', { code: e.code });
    const nsBtn = document.getElementById('new-session-btn') as HTMLButtonElement | null;
    if (nsBtn) { nsBtn.disabled = true; document.getElementById('new-session-panel').hidden = true; }
    document.getElementById('reconnect-btn').hidden = false;
    const jitter = Math.random() * 200;
    const delay = Math.min(_wsRetryMax, _wsRetryDelay) + jitter;
    _wsRetryDelay = Math.min(_wsRetryMax, _wsRetryDelay * 2);
    if (_wsReconnectTimer) clearTimeout(_wsReconnectTimer);
    _wsReconnectTimer = setTimeout(() => {
      _wsReconnectTimer = null;
      if (_wsIntentionalClose) return;
      if (ws !== _ws) return;
      _connectWs();
    }, delay);
  };
  _ws.onopen = () => {
    if (_wsReconnectTimer) {
      clearTimeout(_wsReconnectTimer);
      _wsReconnectTimer = null;
    }
    _wsRetryDelay = 500; // 再接続成功でバックオフリセット
    _lastMsgAt = Date.now();
    // 全部承認は Hub のメモリにだけあり、Hub の起動し直しや 1 分の不在で消える。つなぐたびに読み直す。
    void refreshApproveAll();
    // つなぐ前から待っている AI CLI の追加・削除の確認があれば出す。
    void checkProviderConfirmations();
    // 切断中に他 UI が PTY をリサイズしている可能性があるため、
    // 「この寸法は通知済み」の記録は捨てて再送を許す。
    forgetSentPtySize();
    if (_wsWatchdog) clearInterval(_wsWatchdog);
    _wsWatchdog = setInterval(_wsWatchdogTick, WS_WATCHDOG_INTERVAL_MS);
    document.getElementById('summary').textContent = t('registering');
    const nsBtn = document.getElementById('new-session-btn') as HTMLButtonElement | null;
    if (nsBtn) nsBtn.disabled = false;
    document.getElementById('reconnect-btn').hidden = true;
    if (!_pendingOpenSessionId && _lastActiveSessionIdBeforeDisconnect) {
      _pendingOpenSessionId = _lastActiveSessionIdBeforeDisconnect;
      pendingOpenFromReconnect = true;
    }
    // Hub は UI 接続ごとに ptyBuf を履歴リプレイする。同じ Hub への再接続では
    // 既存 xterm/chat バッファを先に空にしないと、履歴が末尾へ追記されて二重表示になる。
    if (terminals.size > 0 || chatHistory.size > 0) {
      resetAllLocalSessionHistory(isReconnectHeld());
    }
    // 止まった会話のカードは画面の記録ではなく Hub のデータベースから戻る（/api/session-cards）。
    // 上で画面の記録を消しても、つながるたびに取り直せば一覧の「最近の会話」に残る。
    refreshSessionCards();
    _sendRegister();
    // 止まった git が残したロックは Hub が覚えている。つながるたびに一覧を取り直す。
    void refreshGitLockNotice();
    // 保存の途中で Hub が止まった file の控えも、つながるたびに一覧を取り直す。
    void refreshSaveLeftoverNotice();
  };
  _ws.onmessage = (ev) => {
    // 任意のメッセージ受信（ping 含む）で死活タイマを更新する。
    _lastMsgAt = Date.now();
    let m;
    try { m = JSON.parse(ev.data); } catch { return; }
    let fastRenderSessionId = null;

  if (m.type === 'agent_chat') {
    const id = Number(m.session_id || 0);
    const messages = Array.isArray(m.messages) ? m.messages : [];
    for (const message of messages) pushAgentChatMessage(id, message);
    return;
  }

  if (m.type === 'pty_data') {
    const id = m.session_id;
    ensureTerminal(id);
    const t = terminals.get(id);
    // ensureTerminal が内部例外で terminals へ登録できなかった場合 t は undefined になり、
    // 直後の t.textDecoder 参照で TypeError → このメッセージ処理が中断する。ガードして握り潰しを防ぐ。
    if (!t) return;
    const binary = atob(m.data);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    const isActive = id === activeSessionId;
    const isLiveRendered = isActive || isSessionLiveRenderedInMultiPane(id);

    // マーカーを先にデコードして検出し、xterm.js / スキャナにはマーカー除去済みバイトを渡す
    let textChunk = '';
    let approvalTextChunk = '';
    let xtermBytes = bytes;
    let hasMarker = false;
    try {
      textChunk = (t.textDecoder || utf8Decoder).decode(bytes, { stream: true });
      approvalTextChunk = textChunk;
      if (textChunk.includes(CHAT_HISTORY_USER_TURN_MARKER)) {
        hasMarker = true;
        approvalTextChunk = textChunk.split(CHAT_HISTORY_USER_TURN_MARKER).join('');
        xtermBytes = utf8Encoder.encode(approvalTextChunk);
      }
    } catch (_) {}

    if (isLiveRendered && !t.pendingFlushActive && !isLiveOutputBatching(t)) {
      writePTYChunk(id, t.term, xtermBytes, () => {
        if (t.autoScroll) t.term.scrollToBottom();
      });
    } else {
      // 非アクティブセッションは everAttached に関わらず pendingChunks に溜める。
      // 承認は端末の文字から作らない（Hub の記録から描く）ので、
      // xterm のライブ書き込みを非アクティブ中は止めてよい。
      // セッション切替時に attachTerminal → flushPending で一括 xterm 書き込みする
      // （溜まり分が上限を超えたら切替を待たず非表示のまま書き込む）。
      queuePendingTerminalChunk(id, xtermBytes);
    }
    // 承認は端末の文字から作らない（Hub の記録を approval-store.ts で受けて描く）。
    markCompactActivity(id, approvalTextChunk);
    // Codex 等 provider 別のピル内テキストを本文から抽出（Claude は既存ブロック抽出経路）。
    if (isActive) scheduleLiveStatusExtract(id);
    // chat_turn / chat_turns_snapshot は早期 return しないが、ここで早期処理する
    // ためのフックを別途下に置く。
    // 複数行ペースト送信後の確定 \r は、この出力が静止する（取り込み・再描画完了）まで遅延させる。
    // 出力が来るたび待機をリセットし、止まったら deferred-enter.ts が \r を 1 回だけ送る。
    notifyDeferredEnterOutput(id);
    // residue-sweep の張り付き判定も、出力静止（取り込み・応答完了）まで遅延させる。
    notifyResidueSweepOutput(id);

    // chatHistory: マーカー検出でターン境界を確定し AI 出力を commit する。
    // Shell session は chat history extraction の対象外。
    const sessionProvider = sessions.get(id)?.provider || '';
    if (isAIProvider(sessionProvider) && !isTranscriptBackedProvider(sessionProvider)) {
      if (hasMarker) {
        const parts = textChunk.split(CHAT_HISTORY_USER_TURN_MARKER);
        for (let i = 0; i < parts.length; i++) {
          if (parts[i]) chatHistoryAppendOutput(id, parts[i]);
          if (i < parts.length - 1) chatHistoryCommitOutputOrSeed(id);
        }
      } else if (textChunk) {
        chatHistoryAppendOutput(id, textChunk);
      }
    }
    return;
  }

  if (m.type === 'reattach_replay_done') {
    const id = Number(m.session_id || 0);
    if (!id) return;
    showReplayedTerminal(id);
    // 保留中の承認は replay では運ばず、Hub の記録（approval_state）として届く。
    return;
  }

  if (m.type === 'usage_stat') {
    handleUsageStatMessage(m);
    checkHandoffNotifyFromUsageStat(m);
    return;
  }

  // 残量の帯から依頼した引き継ぎメモの結果（子 plan:
  // plan_derived-session-launch_c4_handoff-routes.md 内部 C2）。
  if (m.type === 'handoff_note') {
    handleHandoffNoteMessage(m);
    return;
  }

  if (m.type === 'git_turn') {
    // Review Phase 2: the view module owns the completion card and caches the
    // compact event. Reload recovery uses /api/git-turns.
    try { window.dispatchEvent(new CustomEvent('many-git-turn', { detail: m })); } catch (_) {}
    return;
  }

  if (m.type === 'user_turn_started') {
    // 確定ユーザー入力が provider へ送達された（input_gate.go のライブ限定 broadcast）。
    // review-view.ts が前ターンの完了カードを自動消去する。ptyBuf リプレイの
    // ターン境界マーカーや State("running") と違い、リロード・再描画で誤発火しない。
    try { window.dispatchEvent(new CustomEvent('many-user-turn-started', { detail: { session_id: m.session_id, approval_source_epoch: m.approval_source_epoch } })); } catch (_) {}
    return;
  }

  if (m.type === 'approval_patterns_updated') {
    showToast(t('toast_approval_patterns_updated'));
    if (window.approvalPatternsUI && typeof window.approvalPatternsUI.onOfficialUpdated === 'function') {
      window.approvalPatternsUI.onOfficialUpdated(Array.isArray(m.providers) ? m.providers : []);
    }
    return;
  }

  if (m.type === 'provider_confirmation') {
    // 別の経路（CLI・AI）が AI CLI の追加・削除を頼んだ。反映せずに本人の確認を待っている。
    void checkProviderConfirmations();
    return;
  }

  if (m.type === 'providers_updated') {
    // AI CLI の登録が変わった（別のタブ・端末・API・CLI を含む）。新しいセッションの一覧と
    // 設定の一覧が、このイベントで Hub の登録を読み直す。お知らせは出さない。
    try { document.dispatchEvent(new CustomEvent(PROVIDERS_UPDATED_EVENT, { detail: providersUpdatedDetail(m) })); } catch (_) {}
    return;
  }

  if (m.type === 'binary_stale') {
    // 稼働中 Hub の exe がディスク上で差し替わった（= make build 済みだが未再起動）。
    // 常設バナーの描画は settings.ts が持つので CustomEvent で橋渡しする。
    // ページ読み込み時の /api/info と同じ関数を通るため、表示は 1 箇所に閉じたまま。
    try { window.dispatchEvent(new CustomEvent('many-binary-stale', { detail: { stale: !!m.binary_stale } })); } catch (_) {}
    return;
  }

  if (m.type === 'input_refused') {
    // 画面の印（Hub が出した UI cookie）を持たない画面からは、危険度の高い確認に答えられない
    // （Hub の websocket.rs）。押したボタンや打った文字は届いていない。
    showToast(t('toast_input_refused_proof', { id: m.session_id }));
    return;
  }

  if (m.type === 'input_deferred') {
    // Hub が入力を保留した。保留は後で自動で届くが、ユーザーには「今すぐは届いていない」
    // ことを理由つきで知らせる。reason が initial_prompt のときは wrapper は接続していて、
    // 最初の指示を送り終えるのを待っているだけ（2026-09-24 の #53 では、これを
    // 「wrapper 未接続」と誤って出していた）。
    const key = m.reason === 'initial_prompt' ? 'toast_input_deferred_initial' : 'toast_input_deferred';
    showToast(t(key, { id: m.session_id }));
    return;
  }

  if (m.type === 'pty_resize') {
    applyRemotePtyResize(m.session_id, m.cols, m.rows);
    return;
  }

  if (m.type === 'commit_msg_suggested' || m.type === 'commit_msg_error' || m.type === 'commit_msg_progress') {
    // Git タブ「Ask AI」の結果。該当する GitGraphView インスタンスが拾う。
    try { window.dispatchEvent(new CustomEvent('many-commit-msg', { detail: m })); } catch (_) {}
    return;
  }

  if (m.type === 'approval_marker_suppressed') {
    noteApprovalMarkerSuppressed(m.session_id, m.reason);
    return;
  }

  // Hub が持つ保留中の承認の記録（internal/hub/approval_record.go）。接続したときのまとめと、
  // 開く・閉じるの差分を画面側のストア（approval-store.ts）へ写す。描画はストアの購読者
  // （approval.ts の onApprovalStoreChanged）が行う。まとめは記録が変わらなくても、
  // 再接続で片付けたパネルを描き直すためにアクティブなセッションを描く。
  if (m.type === 'approval_snapshot') {
    // Hub は全セッションの履歴を送った後にこのまとめを送る。
    clearTerminalsWithoutReplay();
    applyApprovalSnapshot(Array.isArray(m.approval_snapshot) ? m.approval_snapshot : []);
    renderApprovalAfterSnapshot();
    return;
  }

  if (m.type === 'approval_state') {
    applyApprovalState(Number(m.session_id || 0), m.approval_state);
    return;
  }

  if (m.type === 'spawn_confirmation_requested') {
    // C3 (plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md): 要求の
    // 瞬間には出さない。ストアへ積んでサイドバーの印を更新し、その親が今まさに
    // アクティブなときだけダイアログを開く。UI 再接続直後の resend
    // （sendSnapshot からの再送）でも同じ型・同じ分岐を通る。
    noteSpawnConfirmationRequested(m);
    renderSessionList();
    if (activeSessionId === Number(m.session_id || 0)) {
      openNextSpawnConfirmationFor(Number(m.session_id || 0));
    }
    return;
  }

  if (m.type === 'spawn_confirmation_closed') {
    closeSpawnConfirmation(m);
    renderSessionList();
    return;
  }

  if (m.type === 'session_dismiss_refused') {
    // C5 (plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md): Hub 側の
    // hasPendingSpawnConfirmation ガードから返る想定の通知。フロント側の受け口だけ
    // 先に用意しておく（Hub 側の送信自体は本 C では未実装 — 備考参照）。
    showToast(t('toast_session_dismiss_blocked_pending_spawn'));
    return;
  }

  if (m.type === 'session_notice') {
    const sid = Number(m.session_id || 0);
    const reasonKey = m.reason ? `session_notice_${String(m.reason)}` : '';
    const translated = reasonKey ? t(reasonKey) : '';
    const detail = String(m.text || '').trim();
    const label = (translated && translated !== reasonKey) ? translated : (detail || t('card_notice_held_badge'));
    const full = sid > 0 ? `#${sid} ${label}` : label;
    if (sid > 0 && sessions.has(sid)) {
      const entry = sessions.get(sid);
      entry.last_notice = detail ? `${label}: ${detail}` : label;
      entry.last_notice_reason = String(m.reason || '');
      renderSessionList();
    }
    showToast(full);
    return;
  }

  if (m.type === 'auto_approval_applied') {
    const command = String(m.approval_summary?.command || '').trim();
    if (m.text === APPROVE_ALL_RULE_ID) {
      noteApproveAllApplied(Number(m.session_id) || 0, String(m.approval_sig || ''));
      showToast(t('approve_all_applied_toast', { command: command || `#${m.session_id}` }));
      return;
    }
    showToast(command ? `自動承認: ${command}` : 'ホワイトリストで自動承認しました');
    return;
  }

  if (m.type === 'approve_all_changed') {
    void refreshApproveAll();
    return;
  }

  if (m.type === 'session_history_reset') {
    if (m.session_id) resetLocalSessionHistory(m.session_id);
    else resetAllLocalSessionHistory();
    // 画面の記録を消しても、止まった会話のカードは Hub から取り直して残す。
    refreshSessionCards();
    showToast(t('session_history_reset_done'));
    return;
  }

  if (m.type === 'chat_turn' || m.type === 'chat_turns_snapshot') {
    handleChatTurnMessage(m);
    return;
  }

  if (m.type === 'workflow_progress') {
    if (Number.isFinite(m.session_id) && m.workflow_progress) {
      receiveWorkflowProgress(m.session_id, m.workflow_progress);
      updateCardLiveInfo(m.session_id);
    }
    return;
  }

  // サブエージェントの木（子 plan: plan_subagent-tree-popup_c5_web-popup.md
  // 内部 C1 が保持・C2 がチップ・ポップアップへの描画）。保持した直後に
  // receiveSubagentTree で即時再描画する（800ms の poll を待たせない。
  // receiveWorkflowProgress と同じ扱い）。空の木は setSubagentTree 側で
  // 保持分のクリアとして扱う。
  if (m.type === 'subagent_tree') {
    if (Number.isFinite(m.session_id)) {
      if (m.subagent_tree) setSubagentTree(m.session_id, m.subagent_tree);
      else removeSubagentTree(m.session_id);
      receiveSubagentTree(m.session_id);
    }
    return;
  }

  // 端末は今見ているセッションの今の画面しか映さないため、**見ていないセッション**の
  // 完了を知る経路はここだけになる。Hub は通知設定と無関係に broadcast してくるので、
  // 外部通知を切っている利用者でもライブ帯とカードには出る。
  if (m.type === 'done_summary') {
    if (Number.isFinite(m.session_id) && m.done_summary) {
      setDoneSummary(m.session_id, m.done_summary);
      updateCardLiveInfo(m.session_id);
      if (m.session_id === activeSessionId) syncLiveStatusDomForActive();
    }
    return;
  }

  // 画面なし実行の進み。Hub が持つ同じスナップショットを置き換える（足し込まない）。
  if (m.type === 'headless_progress') {
    const session = sessions.get(Number(m.session_id));
    if (!session || !isHeadlessSession(session)) return;
    const progress = receiveHeadlessProgress(m.headless_progress, session.headless_progress);
    if (progress) { session.headless_progress = progress; refreshHeadlessProgress(); }
    return;
  }

  if (m.type === 'session_spawn_correlated') {
    noteSpawnCorrelation({ client_request_id: String(m.client_request_id || ''), session_id: Number(m.session_id),
      started_at: String(m.started_at || ''), hub_instance: String(m.hub_instance || '') }, Array.from(sessions.values()));
    renderSessionList();
    // A delayed correlation can change the visible bucket after the update render.
    (window as any).renderMobileSessionDrawer?.();
    return;
  }

  if (m.type === 'snapshot') {
    let arr;
    try {
      arr = typeof m.sessions === 'string' ? JSON.parse(m.sessions) : m.sessions;
    } catch (_) {
      return;
    }
    // Hub 再起動検出: インスタンス ID が前回接続時と異なる場合、snapshot 適用前に
    // 旧 live session ID キーのローカル状態を破棄する（別セッションへの履歴混入防止）
    const inst = typeof m.hub_instance === 'string' ? m.hub_instance : '';
    const hubRestarted = !!inst && !!_hubInstance && inst !== _hubInstance;
    if (hubRestarted) purgeLocalStateForHubRestart();
    if (inst) _hubInstance = inst;
    // 承認の畳み状態は Hub の起動ごとに分ける（セッション番号が振り直されるため）。
    // Hub はこの snapshot の後に approval_snapshot を送るので、まとめの適用より先に渡る。
    if (inst) setApprovalFoldScope(inst);
    setHeadlessConnected(true);
    (arr || []).forEach(s => {
      // 画面なしの実行は終わった後も最後の進み（費用・ターン）を見せるため、すぐには閉じない。
      if (s.state === 'completed' && !isHeadlessSession(s)) {
        requestSessionDismiss(s.id);
        return;
      }
      if (isHeadlessSession(s)) {
        s.headless_progress = receiveHeadlessProgress(s.headless_progress);
        if (s.state === 'completed') scheduleDeadSessionDismiss(s.id);
      }
		// snapshot は activity を入れ子で返す。差分更新と同じ読み出し口に揃える。
		if (s.activity) {
			s.output_idle = s.activity.output_idle;
			s.workflow_active = s.activity.workflow_active;
			s.awaiting_user = s.activity.awaiting_user;
			s.awaiting_approval = s.activity.awaiting_approval;
		}
      s.project = deriveProjectKeyFromCwd(s.cwd);
      sessions.set(s.id, s);
      addToSessionOrder(s.id);
    });
    noteSpawnSnapshot(inst, Array.from(sessions.values()));
    document.dispatchEvent(new Event('session-usage-target-changed'));
    // The full snapshot is the first safe point to discard saved placements
    // for sessions that no longer exist. During reconnect, the map can be
    // temporarily empty while the old layout is still valid.
    window.multiPaneManager?.reconcileSessionsAfterSnapshot?.(arr || []);
    document.getElementById('summary').textContent = t('connected') || '接続済み';
    // 旧ピン留めの 1 回きりの変換。snapshot が入った直後（＝全セッションが揃った時点）に走らせる。
    migratePinnedSessionsOnce();
    const wasHeld = releaseReconnectHold();
    renderSessionList();
    // 今の一覧が揃ったので、止まった会話のカードを取り直して重なり（live_session_id）を合わせる。
    refreshSessionCards();
    if (_pendingOpenSessionId && sessions.has(_pendingOpenSessionId)) {
      const id = _pendingOpenSessionId;
      _pendingOpenSessionId = 0;
      const reconnectRestore = pendingOpenFromReconnect;
      pendingOpenFromReconnect = false;
      // 切れた時点で選択は外れているので、入力欄の書きかけは誰の物とも記録されていない。開き直すと
      // 保存済みの入力で上書きされて消えるため、同じセッションの書きかけとして先に控える。
      // Hub が起動し直した後は番号が別のセッションを指すことがあるので、引き継がない。
      if (_draftSessionId && !hubRestarted) saveInputStateFor(_draftSessionId);
      if (reconnectRestore) preserveSessionListSelection(() => activateSession(id));
      else activateSession(id);
    }
    _draftSessionId = 0;
    if (wasHeld) clearHeldScreenWithoutSession();
    checkApprovalOnStartup();
    syncElapsedTimer();
  } else if (m.type === 'session_update') {
    if (m.state === 'completed' && !isHeadlessSession(m) && !isHeadlessSession(sessions.get(m.session_id))) {
      requestSessionDismiss(m.session_id);
      removeLocalSession(m.session_id);
      return;
    }
    const isNew = !sessions.has(m.session_id);
    const cur: any = sessions.get(m.session_id) || { id: m.session_id };
    const beforeLayout = sessionLayoutSnapshot(cur);
    if (m.provider)        cur.provider        = m.provider;
    if (m.display_name)    cur.display_name    = m.display_name;
    if (m.cwd)            { cur.cwd = m.cwd; cur.project = deriveProjectKeyFromCwd(m.cwd); }
    if (m.branch !== undefined) cur.branch      = m.branch;
    // project_id は omitempty で送られるので、未指定なら既存値を保つ（branch と同じ規約）。
    if (m.project_id !== undefined) cur.project_id = m.project_id;
    if (m.label !== undefined) cur.label       = m.label;
    // launch_label は register 時に固定される起動時ラベル（照合用・子 plan:
    // plan_session-card-label-edit.md C1）。omitempty で送られるので、未指定なら
    // 既存値を保つ（branch / project_id と同じ規約）。
    if (m.launch_label !== undefined) cur.launch_label = m.launch_label;
	if (m.session_meta) {
	  cur.label = m.session_meta.label;
	  cur.pinned = m.session_meta.pinned;
	  cur.color = m.session_meta.color;
	  cur.note = m.session_meta.note;
	  cur.auto_title = m.session_meta.auto_title;
	  // 子 plan: plan_session-card-label-edit.md C2 — カード右クリックの改名は
	  // handleSessionMeta が state を変えないまま session_meta だけで届くため、
	  // 下の状態記号の更新（refreshSlotBadge 経路）を通らない。Grid ペイン見出し
	  // （multi-pane）と別窓 Grid（detached-grid）の ph-dir をここで直接書き換える。
	  // pane-placement-menu.ts の slotTitle() は開くたびに live の session.label を
	  // 読むので、こちらは手当て不要（同じ session オブジェクト参照を見ている）。
	  const mpMgr = window.multiPaneManager;
	  if (mpMgr && typeof mpMgr.updateSlotLabel === 'function') {
	    mpMgr.updateSlotLabel(m.session_id, cur.label || cur.cwd || '', cur.cwd || '');
	  }
	  const dgMgrForLabel = window.detachedGridManager;
	  if (dgMgrForLabel && typeof dgMgrForLabel.onSessionsUpdated === 'function') {
	    dgMgrForLabel.onSessionsUpdated();
	  }
	}
    if (m.shell)           cur.shell           = m.shell;
    const prevState = cur.state;
    const prevAwaiting = !!cur.awaiting_approval;
    if (m.state) {
      // 子 plan (plan_ux-notify-palette-review_c1_notify.md): running → standby
      // （作業終了）を検知して通知する。isNew（新規登録）のセッションは直前の状態を
      // 実測できないため観測に渡さない — cur.state への代入自体はこの下で行うので、
      // 次回以降の session_update からは正しく遷移を追える。
      if (!isNew) {
        const now = Date.now();
        // 見ていないセッションが作業を終えて止まったら「新しく止まった」印を付ける。タブの数字と
        // カードの黄色い●になり、そのセッションを開くと消える。ベルや通知設定とは独立で、
        // 通知より短い作業も拾う（turn-end-notify-store.ts の STOPPED_MARK_MIN_WORK_MS）。
        if (observeStoppedMarkCandidate(m.session_id, cur.state, m.state, now) &&
            !isSessionCurrentlyViewed(m.session_id)) {
          noteSessionListTurnEnd(m.session_id);
        }
        const isCandidate = observeTurnEndCandidate(m.session_id, cur.state, m.state, now);
        if (isCandidate) {
          const decision = shouldNotifyTurnEnd(
            isCandidate,
            isTurnEndBellOff(m.session_id),
            isSessionCurrentlyViewed(m.session_id),
            isTurnEndNotifyEnabled(),
          );
          if (decision) {
            playNotificationSound();
            showDesktopTurnEndNotification(m.session_id, turnEndRunningStartedAt(m.session_id));
          }
        }
      }
      cur.state = m.state;
    }
		if (m.activity) {
			cur.output_idle = m.activity.output_idle;
			cur.workflow_active = m.activity.workflow_active;
			cur.awaiting_user = m.activity.awaiting_user;
			cur.awaiting_approval = m.activity.awaiting_approval;
		}
		if (m.output_idle !== undefined) cur.output_idle = m.output_idle;
		if (m.workflow_active !== undefined) cur.workflow_active = m.workflow_active;
		if (m.awaiting_user !== undefined) cur.awaiting_user = m.awaiting_user;
		if (m.awaiting_approval !== undefined) cur.awaiting_approval = m.awaiting_approval;
    if (m.last_output_at)  cur.last_output_at  = m.last_output_at;
    if (m.transcript_grew_at) cur.transcript_grew_at = m.transcript_grew_at;
    if (m.started_at)      cur.started_at      = m.started_at;
    if (m.first_message)   cur.first_message   = m.first_message;
    if (m.last_message)    cur.last_message    = m.last_message;
    if (m.log_path)        cur.log_path        = m.log_path;
    if (m.jsonl_path)      cur.jsonl_path      = m.jsonl_path;
    if (m.model !== undefined) cur.model       = m.model;
    if (m.effort !== undefined) cur.effort      = m.effort;
    // 起動時の権限モードと実行モード。register 直後の announce で 1 度だけ届く値なので、
    // ここで拾わないとカードのチップ・見出しの実行モード・入力欄の無効化が再接続
    // （snapshot）まで効かない。取り込む項目の一覧は session-launch-declaration.ts。
    mergeLaunchDeclaration(cur, m);
    if (m.route !== undefined) cur.route       = m.route;
    if (m.parent_session_id !== undefined) cur.parent_session_id = m.parent_session_id;
    if (m.handoff_from !== undefined) cur.handoff_from = m.handoff_from;
    if (m.role !== undefined) cur.role = m.role;
    if (m.auto !== undefined) cur.auto = m.auto;
    if (m.depth !== undefined) cur.depth = m.depth;
    if (m.orchestration_id !== undefined) cur.orchestration_id = m.orchestration_id;
	if (m.board_path !== undefined) cur.board_path = m.board_path;
	if (m.worktree_branch !== undefined) cur.worktree_branch = m.worktree_branch;
	if (m.board_notify_pending !== undefined) {
		cur.board_notify_pending = m.board_notify_pending;
	}
	if (cur.last_notice) {
		const terminal = cur.state === 'completed' || cur.state === 'error' || cur.state === 'disconnected' || cur.state === 'done' || cur.state === 'timeout' || cur.state === 'dismissed';
		const isStartFailure = cur.last_notice_reason === 'child_start_input_failed';
		const clearStartFailure = isStartFailure && prevState === 'running' && cur.state === 'standby';
		const clearHeldNotice = !isStartFailure
			&& !cur.awaiting_approval
			&& !cur.board_notify_pending
			&& (prevAwaiting || m.board_notify_pending === false || cur.state === 'standby');
		if (terminal || clearStartFailure || clearHeldNotice) {
			cur.last_notice = '';
			cur.last_notice_reason = '';
		}
	}
	if (m.relays !== undefined) cur.relays = m.relays;
	if (m.cross_session_messages !== undefined) cur.cross_session_messages = m.cross_session_messages;
    // subscription profile は Go 側 proto の短い名前（subscription_id / _name）で届き、
    // snapshot は session 構造体の名前（subscription_profile_id / _name）で届く。
    // カード側は snapshot 名で読むので、ここで揃えておく。
    const previousSubscriptionID = cur.subscription_profile_id;
    if (m.subscription_id !== undefined) cur.subscription_profile_id = m.subscription_id;
    if (m.subscription_name !== undefined) cur.subscription_profile_name = m.subscription_name;
    // C3: git 変更状況は git_checked=true のメッセージでのみ更新する
    // （通常の session_update では 0 を omitempty で送らないため、ここで上書きしない）。
    if (m.git_checked) {
      cur.git_files   = m.git_files   ?? 0;
      cur.git_added   = m.git_added   ?? 0;
      cur.git_deleted = m.git_deleted ?? 0;
    }
    sessions.set(m.session_id, cur);
    noteSpawnSessions(Array.from(sessions.values()));
    if (m.session_id === activeSessionId && previousSubscriptionID !== cur.subscription_profile_id) {
      document.dispatchEvent(new Event('session-usage-target-changed'));
    }
    // 実行中⇄アイドルの遷移をアクティブセッションの入力欄／送信ボタンへ反映する
	if (m.state && m.session_id === activeSessionId) { updateInputAffordance(); syncLiveStatusDomForActive(); }
	if (m.relays !== undefined || m.cross_session_messages !== undefined || m.board_path !== undefined) window.renderOrchestrationDashboard?.();
    if (!isNew && beforeLayout === sessionLayoutSnapshot(cur) && (m.state || m.last_output_at)) {
      fastRenderSessionId = m.session_id;
    }
    // C4: セッションの状態変化をペイン見出しの状態記号に反映する。
    // 記号はカードと同じ規則（stateActivityDecoration）で描くので、state の値が変わった
    // ときだけでなく、承認待ち・入力待ち・処理中の印（activity / awaiting_* /
    // workflow_active）だけが変わったときも描き直す。
    const paneBadgeChanged = !!(m.state || m.activity || m.awaiting_user !== undefined
      || m.awaiting_approval !== undefined || m.workflow_active !== undefined);
    if (paneBadgeChanged) {
      const mgr = window.multiPaneManager;
      if (mgr && typeof mgr.refreshSlotBadge === 'function') {
        mgr.refreshSlotBadge(m.session_id);
      }
    }
    // C1: detached-grid モード: バッジ更新 + セッション追加時に再描画
    const dgMgr = window.detachedGridManager;
    if (dgMgr) {
      if (paneBadgeChanged && typeof dgMgr.refreshSlotBadge === 'function') {
        dgMgr.refreshSlotBadge(m.session_id);
      }
      if (m.state && isNew && typeof dgMgr.onSessionsUpdated === 'function') {
        dgMgr.onSessionsUpdated();
      }
    }
    // C5: 新規セッションは非★グループ末尾（forceToFront=false）
    // 既存セッションの再登録（isNew=false）は位置を変えない
    addToSessionOrder(m.session_id, false);
    // 新しく登録されたセッションが止まったカードの続き（［続ける］）なら、そのカードは Hub の一覧から
    // 外れる。取り直して、続きの新しいカードと 2 枚にならないようにする。
    if (isNew) refreshSessionCards();
    if (isNew && pendingAutoSwitch) {
      set_pendingAutoSwitch(false);
      activateSession(m.session_id);
    }
  } else if (m.type === 'session_end') {
    // 画面なしの実行はペインの置き場所とカードを残し、終わった時点の進みを見せ続ける。
    const headless = isHeadlessSession(sessions.get(m.session_id));
    if (!headless) window.multiPaneManager?.onSessionEnded?.(m.session_id);
    // commit の途中で終わったセッションは index.lock を残す。Hub が調べた後に一覧を取る。
    scheduleGitLockCheck();
    if ((m.state || 'disconnected') === 'completed' && !headless) {
      requestSessionDismiss(m.session_id);
      removeLocalSession(m.session_id);
      return;
    }
    const s = sessions.get(m.session_id);
    if (s) {
      s.state = m.state || 'disconnected';
      if (m.reason) s.end_reason = m.reason;
    }
    if (m.session_id === activeSessionId) { updateInputAffordance(); syncLiveStatusDomForActive(); }
    // 保留中の承認は Hub がセッション終了で閉じ、approval_state で届く（approval-store.ts）。
    clearApprovalMarkerSuppressed(m.session_id);
    removeApprovalAutoSwitchTarget(m.session_id);
    maybeAutoSwitchToNextApproval();
    // 画面なしで完了した実行も、ほかの終わったセッションと同じく翌日には片付ける。
    // 続きから開けるカードがある物は、scheduleDeadSessionDismiss の中で片付けずに残す。
    const deadStates = headless ? ['completed', 'error', 'disconnected'] : ['error', 'disconnected'];
    if (deadStates.includes(m.state)) scheduleDeadSessionDismiss(m.session_id);
    // 止まった物は Hub のデータベースではカードになる。取り直して、× のカードと結ぶ
    // （live_session_id）。
    refreshSessionCards();
  } else if (m.type === 'session_removed') {
    removeLocalSession(m.session_id);
    removeUsageCacheEntry(m.session_id);
    removeWorkflowSnapshot(m.session_id);
    dropDoneSummary(m.session_id);
    // Hub の手元から外れた止まった物は、カードとして「最近の会話」へ移る（× で外した物は戻らない）。
    refreshSessionCards();
  }

  if (fastRenderSessionId !== null && renderSessionStateUpdate(fastRenderSessionId)) return;
  render();
  }; // end _ws.onmessage
} // end _openWs

document.getElementById('reconnect-btn').addEventListener('click', async () => {
  const btn = document.getElementById('reconnect-btn') as HTMLButtonElement;
  btn.disabled = true;
  btn.textContent = t('reconnect_checking') || '確認中...';
  try {
    // 読み込み直すと、そのとき同じポートで待ち受ける相手が返すページがタブの中の token を
    // 読める。相手が本物の Hub と確かめられたときだけ読み込み直す（K06）。
    resetHubProof();
    const proof = await ensureHubVerified();
    if (proof.outcome === 'unreachable') throw proof.error;
    if (proof.outcome === 'no-token') {
      // 確かめる秘密が無い。今までどおり、トークン不要の疎通確認（401でも「Hub起動中」と判断）。
      await fetch('/', { signal: AbortSignal.timeout(2000) });
    } else if (proof.outcome !== 'verified') {
      btn.textContent = '↺ ' + (t('reconnect') || '再接続');
      btn.disabled = false;
      document.getElementById('summary').textContent = t('hub_proof_failed');
      return;
    }
    location.reload();
  } catch (_) {
    btn.textContent = '↺ ' + (t('reconnect') || '再接続');
    btn.disabled = false;
    document.getElementById('summary').textContent = t('hub_stopped') || 'Hub停止中 — many-ai-cli serve で再起動してください';
  }
});

// WS 初回接続
_connectWs();
