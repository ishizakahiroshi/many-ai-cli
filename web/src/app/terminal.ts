// --- ESM imports (generated) ---
import { cleanCopiedText, cleanOneLineText, showToast } from './util.js';
import { sessionStartups, terminalHasVisibleContent } from './session-startup.js';
import { mountTerminalStartup } from './session-startup-view.js';
import { detachedTabName, isDetachedTabView } from './detached-view-mode.js';
import { t as ti18n } from '../i18n.js';
import { FONTSIZE_MAP, STORAGE_FONTSIZE_KEY } from './user-prefs.js';
import { currentXtermMinimumContrastRatio, currentXtermTheme } from './theme-tokens.js';
import { activeSessionId, sessions, terminals } from './state.js';
import { restoreTerminalView, terminalViewFollows } from './session-view-position.js';
import { isApprovalPending } from './approval-store.js';
import { autoExpand, inputEl, sendQuickCommand, sendText, updateInputClearButton } from '../app.js';
import { resolveTerminalPathCandidate, scheduleHidePathPopup, showPathPopup } from './path-links.js';
import { remoteFetchMenuItems } from './attachments.js';
import {
  ABS_UNIX_PATH_RE,
  ABS_WIN_PATH_RE,
  REL_PATH_RE,
  boundedRowGetter,
  continuationIndentLength,
  expandLogicalPathLine,
  isLikelyRelPath,
  isTerminalPathStartBoundary,
  trimShortRowTail,
  trimTerminalPathCandidate,
  type PathWrapRow,
} from './path-detect.js';
import { findUrlCandidates, looksLikeLinkWrapContinuation } from './url-detect.js';
import { showUrlPopup } from './url-links.js';
import { ws } from './ws-client.js';
import { probe, probeSpan } from '../debug/probe.js';
import { handleCrunchLinkClick } from './expand-popup.js';
import { addPromptTemplate } from './prompt-templates.js';
import { refreshHistoryViewerTheme, resetHistoryViewerForSessionChange, updateHistoryHint } from './history-viewer.js';
import { isGrokChatViewerOpen, openGrokChatViewer, resetGrokChatViewerForSessionChange } from './grok-chat-viewer.js';
import { hubMarkerBytePatterns, hubMarkerEndBytes, hubDoneMarkerOpen, hubDoneMarkerClose, bytesStartWith, isPossiblePrefix, filterHubMarkersPure } from './hub-marker-filter.js';
import { altScreenEnterSeq, altScreenExitSeq, filterCursorHideBlocksPure, hideCursorSeq, shouldBypassCursorHideFilterForProvider, showCursorSeq } from './cursor-hide-filter.js';
import { filterBareCarriageReturnPure } from './cr-erase-filter.js';
import { encodeWheelSeq, initialMouseModeTrackerState, isX10CoordinateSafe, scanMouseModePure, type WheelEncoding } from './mouse-mode-tracker.js';
import { extractCodexLiveStatusFromLines, extractCopilotLiveStatusFromLines, extractCursorAgentLiveStatusFromLines } from './live-status.js';
import { doneSummaryDisplayText, doneSummaryKindSuffix, getDoneSummary } from './done-summary.js';
import { altScrollNotchesUp, beginAltScrollNotch, cancelAltScrollNotch, confirmAltScrollNotch, ensureAltScrollRail, hasPendingAltScrollNotch, requestEdge, requestNotches, stepNotches, updateAltScrollRail } from './alt-scroll-rail-view.js';
import { altDragSelectionText, ensureAltDragSelect } from './alt-drag-select-view.js';
import {
  resolveTerminalHistoryStrategy,
  terminalHistoryCapabilitiesForProvider,
  type TerminalBufferType,
  type TerminalHistoryCapabilities,
  type TerminalHistoryStrategy,
  type TerminalScreenSnapshot,
} from './terminal-history-strategy.js';
import { formatLongprocDuration, longprocBadgeClass, longprocStatus } from './longproc.js';
import { hasActiveHubWorkflow } from './workflow-store.js';
// 帯の状態記号は独自に作らず、サイドバーのカード・セッション帯（タブ）と同じものを借りる。
// 同じセッションの同じ状態が画面内で 2 通りの形・色に見えないようにするため、意味づけの
// 正本（stateActivityDecoration）と形の正本（stateIconSvgHtml）はどちらも session-list.ts。
import { stateActivityDecoration, stateIconSvgHtml } from './session-list.js';
export { hubMarkerBytePatterns, hubMarkerEndBytes, hubDoneMarkerOpen, hubDoneMarkerClose, bytesStartWith } from './hub-marker-filter.js';

// Claude Code の折りたたみマーカー: "… +23 lines (ctrl+o to expand)"。
// サブエージェント実行行・ツール要約行は "+N lines" 無しで "(ctrl+o to expand)" 単独で
// 出るため（例: "Done (5 tool uses · 43.9k tokens · 32s)" 直下、"Read 2 files (ctrl+o to expand)"）、
// プレフィックスはオプションにして単独マーカーも拾う。
const CRUNCH_LINK_RE = /(?:[…\.]{1,3}\s*\+\d+\s*lines?\s*)?\(ctrl\+o to expand\)/gi;

// Extracted from app.js. Keep classic-script global scope; no module wrapper.

// ---- xterm.js 管理 ----

// 旧 app.js 時代は 5000 行、モジュール分割時に 2000 行へ縮んでいた。
// 長時間セッションで過去ターンが押し出される苦情を受けて 10000 行へ拡大。
// それ以前の出力は過去ログビューア（history-viewer.ts）で生ログから遡る。
export const TERMINAL_SCROLLBACK_LINES = 10000;
// 非アクティブセッションの未描画 PTY chunk をこの量まで溜め、超えたら非表示のまま
// xterm へ書き込む。長時間放置後のセッション切替で一括 write が肥大化して UI を
// 詰まらせないための上限で、超過分を捨てる上限ではない（捨てると差分描画の TUI が壊れる）。
export const TERMINAL_PENDING_MAX_BYTES = 100 * 1024;
export const TERMINAL_WRITE_FLUSH_WATCHDOG_MS = 5000;
// resize（SIGWINCH）直後は TUI（Codex 等）がトランスクリプト全体を再描画する。
// このバーストをライブ描画すると全文が上から下へ流れて見えるため、resize 後の
// 一定時間は出力を pendingChunks に溜めて 1 回の write で一括描画する。
export const LIVE_BATCH_AFTER_RESIZE_MS = 400;
// 一括描画バッファの上限。全画面再描画は数百 KB になるため通常の
// TERMINAL_PENDING_MAX_BYTES より大きく取る。先頭チャンク（カーソルホーム等の
// 制御列）を捨てると描画が崩れるので、超過時はトリムせず即時 flush する。
export const LIVE_BATCH_MAX_BYTES = 4 * 1024 * 1024;
// A hidden/mobile terminal must not create an unbounded rAF chain while its
// parent remains zero-sized. A later attach starts a fresh bounded attempt.
export const TERMINAL_LAYOUT_READY_MAX_FRAMES = 120;

// セッション横断検索（P-11）から、現在の xterm scrollback に残っている一致行へ
// 移動する。検索結果は保存済みメッセージ単位なので厳密な物理行番号を持たない。
// ここで表示バッファを逆順に走査すれば、通常は最新の該当出力へ戻れる。
export function scrollTerminalToSearchMatch(sessionID: number, query: string): boolean {
  const term = terminals.get(sessionID)?.term;
  const needle = String(query || '').trim().toLocaleLowerCase();
  if (!term || !needle) return false;
  const buffer = term.buffer?.active;
  if (!buffer || buffer.type === 'alternate') return false;
  for (let line = buffer.length - 1; line >= 0; line--) {
    const text = buffer.getLine(line)?.translateToString(true) || '';
    if (!text.toLocaleLowerCase().includes(needle)) continue;
    try {
      term.scrollToLine(line);
      // xterm の選択色を短時間だけ使い、対応行を見失わないようにする。
      term.select(0, line, Math.max(1, Math.min(text.length, term.cols || text.length)));
      window.setTimeout(() => {
        try { term.clearSelection(); } catch (_) {}
      }, 1800);
    } catch (_) { /* scroll API 非対応時は下の成功扱いを避ける */
      return false;
    }
    return true;
  }
  return false;
}

async function copyTerminalSelectionText(text, opts: any = {}) {
  const cleaned = opts.oneLine ? cleanOneLineText(text) : cleanCopiedText(text);
  if (!cleaned) return;
  await navigator.clipboard.writeText(cleaned);
  showToast(ti18n('copied_to_clipboard'), opts.anchor);
}

// 選択範囲をクリップボード経由ではなく入力欄へ直接追記する。
// コピー → 貼り付けだと複数行は「Pasted text」添付になってしまうため、
// 添付化を避けて本文として入力したいケース向け。
function addSelectionToInput(text, opts: any = {}) {
  const cleaned = cleanCopiedText(text);
  if (!cleaned) return;
  inputEl.value = inputEl.value ? inputEl.value + '\n' + cleaned : cleaned;
  autoExpand({ suppressPtyResize: true });
  updateInputClearButton();
  inputEl.focus();
  showToast(ti18n('added_to_input'), opts.anchor);
}

function sendSelectionDirect(text, opts: any = {}) {
  const cleaned = cleanCopiedText(text);
  if (!cleaned) return;
  const sessionId = opts.sessionId ?? activeSessionId;
  if (sessionId == null) return;
  sendQuickCommand(sessionId, cleaned);
  showToast(ti18n('term_ctx_sent'), opts.anchor);
}

// モーダル/オーバーレイ表示中は、ターミナル上でのホイール操作を xterm に処理させない。
// overscroll-behavior はスクロールコンテナのチェーンしか止められず、モーダルの非スクロール領域
// （タイトルバー・余白・背景）でのホイールは xterm が拾って背後の端末がスクロールしてしまう。
// xterm 側でホイールを無視させることで、どの経路で来ても背後の端末が動かないようにする。
// 対象は id ではなく共通クラス `.aac-wheel-overlay` で識別する。
// id の allowlist に個別登録する方式は、モーダルを新設するたびに登録を忘れて同じ不具合
// （モーダル上でホイールが効かず背後の端末が動く）を踏み続けたため 2026-08-27 に廃止した
// （docs/local/plan_overlay-wheel-scroll-exclusion-audit.md 案B）。
// 新しいオーバーレイを足すときは、その要素へ `aac-wheel-overlay` を付けるだけでよい。
//
// 付ける対象: 表示中は画面全体のホイールを端末へ渡したくない要素
//   （inset:0 の背景マスクを持つモーダル、および従来 allowlist にあったパネル/ピッカー）。
// 付けない対象: 端末の上に重なるだけで背景を覆わないポップオーバー
//   （Usage ドロップダウン・コストポップオーバー・ref ドロップダウン等）。
//   こちらは画面全体を止めると端末が操作できなくなるので、target ベースの
//   `data-wheel-native`（isWheelTargetExcluded）で自分の上のホイールだけを除外する。
function isModalOverlayOpen() {
  for (const el of document.querySelectorAll<HTMLElement>('.aac-wheel-overlay')) {
    if (el.hidden) continue;
    if (getComputedStyle(el).display === 'none') continue;
    return true;
  }
  return false;
}

// 端末 1 行の高さ（文字サイズに対する倍率）。xterm の lineHeight オプションがこれ。
// セッション帯（session-strip.ts）の既定の高さもこの値から導く＝端末と帯で別々の
// 固定 px を持たない。
export const TERMINAL_LINE_HEIGHT = 1.35;

export function refreshTerminalThemes(): void {
  const theme = currentXtermTheme();
  const minimumContrastRatio = currentXtermMinimumContrastRatio();
  terminals.forEach((entry) => {
    entry.term.options.theme = theme;
    entry.term.options.minimumContrastRatio = minimumContrastRatio;
  });
  // 開いたままの履歴ビューアも同じ配色へ追従させる。
  refreshHistoryViewerTheme();
}

export function ensureTerminal(id) {
  if (terminals.has(id)) return;
  const provider = sessions.get(id)?.provider;
  const term = new Terminal({
    cursorBlink: false,
    scrollback: TERMINAL_SCROLLBACK_LINES,
    // xterm はセル幅ベースで描画するため、絵文字フォント混在でグリフが巨大化/崩れする環境がある。
    // 端末領域は等幅フォントのみを使い、見た目の安定性を優先する。
    // 丸数字・ローマ数字（East Asian Ambiguous 幅）は "MS Gothic" 等の全角グリフで描き、
    // xterm 側の wcwidth を width=2 に上書きして 2 セル枠へ収める（下の unicode 設定を参照）。
    fontFamily: '"MS Gothic", "BIZ UDGothic", "BIZ UDゴシック", "Segoe UI Symbol", "Cascadia Mono", "Cascadia Code", Consolas, "Courier New", monospace',
    fontSize: FONTSIZE_MAP[localStorage.getItem(STORAGE_FONTSIZE_KEY)] || 13,
    // 一部フォントで大文字上端がクリップされるため、行高を少し広げて回避する。
    // さらに Claude Code TUI の進捗バー（1行ぶんの高さで描かれる黒帯）が細く見える問題の緩和も兼ねる。
    lineHeight: TERMINAL_LINE_HEIGHT,
    windowsPty: { backend: 'conpty' },
    // cursor を背景色と同色にしてブロックカーソルを不可視化する。
    // 'transparent' はブラウザ実装によって輪郭線だけ □ として描画されることがある。
    // xterm 6.0 のオーバーレイスクロールバー（.xterm-scrollable-element > .scrollbar > .slider）は
    // 色を theme から取り、未指定なら「前景色の不透明度 20%」が既定になる（暗背景ではほぼ見えない）。
    // 5.x 世代まで terminal.css が .xterm-viewport::-webkit-scrollbar で描いていた紫を theme 側で再現する。
    // 常時表示（Auto のフェードアウト抑止）は terminal.css の .scrollbar.invisible 上書きが担当。
    theme: currentXtermTheme(),
    // ライト配色で CLI が薄く出した文字（dim・プレースホルダ）が読めなくなるのを補正する。
    // 暗い配色では xterm 既定（1・補正なし）のまま。
    minimumContrastRatio: currentXtermMinimumContrastRatio(),
    disableStdin: true,
    allowProposedApi: true,
    // CLI が OSC 8 のハイパーリンクで出した URL も、画面上の URL と同じメニューで開く
    //（未指定だと xterm 既定の window.confirm が出る）。http(s) 以外は xterm が渡してこない。
    linkHandler: {
      activate(event, uri) {
        event.preventDefault();
        event.stopPropagation();
        showUrlPopup(uri, event.clientX, event.clientY);
      },
      leave() {
        scheduleHidePathPopup();
      },
    },
  });
  term.attachCustomKeyEventHandler((event) => {
    if (event.type !== 'keydown') return true;
    if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'c') return true;
    if (!term.hasSelection()) return true;
    copyTerminalSelectionText(altDragSelectionText(id, term)).catch(() => {});
    return false;
  });
  // モーダル表示中はホイールで背後の端末がスクロールしないよう、xterm にホイールを無視させる。
  // vendored xterm には attachCustomWheelEventHandler が存在しないビルドがあるため存在確認必須
  //（存在しないまま呼ぶと ensureTerminal が毎回 TypeError → terminals 未登録 →
  //  ターミナルが一切描画されず、activateSession も途中で死ぬ）。
  // 無い場合は whenLayoutReady 側の capture リスナーで同等の抑止を行う。
  if (typeof term.attachCustomWheelEventHandler === 'function') {
    term.attachCustomWheelEventHandler(() => !isModalOverlayOpen());
  }
  // マウストラッキング (DECSET 9/1000/1002/1003) を常時無効化する。
  // disableStdin:true のため xterm はマウスレポートを PTY へ送れず tracking ON の利点が無い一方、
  // xterm は tracking ON 中はドラッグ選択を無効化する（Shift 押下時のみ選択可になる）。
  // SSH 経由の Copilot CLI / cursor-agent 等の TUI が tracking を有効化すると
  // テキスト選択・コピーができなくなるため、parse 完了ごとに検出してローカルでリセットする。
  // （Windows ローカルは ConPTY が DECSET を吸収するため元々発生しない。
  //   リセットの write が再度 onWriteParsed を発火するが、mode が 'none' になるためループしない）
  term.onWriteParsed(() => {
    try {
      if (term.modes.mouseTrackingMode !== 'none') {
        term.write('\x1b[?9l\x1b[?1000l\x1b[?1002l\x1b[?1003l');
      }
    } catch (_) { /* modes 未対応ビルドでも選択以外の動作は維持 */ }
  });
  const fitAddon = new FitAddon.FitAddon();
  term.loadAddon(fitAddon);
  // URL・パス・折りたたみマーカーのリンクは、この 1 つの provider で検出する。
  // URL は以前 xterm-addon-web-links に任せていたが、あちらは xterm が自動で折り返した行しか
  // つながず（CLI が改行を入れて割った URL は途中までしかリンクにならない）、URL の直後に続く
  // 日本語までリンクに含めていた。判定は url-detect.ts に寄せてある。
  term.registerLinkProvider({
    provideLinks(y, callback) {
      const finishProbe = probeSpan('ui.freeze', () => ({ phase: 'terminal.links' }));
      // Stage boundaries inside the same synchronous call: a stall records which
      // stage never ended. Sizes are counts only (begin: input size, end: output size).
      const stage = (phase: string, size: number) => probeSpan('ui.freeze', () => ({ phase, size }));
      try {
        const buf = term.buffer.active;
        const thisLine = buf.getLine(y - 1);
        if (!thisLine) { callback([]); return; }

        const buildCellMap = (line) => {
          const cm = [];
          for (let x = 0; x < line.length; x++) {
            const cell = line.getCell(x);
            if (cell && cell.getWidth() !== 0) cm.push(x);
          }
          return cm;
        };
        // 空白で埋めた行末は数えない（行末まで空白を書いてから次の文を続けた行も、右端に届いた扱いにしない）
        const contentWidthOf = (line) => {
          let width = 0;
          for (let x = 0; x < line.length; x++) {
            const cell = line.getCell(x);
            if (!cell || cell.getWidth() === 0) continue;
            if (typeof cell.getCode === 'function' && (cell.getCode() === 0 || cell.getCode() === 32)) continue;
            width = x + cell.getWidth();
          }
          return width;
        };
        const getRow = boundedRowGetter(buf.length, (index: number): PathWrapRow | null => {
          const line = buf.getLine(index);
          if (!line) return null;
          return {
            text: line.translateToString(true),
            isWrapped: !!line.isWrapped,
            contentWidth: contentWidthOf(line),
          };
        });
        // xterm の soft wrap（isWrapped）に加え、CLI が入れた改行によるパス・URL の分断も結合する
        const finishExpand = stage('links.expand', buf.length);
        const { start, end } = expandLogicalPathLine(getRow, y - 1, term.cols, looksLikeLinkWrapContinuation);
        finishExpand?.(() => ({ size: end - start + 1 }));

        const finishRows = stage('links.rows', end - start + 1);
        const physRows = [];
        for (let i = start; i <= end; i++) {
          const line = buf.getLine(i);
          if (!line) break;
          const isWrapped = !!line.isWrapped;
          let text = line.translateToString(true);
          let cellMap = buildCellMap(line);
          // 継続行の行頭インデントはパスの一部ではない（折り返し行に字下げが残る場合の扱いは path-detect.ts）
          if (i > start) {
            const prevText = physRows[physRows.length - 1]?.text ?? '';
            const lead = continuationIndentLength(prevText, text, isWrapped);
            if (lead > 0) {
              text = text.slice(lead);
              cellMap = cellMap.slice(lead);
            }
          }
          physRows.push({ y1: i + 1, text, cellMap, width: contentWidthOf(line) });
        }
        // 右端に届いていない行の末尾の空白（行末まで空白で埋める CLI の行）は、次の行へつなぐ前に落とす。
        // 残すと空白入りの別のパスとして拾われる（path-detect.ts の trimShortRowTail）。
        for (let k = 0; k < physRows.length - 1; k++) {
          const r = physRows[k];
          const trimmed = trimShortRowTail(r.text, r.width, term.cols);
          if (trimmed.length !== r.text.length) {
            r.text = trimmed;
            r.cellMap = r.cellMap.slice(0, trimmed.length);
          }
        }
        finishRows?.(() => ({ size: physRows.reduce((n, r) => n + r.text.length, 0) }));
        if (physRows.length === 0) { callback([]); return; }

        // 行テキストを結合し、各行の開始オフセットを記録する
        const rowOffsets = [];
        let off = 0;
        for (const r of physRows) { rowOffsets.push(off); off += r.text.length; }
        const combined = physRows.map(r => r.text).join('');

        // combined 上の charIndex → xterm の { x (1-based), y (1-based) }
        const ciToXY = (ci) => {
          // A long soft-wrapped row can contain thousands of links. Find its
          // physical row without walking from the first row for every endpoint.
          let lo = 0;
          let hi = physRows.length;
          while (lo + 1 < hi) {
            const mid = (lo + hi) >>> 1;
            if (rowOffsets[mid] <= ci) lo = mid;
            else hi = mid;
          }
          const r = physRows[lo];
          const charInRow = ci - rowOffsets[lo];
          return { x: (r.cellMap[charInRow] ?? charInRow) + 1, y: r.y1 };
        };

        const links = [];
        // One byte per UTF-16 position avoids comparing each candidate against
        // every previous link. Candidates within each regex pass do not overlap,
        // so checking/marking their spans stays linear in the logical row length.
        const occupied = new Uint8Array(combined.length);
        const overlapsExistingLink = (start, end) => occupied.subarray(start, end + 1).includes(1);
        const markOccupied = (start, end) => occupied.fill(1, start, end + 1);
        const addPathLink = (rawPath, startCI) => {
          const pathStr = trimTerminalPathCandidate(rawPath);
          if (pathStr.length < 3) return;
          const endCI = startCI + pathStr.length - 1;
          if (overlapsExistingLink(startCI, endCI)) return;
          markOccupied(startCI, endCI);
          const capturedPath = resolveTerminalPathCandidate(pathStr, id);
          const startPos = ciToXY(startCI);
          const endPos = ciToXY(endCI);
          // ssh 先のパスは、送り先を決めたシェルなら送り先から取ってこられる（attachments.ts）。
          const openMenu = (x: number, y: number) => showPathPopup(capturedPath, x, y, id, 'file', remoteFetchMenuItems(id, pathStr));
          const hovered: HoveredTerminalLink = { text: pathStr, open: openMenu };
          links.push({
            range: { start: startPos, end: endPos },
            text: pathStr,
            hover() {
              // ホバーではポップアップを開かない（クリック・右クリック起動のみ）。
              // xterm のリンク下線表示は維持される。右クリックの宛先だけ覚えておく。
              hoveredTerminalLinks.set(id, hovered);
            },
            leave() {
              if (hoveredTerminalLinks.get(id) === hovered) hoveredTerminalLinks.delete(id);
              scheduleHidePathPopup();
            },
            activate(_event, _text) {
              _event.preventDefault();
              _event.stopPropagation();
              openMenu(_event.clientX, _event.clientY);
            }
          });
        };

        // URL を先に取る。パスの判定は URL の中にも当たる（「https://…」の「s://…」を Windows の
        // ドライブパスとみなす）ので、URL の範囲を先に埋めて重なるパスを捨てさせる。
        const finishUrl = stage('links.url', combined.length);
        for (const c of findUrlCandidates(combined)) {
          const startCI = c.start;
          const endCI = c.end - 1;
          if (overlapsExistingLink(startCI, endCI)) continue;
          markOccupied(startCI, endCI);
          const url = c.url;
          const hovered: HoveredTerminalLink = { text: url, open: (x: number, y: number) => showUrlPopup(url, x, y) };
          links.push({
            range: { start: ciToXY(startCI), end: ciToXY(endCI) },
            text: url,
            hover() {
              hoveredTerminalLinks.set(id, hovered);
            },
            leave() {
              if (hoveredTerminalLinks.get(id) === hovered) hoveredTerminalLinks.delete(id);
              scheduleHidePathPopup();
            },
            activate(event) {
              event.preventDefault();
              event.stopPropagation();
              hovered.open(event.clientX, event.clientY);
            },
          });
        }
        finishUrl?.(() => ({ size: links.length }));
        for (const re of [ABS_WIN_PATH_RE, ABS_UNIX_PATH_RE]) {
          const finishPath = stage(re === ABS_WIN_PATH_RE ? 'links.winpath' : 'links.unixpath', combined.length);
          re.lastIndex = 0;
          let m;
          while ((m = re.exec(combined)) !== null) {
            if (re === ABS_UNIX_PATH_RE && !isTerminalPathStartBoundary(combined, m.index)) continue;
            addPathLink(m[1], m.index);
          }
          finishPath?.(() => ({ size: links.length }));
        }
        const finishRel = stage('links.relpath', combined.length);
        let m;
        REL_PATH_RE.lastIndex = 0;
        while ((m = REL_PATH_RE.exec(combined)) !== null) {
          const rawPath = m[2];
          const trimmed = trimTerminalPathCandidate(rawPath);
          if (!isLikelyRelPath(trimmed)) continue;
          addPathLink(rawPath, m.index + m[1].length);
        }
        finishRel?.(() => ({ size: links.length }));
        // 折りたたみマーカーをクリック可能にする（ctrl+o キャプチャ → ポップアップ表示）
        const finishCrunch = stage('links.crunch', combined.length);
        CRUNCH_LINK_RE.lastIndex = 0;
        let cm;
        while ((cm = CRUNCH_LINK_RE.exec(combined)) !== null) {
          const startCI = cm.index;
          const endCI = cm.index + cm[0].length - 1;
          if (overlapsExistingLink(startCI, endCI)) continue;
          markOccupied(startCI, endCI);
          links.push({
            range: { start: ciToXY(startCI), end: ciToXY(endCI) },
            text: cm[0],
            hover() {},
            leave() {},
            activate(event) {
              handleCrunchLinkClick(id, event.clientX, event.clientY);
            },
          });
        }
        finishCrunch?.(() => ({ size: links.length }));
        const finishCallback = stage('links.callback', links.length);
        callback(links);
        finishCallback?.();
      } finally { finishProbe?.(); }
    }
  });
  if (typeof Unicode11Addon !== 'undefined') {
    const u11 = new Unicode11Addon.Unicode11Addon();
    term.loadAddon(u11);
    term.unicode.activeVersion = '11';
    // 丸数字(U+2460-24FF)・ローマ数字(U+2160-217F)は East Asian Ambiguous 幅。
    // unicode11 はこれらを width=1 と判定するが、MS Gothic 等は全角グリフで描くため
    // 1 セル枠からはみ出して隣の文字と重なる。これらだけ width=2 に上書きし、
    // 全角グリフを 2 セル枠へぴったり収める。
    // 幅テーブルは unicode11 本体を流用する（捕捉用ダミーへ activate して provider を取り出す）。
    let v11 = null;
    try {
      new Unicode11Addon.Unicode11Addon().activate({ unicode: { register(p) { v11 = p; } } } as any);
    } catch (_) { /* 捕捉失敗時は version '11' のまま（重なりは残るが描画は維持） */ }
    if (v11 && typeof v11.wcwidth === 'function' && typeof v11.charProperties === 'function') {
      const isAmbiguousWide = (cp) =>
        (cp >= 0x2160 && cp <= 0x217F) || (cp >= 0x2460 && cp <= 0x24FF);
      term.unicode.register({
        version: '11-aacli',
        wcwidth(cp) { return isAmbiguousWide(cp) ? 2 : v11.wcwidth(cp); },
        // xterm コアは print 経路で provider の charProperties を必須で呼ぶ
        // （欠けていると最初の 1 文字で TypeError となり描画が全停止する）。
        // 戻り値は packed 形式: bit0=shouldJoin / bit1-2=width / bit3以降=charKind
        // （UnicodeService.createPropertyValue / extractWidth と同一レイアウト）。
        // width 上書き対象だけ width ビットを 2 へ差し替え、他は unicode11 へ委譲する。
        charProperties(cp, preceding) {
          const p = v11.charProperties(cp, preceding);
          return isAmbiguousWide(cp) ? ((p & ~0b110) | (2 << 1)) : p;
        },
      } as any);
      term.unicode.activeVersion = '11-aacli';
    }
  }
  terminals.set(id, {
    term,
    fitAddon,
    webglAddon: null,
    container: null,
    pendingChunks: [],
    pendingTotalBytes: 0,
    pendingFlushActive: false,
    pendingFlushSeq: 0,
    pendingFlushWatchdog: null,
    layoutGeneration: 0,
    pendingFlushCallbacks: [],
    textDecoder: new TextDecoder('utf-8'),
    markerFilterCarry: new Uint8Array(0),
    inMarkerBlock: false,
    markerLineStart: true,
    markerEscPhase: 0,
    screenClearSeqCarry: new Uint8Array(0),
    eraseScrollbackFilterCarry: new Uint8Array(0),
    crFilterCarry: new Uint8Array(0),
    crFilterAltScreen: false,
    mouseMode: initialMouseModeTrackerState(),
    cursorHideFilterCarry: new Uint8Array(0),
    inCursorHideBlock: false,
    cursorHideBlockBuf: [] as number[],
    cursorHideHasAbsPos: false,
    cursorHideHasNewline: false,
    liveStatusText: '',
    liveStatusHideTimer: null,
    liveLineRow: null,
    liveLineCells: [],
    compactingSince: null,
    compactSeenAt: 0,
    autoScroll: true,
    everAttached: false,
    // つなぎ直しの間、直前の表示を残している。次に書く履歴の直前で消す。
    clearBeforeReplay: false,
    liveBatchUntil: 0,
    liveBatchFlushTimer: null,
  });
}

// ターミナル領域に重ねる読み取り専用オーバーレイを閉じる。
// セッション切替だけでなく、統合タブバー（ターミナル / Git / 履歴 等）の切替でも
// 呼ぶ。閉じるボタンを押さないとタブへ戻れない状態を作らない。
export function dismissTerminalReadOverlays() {
  resetHistoryViewerForSessionChange();
  resetGrokChatViewerForSessionChange();
}

export function attachTerminal(id) {
  const area = document.getElementById('terminal-area');
  if (!area) return;
  const t = terminals.get(id);
  if (!t) return;
  dismissTerminalReadOverlays();
  // 切替先セッションの最新ライブ進捗を反映（無ければ hidden に戻す）
  syncLiveStatusDomForActive();
  if (t.container) {
    if (!t.everAttached) {
      // A prior bounded attempt may have stopped while the container was
      // hidden. Reattach it and allow a fresh bounded attempt when the layout
      // becomes visible again.
      area.innerHTML = '';
      area.appendChild(t.container);
      mountTerminalStartup(t.container, id, String(sessions.get(id)?.started_at || ''));
      whenLayoutReady(id, t.container, 0, t.layoutGeneration);
      return;
    }
    // つなぎ直しの直後は、同じ端末が表示域に出たまま残っている。外して置き直すと履歴が届くまで
    // 空になるので、置いたまま寸法だけ合わせる。中身は履歴が届いた時点で差し替わる。
    if (t.clearBeforeReplay && t.container.parentElement === area) {
      t.autoScroll = terminalViewFollows(t);
      updateScrollLockBtn(!t.autoScroll);
      mountTerminalStartup(t.container, id, String(sessions.get(id)?.started_at || ''));
      const heldCols = t.term.cols;
      const heldRows = t.term.rows;
      fitTerminalPreservingBottom(t, id);
      if (t.term.cols !== heldCols || t.term.rows !== heldRows) {
        sendResize(id, t.term.cols, t.term.rows, 'attach-fit');
      }
      enableWebglRenderer(t);
      return;
    }
    // DOM 再配置で WebGL canvas の描画バッファが失われるため、移動前に破棄する
    disableWebglRenderer(t);
    area.innerHTML = '';
    t.autoScroll = terminalViewFollows(t);
    updateScrollLockBtn(!t.autoScroll);
    // 非アクティブ中の chunks は DOM へ戻す前に反映する。
    // 表示後に flush すると、古い viewport から最新行までスクロールしていく様子が見えてしまう。
    flushPending(id, () => {
      if (!terminals.has(id) || activeSessionId !== id) return;
      area.appendChild(t.container);
      mountTerminalStartup(t.container, id, String(sessions.get(id)?.started_at || ''));
      releaseHiddenWebglRenderers();
      ensureAltScrollRail(id, t);
      t.term.scrollToBottom();
      syncViewportScrollbarToBottom(t);
      const prevCols = t.term.cols;
      const prevRows = t.term.rows;
      fitTerminalPreservingBottom(t, id);
      restoreTerminalView(t);
      // 寸法が実際に変わった場合のみ送信（不要な SIGWINCH → 再描画 → 空白行挿入を防ぐ）
      if (t.term.cols !== prevCols || t.term.rows !== prevRows) {
        sendResize(id, t.term.cols, t.term.rows, 'attach-fit');
      }
      // 配置・fit 確定後に WebGL レンダラを再生成する
      enableWebglRenderer(t);
    });
    return;
  }
  const container = document.createElement('div');
  container.style.width = '100%';
  container.style.height = '100%';
  t.container = container;
  t.layoutGeneration = (t.layoutGeneration || 0) + 1;
  area.innerHTML = '';
  area.appendChild(container);
  mountTerminalStartup(container, id, String(sessions.get(id)?.started_at || ''));
  releaseHiddenWebglRenderers();
  whenLayoutReady(id, container);
}

// WebGL レンダラを有効化する。既定の DOM レンダラはグリフをフォントの自然な字送りで
// 流し込むため、全角グリフの字送りとセル幅（fontSize:13 では半角 6.5px と端数）の差が
// 行内で蓄積し、選択ハイライト（セルグリッド基準）と文字の見た目がずれる。
// WebGL レンダラはグリフを 1 セルずつグリッドへ描画するためずれない。
// WebGL 非対応・コンテキストロスト時は addon を破棄して DOM レンダラへ戻す。
export function enableWebglRenderer(t) {
  if (typeof WebglAddon === 'undefined' || t.webglAddon) return;
  try {
    const addon = new WebglAddon.WebglAddon();
    addon.onContextLoss(() => {
      try { addon.dispose(); } catch (_) {}
      t.webglAddon = null;
      // DOM レンダラへ戻った直後は何も再描画されないため全行 repaint する
      refreshAllRows(t);
    });
    t.term.loadAddon(addon);
    t.webglAddon = addon;
    // addon ロード直後に全行 repaint し、ロード前の内容も WebGL canvas へ載せる
    refreshAllRows(t);
  } catch (err) {
    console.warn('[terminal] WebGL renderer unavailable; falling back to DOM renderer', err);
  }
}

// WebGL レンダラを破棄して DOM レンダラへ戻す。
// container を DOM 上で再配置（タブ切替・マルチペインへの移動）すると WebGL canvas の
// 描画バッファが失われ、addon は全面再描画しないため大半の行が空白になる。
// VS Code と同様「移動前に破棄 → 配置確定後に再生成」で対処する。
export function disableWebglRenderer(t) {
  if (!t || !t.webglAddon) return;
  try { t.webglAddon.dispose(); } catch (_) {}
  t.webglAddon = null;
}

// 画面に表示されていないターミナルの WebGL コンテキストを解放する。
// ブラウザは同時 WebGL コンテキスト数に上限があり（Chrome で約16）、超えると
// 古いコンテキストから強制喪失されるため、DOM に接続中のペイン分だけ保持する。
export function releaseHiddenWebglRenderers() {
  terminals.forEach((t) => {
    if (t.webglAddon && (!t.container || !t.container.isConnected)) disableWebglRenderer(t);
  });
}

function refreshAllRows(t) {
  try { t.term.refresh(0, t.term.rows - 1); } catch (_) { /* 未 open 時は無視 */ }
}

// 必要なときだけスクロールバーを初回 reveal する（xterm 6.0 の
// オーバーレイスクロールバー対策）。xterm は ScrollbarVisibility.Auto なので、
// open 直後にスクロールバックがまだ空だと .invisible のままになり、後からログが
// 増えても表示のきっかけが無い。xterm の描画後にスライダーの実寸を確認してから
// mouseover を発火し、スクロール不要な端末にはバーを出さない。
// reveal 後にフェードアウトした状態（.invisible.fade）は terminal.css で opacity:1 に戻して
// 常時表示にする。bubbles:false は xterm 自身のリスナーだけを呼ぶために指定する。
function primeScrollbarVisibility(container) {
  if (!container) return;
  let remaining = 12;
  const tryReveal = () => {
    const el = container && container.querySelector && container.querySelector('.xterm-scrollable-element');
    if (el) {
      const scrollbar = el.querySelector('.scrollbar.vertical');
      const slider = scrollbar && scrollbar.querySelector('.slider');
      if (scrollbar && scrollbar.classList.contains('visible')) return;
      const trackHeight = scrollbar ? scrollbar.getBoundingClientRect().height : 0;
      const sliderHeight = slider ? slider.getBoundingClientRect().height : 0;
      if (trackHeight > sliderHeight + 1) {
        try { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: false })); } catch (_) {}
        return;
      }
    }
    // open / write 直後は xterm の寸法同期が次のフレームに回ることがある。
    if (--remaining > 0) requestAnimationFrame(tryReveal);
  };
  requestAnimationFrame(tryReveal);
}

export function whenLayoutReady(id, container, attempt = 0, generation = null) {
  const t = terminals.get(id);
  if (!t || t.container !== container || !container?.isConnected) return;
  const expectedGeneration = generation == null ? t.layoutGeneration : generation;
  if (expectedGeneration !== t.layoutGeneration) return;
  if (container.clientWidth > 0 && container.clientHeight > 0) {
    t.term.open(container);
    primeScrollbarVisibility(container);
    // 代替画面バッファの provider は xterm のスクロールバーが原理的に出ないため、
    // 同じ見た目・同じ位置の疑似レールを差し込む（表示条件はレール側で判定する）。
    ensureAltScrollRail(id, t);
    // 同じく代替画面では、ドラッグ選択が端を越えたら CLI へスクロールを送って選択を続ける。
    ensureAltDragSelect(id, t);
    enableWebglRenderer(t);
    fitTerminalPreservingBottom(t, id);
    if (!t.scrollHandlerInstalled) {
      t.scrollHandlerInstalled = true;
      t.scrollDisposable = t.term.onScroll(() => {
        const atBottom = isTerminalAtBottom(t);
        try {
          probe('approval.scroll', () => ({
            sessionId: id,
            atBottom,
            manual: Date.now() - lastTerminalManualScrollAt < 400,
            viewportY: t.term?.buffer?.active?.viewportY ?? -1,
            baseY: t.term?.buffer?.active?.baseY ?? -1,
          }));
        } catch (_) {}
        // autoScroll を倒すのは「ユーザーが直前に手動スクロールした」ときだけにする。
        // CLI(Claude Code 等)の TUI は頻繁に再描画し、その programmatic scroll でも
        // onScroll が発火する。これを無条件で autoScroll=false にしていたため、ユーザーが
        // 触っていないのに最下部吸着が外れ、CLI 内容の下にターミナルの空行帯が残っていた。
        // 手動操作は lastTerminalManualScrollAt(wheel/pointerdown で更新)で判定する。
        const manualRecently = Date.now() - lastTerminalManualScrollAt < 400;
        if (atBottom) {
          // 最下部に居るなら常に吸着 ON（down ボタン表示とも整合）。
          t.autoScroll = true;
        } else if (manualRecently) {
          // ユーザーが上へスクロールして履歴を読み始めた → 吸着 OFF にして位置を保つ。
          t.autoScroll = false;
        } else if (t.autoScroll && !t._snappingToBottom) {
          // 手動意図のない programmatic scroll(CLI の TUI 再描画)で最下部から外れた場合は、
          // 吸着 ON のまま直ちに最下部へ戻す。これにより CLI 内容の下に空行帯が残らない。
          // autoScroll=false(ユーザーが履歴閲覧中)のときは何もせず現在位置を保つ。
          // 再入は _snappingToBottom でガード。
          t._snappingToBottom = true;
          try { t.term.scrollToBottom(); syncViewportScrollbarToBottom(t); }
          finally { t._snappingToBottom = false; }
        }
        if (id === activeSessionId) updateScrollLockBtn(!t.autoScroll);
        updateHistoryHint(id);
      });
    }
    // xterm 6.0 で .xterm-viewport は画面上に見えている描画レイヤー
    // （.xterm-scrollable-element とその子孫 = 本文の canvas・新スクロールバーの
    // スライダー）の兄弟要素になり、視覚的には重なっていてもクリックはそちら側の
    // 要素が受け取る。.xterm-viewport への pointerdown はイベントバブリングの経路上
    // 一切通らないため無効なコードになっていた（本文クリックとスクロールバーの
    // スライダードラッグの両方を実機の document.elementFromPoint() で検証済み。
    // pending_xterm6-viewport-scrolltop-deadcode.md 参照）。.xterm コンテナ自体は
    // 両方の祖先になるため、ここへ付け替えて拾う。
    const termEl = t.term.element as HTMLElement | null;
    if (termEl && !t.viewportScrollIntentInstalled) {
      t.viewportScrollIntentInstalled = true;
      termEl.addEventListener('pointerdown', () => {
        markTerminalManualScrollIntent();
      });
      // xterm はスライダーへ pointer capture するため、枠外へのドラッグもここを通る。
      // 押してから 400ms 以上経った移動を自動スクロールと誤認しないよう、移動でも更新する。
      // bubble では xterm の移動処理 → onScroll の後になるので capture で先に記録する。
      termEl.addEventListener('pointermove', (e) => {
        if (e.buttons !== 0) markTerminalManualScrollIntent();
      }, { capture: true });
    }
    // attachCustomWheelEventHandler が無い xterm ビルド向けのフォールバック。
    // capture 段階で遮断することで、xterm 内部のホイールリスナーと
    // viewport のネイティブスクロールの両方へ届く前に止める（モーダル表示中のみ）。
    if (typeof t.term.attachCustomWheelEventHandler !== 'function' && !t.modalWheelBlockerInstalled) {
      t.modalWheelBlockerInstalled = true;
      container.addEventListener('wheel', (e) => {
        if (isModalOverlayOpen()) {
          e.preventDefault();
          e.stopImmediatePropagation();
        }
      }, { capture: true, passive: false });
    }
    flushPending(id);
    t.everAttached = true;
    if (!isPtyResizeSuppressed()) {
      sendResize(id, t.term.cols, t.term.rows, 'terminal-init');
    }
    installTerminalContextMenu(id, container);
  } else if (attempt < TERMINAL_LAYOUT_READY_MAX_FRAMES) {
    requestAnimationFrame(() => whenLayoutReady(id, container, attempt + 1, expectedGeneration));
  } else {
    console.debug('[terminal] layout did not become measurable; stopping retry', { id, attempt });
  }
}

// ---- 端末の右クリック ----
// リンク（パス・URL）の上で右クリックしたら、左クリックと同じメニュー（既定のアプリで開く等）を出す。
// 端末を画面へ置く経路は 3 つ（単独表示 / マルチペイン / 別窓グリッド）あり、どれで開いても同じ動きに
// するため、登録は installTerminalContextMenu 1 つに集めてある。ここを通さない経路ができると、
// その画面だけブラウザ標準のメニューが出る。
interface HoveredTerminalLink {
  text: string;
  open: (x: number, y: number) => void;
}
// 今マウスが乗っているリンク（xterm の hover / leave で出し入れする）。右クリックの宛先になる。
const hoveredTerminalLinks = new Map<number, HoveredTerminalLink>();
const contextMenuInstalled = new WeakSet<HTMLElement>();

export function installTerminalContextMenu(id: number, container: HTMLElement | null | undefined): void {
  if (!container || contextMenuInstalled.has(container)) return;
  contextMenuInstalled.add(container);
  container.addEventListener('contextmenu', (e: MouseEvent) => {
    e.preventDefault();
    const t = terminals.get(id);
    const sel = t ? altDragSelectionText(id, t.term) : '';
    const link = hoveredTerminalLinks.get(id);
    // 選択範囲がそのリンクの文字を含むときは、選択範囲をコピーするつもりの操作とみなして
    // 従来のコピーのメニューを出す。それ以外（選択が無い・別の場所に古い選択が残っている）はリンクを優先する。
    if (link && !(sel && sel.includes(link.text))) {
      link.open(e.clientX, e.clientY);
      return;
    }
    if (sel) openTermCtxMenu(e.clientX, e.clientY, sel, id);
  });
}

// ---- 選択範囲コピーの右クリックメニュー ----
// TUI（Claude Code 等）が画面幅で再描画した出力はハード改行混じりでコピーされるため、
// 通常コピーに加えて「1行コピー」（改行除去 → スペース join）を選べるメニューを出す。
let termCtxMenuEl = null;
let termCtxSelection = '';
let termCtxSessionId: number | null = null;

function ensureTermCtxMenu() {
  if (termCtxMenuEl) return termCtxMenuEl;
  const m = document.createElement('div');
  m.className = 'term-ctx-menu';
  const mkItem = (i18nKey, fallback, icon, handler) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'ui-button ui-button--quiet ui-button--compact ui-button--menu-item';
    const ico = document.createElement('span');
    ico.className = 'ctx-icon';
    ico.textContent = icon;
    const label = document.createElement('span');
    label.className = 'ctx-label';
    label.dataset.i18nKey = i18nKey;
    label.dataset.i18nFallback = fallback;
    btn.appendChild(ico);
    btn.appendChild(label);
    btn.addEventListener('click', () => {
      const sel = termCtxSelection;
      const sessionId = termCtxSessionId;
      // closeTermCtxMenu() で display:none になると getBoundingClientRect() が
      // 全て 0 を返しトーストが左上に飛ぶため、閉じる前に座標を確保しておく
      const r = btn.getBoundingClientRect();
      const anchor = { clientX: r.right, clientY: r.top + r.height / 2 };
      closeTermCtxMenu();
      if (sel) handler(sel, anchor, sessionId);
    });
    m.appendChild(btn);
  };
  mkItem('term_ctx_copy', 'コピー', '📋', (sel, anchor) => copyTerminalSelectionText(sel, { anchor }).catch(() => {}));
  mkItem('term_ctx_copy_oneline', '1行コピー', '⇥', (sel, anchor) => copyTerminalSelectionText(sel, { oneLine: true, anchor }).catch(() => {}));
  mkItem('term_ctx_send_selection', 'そのまま送信', '➤', (sel, anchor, sessionId) => sendSelectionDirect(sel, { anchor, sessionId }));
  mkItem('term_ctx_add_to_input', '入力欄に追加', '＋', (sel, anchor) => addSelectionToInput(sel, { anchor }));
  mkItem('term_ctx_save_template', 'テンプレートに登録', '▤', (sel, anchor) => {
    const body = cleanOneLineText(sel);
    if (!body) return;
    const added = addPromptTemplate(body);
    showToast(ti18n(added ? 'template_saved' : 'template_already_exists'), anchor);
  });
  document.body.appendChild(m);
  document.addEventListener('click', (e) => {
    if (!m.contains(e.target)) closeTermCtxMenu();
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeTermCtxMenu();
  });
  window.addEventListener('blur', closeTermCtxMenu);
  termCtxMenuEl = m;
  return m;
}

function openTermCtxMenu(x, y, selection, sessionId) {
  const m = ensureTermCtxMenu();
  termCtxSelection = selection;
  termCtxSessionId = sessionId;
  // 言語切替に追従するため表示のたびにラベルを引き直す
  m.querySelectorAll('.ctx-label').forEach((el) => {
    const v = ti18n(el.dataset.i18nKey);
    el.textContent = (v && v !== el.dataset.i18nKey) ? v : el.dataset.i18nFallback;
  });
  m.classList.add('open');
  const r = m.getBoundingClientRect();
  m.style.left = Math.max(0, Math.min(x, window.innerWidth - r.width - 4)) + 'px';
  m.style.top = Math.max(0, Math.min(y, window.innerHeight - r.height - 4)) + 'px';
}

function closeTermCtxMenu() {
  if (!termCtxMenuEl) return;
  termCtxMenuEl.classList.remove('open');
  termCtxSelection = '';
  termCtxSessionId = null;
}

export function queuePendingTerminalChunk(id, bytes) {
  const t = terminals.get(id);
  if (!t || !bytes) return;
  t.pendingChunks.push(bytes);
  t.pendingTotalBytes = (t.pendingTotalBytes || 0) + bytes.length;
  if (isLiveOutputBatching(t)) {
    // 一括描画中は全画面再描画を丸ごと保持する必要がある（先頭を捨てると
    // カーソルホーム等の制御列が失われて描画が崩れる）。上限超過時はトリム
    // せずバッチを打ち切って即時 flush する。
    if (t.pendingTotalBytes > LIVE_BATCH_MAX_BYTES) {
      endLiveOutputBatch(t);
      flushPending(id);
    }
    return;
  }
  // 上限を超えても先頭を捨てず、非表示のまま xterm へ書き込んで溜まり分を空にする。
  // Grok のように「変わったセルだけ」を書き直す TUI は、途中のバイトが欠けると
  // 一度も書き直されないセルが空白のまま残り、切替後も直らない
  // （docs/local/bugfix_grok-inactive-terminal-garbled_2026-09-22.md）。
  if (t.pendingTotalBytes > TERMINAL_PENDING_MAX_BYTES) flushPending(id);
}

// resize（SIGWINCH）送信・受信直後の出力バーストを一括描画するバッチを開始する。
// 期間中のライブ出力は pendingChunks に溜まり、期限で flushPending が 1 回の
// write に結合して描画する（セッション切替の flushPending と同じ仕組み）。
export function beginLiveOutputBatchForResize(id) {
  const t = terminals.get(id);
  if (!t) return;
  t.liveBatchUntil = Date.now() + LIVE_BATCH_AFTER_RESIZE_MS;
  if (t.liveBatchFlushTimer) clearTimeout(t.liveBatchFlushTimer);
  t.liveBatchFlushTimer = setTimeout(() => {
    const latest = terminals.get(id);
    if (!latest) return;
    endLiveOutputBatch(latest);
    flushPending(id);
  }, LIVE_BATCH_AFTER_RESIZE_MS);
}

function endLiveOutputBatch(t) {
  if (t.liveBatchFlushTimer) {
    clearTimeout(t.liveBatchFlushTimer);
    t.liveBatchFlushTimer = null;
  }
  t.liveBatchUntil = 0;
}

export function isLiveOutputBatching(t) {
  return !!t && Date.now() < (t.liveBatchUntil || 0);
}

function runPendingFlushCallbacks(t) {
  const callbacks = t.pendingFlushCallbacks.splice(0);
  for (const callback of callbacks) callback();
}

export function flushPending(id, onDrained: (() => void) | null = null) {
  const t = terminals.get(id);
  if (!t) return;
  if (onDrained) t.pendingFlushCallbacks.push(onDrained);
  // xterm の write 完了前に resize タイマー等が再入しても、新しい flush は開始しない。
  // pendingChunks と完了コールバックは現在の write が終わった後にまとめて drain する。
  if (t.pendingFlushActive) return;
  const chunks = t.pendingChunks;
  t.pendingChunks = [];
  t.pendingTotalBytes = 0;
  if (chunks.length === 0) {
    if (t.autoScroll) { t.term.scrollToBottom(); syncViewportScrollbarToBottom(t); }
    runPendingFlushCallbacks(t);
    return;
  }
  const seq = (t.pendingFlushSeq || 0) + 1;
  t.pendingFlushSeq = seq;
  t.pendingFlushActive = true;
  if (t.pendingFlushWatchdog) {
    clearTimeout(t.pendingFlushWatchdog);
    t.pendingFlushWatchdog = null;
  }

  let finished = false;
  const finish = () => {
    if (finished) return;
    finished = true;
    const latest = terminals.get(id);
    if (!latest || latest.pendingFlushSeq !== seq) return;
    if (latest.pendingFlushWatchdog) {
      clearTimeout(latest.pendingFlushWatchdog);
      latest.pendingFlushWatchdog = null;
    }
    latest.pendingFlushActive = false;
    if (latest.pendingChunks.length > 0) {
      requestAnimationFrame(() => flushPending(id));
      return;
    }
    if (latest.autoScroll) { latest.term.scrollToBottom(); syncViewportScrollbarToBottom(latest); }
    runPendingFlushCallbacks(latest);
  };
  t.pendingFlushWatchdog = setTimeout(finish, TERMINAL_WRITE_FLUSH_WATCHDOG_MS);

  // 溜まったチャンクを 1 つに結合して一括書き込みする。
  // 以前は 8 chunks / 24KB ずつ rAF で逐次再生していたが、PTY 由来の細切れ
  // チャンクが数千件溜まると切替後の「再生待ち」が数秒以上になり、その間
  // scrollToBottom も走らず途中経過が流れ続けて見えていた。
  // 各フィルタ（マーカー除去・reverse-video 変換等）は carry 付きの
  // ストリーム処理なので結合しても結果は変わらず、xterm.js 側も write を
  // 内部で時分割パースするため UI ブロックは起きない。
  let totalBytes = 0;
  for (const c of chunks) totalBytes += c.length;
  const merged = new Uint8Array(totalBytes);
  let offset = 0;
  for (const c of chunks) {
    merged.set(c, offset);
    offset += c.length;
  }
  writePTYChunk(id, t.term, merged, finish);
}

window.flushPendingTerminalChunks = flushPending;

// つなぎ直しで Hub が 1 セッション分の履歴を送り終えた。直前の表示を残している端末だけ、
// 寸法変更後の一括描画（LIVE_BATCH_AFTER_RESIZE_MS）を待たずに新しい中身へ差し替える。
export function showReplayedTerminal(id) {
  const t = terminals.get(id);
  if (!t?.clearBeforeReplay || t.pendingChunks.length === 0) return;
  flushPending(id, () => { if (terminals.get(id) === t && !terminalViewFollows(t)) restoreTerminalView(t); });
}

// 履歴が 1 バイトも無いセッションには何も届かない。全部の履歴が届いた後も残っている
// 直前の表示は、もう Hub に無い中身なので消す。
export function clearTerminalsWithoutReplay() {
  terminals.forEach((t) => {
    if (!t.clearBeforeReplay || t.pendingChunks.length > 0) return;
    t.clearBeforeReplay = false;
    try { t.term.clear(); } catch (_) {}
    try { t.term.scrollToBottom(); } catch (_) {}
  });
}

export function isTerminalAtBottom(t) {
  if (!t || !t.term || !t.term.buffer) return true;
  const buf = t.term.buffer.active;
  return buf.viewportY + t.term.rows >= buf.length;
}

// xterm の内部スクロール状態（ydisp=ybase=最下部）と、画面に見えている青いつまみ
// （.xterm-scrollable-element > .scrollbar.vertical > .slider）は別管理で、
// fit（リサイズ）直後に PTY 出力が来るとつまみ位置の同期が取りこぼされ、
// 「表示は最下部なのにつまみだけ先頭に残る」状態になることがある。
// scrollToBottom() の後にこれを呼び、つまみも実際の表示位置（最下部）へ合わせる。
//
// 対象要素は xterm 6.0 で .xterm-viewport（ネイティブスクロール）から
// .xterm-scrollable-element の自前スライダーへ置き換わった（terminal.css の
// 「ターミナルのスクロールバー」コメント参照）。.xterm-viewport は今も存在するが
// scrollHeight===clientHeight で常にスクロール余地ゼロのため、旧実装のまま
// viewport.scrollTop を書いても何も起きない無効なコードになっていた。
function syncViewportScrollbarToBottom(t) {
  const el = t?.term?.element as HTMLElement | null;
  if (!el) return;
  const scrollbar = el.querySelector('.xterm-scrollable-element > .scrollbar.vertical') as HTMLElement | null;
  const slider = scrollbar?.querySelector('.slider') as HTMLElement | null;
  if (!scrollbar || !slider) return;
  const trackRect = scrollbar.getBoundingClientRect();
  const sliderRect = slider.getBoundingClientRect();
  if (trackRect.height <= 0 || sliderRect.height <= 0) return;
  const target = Math.max(0, trackRect.height - sliderRect.height);
  const current = sliderRect.top - trackRect.top;
  if (Math.abs(current - target) > 1) {
    slider.style.top = `${target}px`;
  }
}

export function fitTerminalPreservingBottom(t, id, forceVisualFit = false) {
  if (!canFitTerminal(t)) return;
  // PTY リサイズ抑制中（action-bar 表示中など）は通常スキップするが、
  // forceVisualFit=true の場合は「見た目のフィット（xterm の行数調整）」だけは行う。
  // SIGWINCH の送信（sendResize）は呼び元が isPtyResizeSuppressed() で別途ガードする。
  // これにより action-bar 出現でターミナルが縮んでも、xterm が縮小後の表示領域に
  // 追従して再フィットされ、CLI 最新行がポップアップ裏に切れて隠れるのを防ぐ。
  if (!forceVisualFit && isPtyResizeSuppressed()) return;
  const wasAtBottom = isTerminalAtBottom(t) || t.autoScroll;
  const geoPrevCols = t.term.cols;
  const geoPrevRows = t.term.rows;
  const finishProbe = probeSpan('ui.freeze', () => ({ phase: 'terminal.fit' }));
  try { t.fitAddon.fit(); } finally { finishProbe?.(); }
  try {
    probe('geo.fit', () => ({
      sessionId: id,
      prevCols: geoPrevCols,
      prevRows: geoPrevRows,
      cols: t.term.cols,
      rows: t.term.rows,
      forceVisualFit,
      suppressed: isPtyResizeSuppressed(),
      lastSent: lastSentPtySize.get(id) || '',
      elemW: t.container?.clientWidth ?? -1,
      elemH: t.container?.clientHeight ?? -1,
    }));
  } catch (_) {}
  primeScrollbarVisibility(t.term.element);
  if (id !== null && id !== undefined) updateAltScrollRail(id);
  if (wasAtBottom) {
    t.autoScroll = true;
    t.term.scrollToBottom();
    syncViewportScrollbarToBottom(t);
    if (id === activeSessionId) updateScrollLockBtn(false);
  }
}

// action-bar（承認ポップアップ）の手動リサイズに追従して、アクティブセッションの
// xterm を現在の表示領域へ再フィットし、最下部へスクロールする。
// 承認表示中は isPtyResizeSuppressed() が true で通常の fit はスキップされるため、
// forceVisualFit=true で「見た目のフィット」だけ強制し、ポップアップを縮めた瞬間に
// CLI 最新行が空いた領域へ降りてくるようにする（ユーザーが手動スクロールせずに済む）。
export function followActionBarResize(): void {
  if (activeSessionId === null) return;
  const t = terminals.get(activeSessionId);
  if (!canFitTerminal(t)) return;
  t.autoScroll = true;
  fitTerminalPreservingBottom(t, activeSessionId, true);
}

// セッション帯（#session-strip）の高さドラッグに追従して、アクティブセッションの
// xterm を現在の表示領域へ再フィットする。followActionBarResize と同型だが、呼び元も
// 意味も別なので 1 本ずつ持つ（既存関数を書き換えない）。
//
// ドラッグ中は session-strip.ts が suppressPtyResizeForInputLayout を短く張り直して
// いるので isPtyResizeSuppressed() は true。forceVisualFit=true で「見た目のフィット」
// だけを行い、SIGWINCH は送らない。実寸の確定は pointerup の
// syncPtySizeToViewportAfterLayout が 1 回だけ行う。
export function followSessionStripResize(): void {
  if (activeSessionId === null) return;
  const t = terminals.get(activeSessionId);
  if (!canFitTerminal(t)) return;
  t.autoScroll = true;
  fitTerminalPreservingBottom(t, activeSessionId, true);
}

// xterm が alternate screen buffer（TUI モード, Codex 等）に居るかを判定。
// alt buffer は scrollback を持たないため term.scrollLines は no-op となり、
export function isAlternateBuffer(t) {
  if (!t || !t.term || !t.term.buffer) return false;
  const active = t.term.buffer.active;
  return !!(active && active.type === 'alternate');
}

interface TerminalHistoryRoute {
  strategy: TerminalHistoryStrategy;
  capabilities: TerminalHistoryCapabilities;
}

function terminalBufferType(t): TerminalBufferType {
  const type = t?.term?.buffer?.active?.type;
  if (type === 'alternate') return 'alternate';
  if (type === 'normal') return 'normal';
  return 'unknown';
}

function terminalHistoryRoute(sessionId, t): TerminalHistoryRoute {
  const capabilities = terminalHistoryCapabilitiesForProvider(sessions.get(sessionId)?.provider);
  const buffer = t?.term?.buffer?.active;
  const nativeScrollbackAvailable = buffer?.type === 'normal' && buffer.length > (t?.term?.rows || 0);
  return {
    capabilities,
    strategy: resolveTerminalHistoryStrategy(terminalBufferType(t), capabilities, nativeScrollbackAvailable),
  };
}

function openTranscriptViewerForRoute(sessionId, route: TerminalHistoryRoute): boolean {
  if (route.strategy !== 'transcript-viewer') return false;
  if (route.capabilities.transcriptViewer === 'grok-chat') {
    if (!isGrokChatViewerOpen()) openGrokChatViewer(sessionId);
    return true;
  }
  return false;
}

export function captureTerminalScreenSnapshot(t): TerminalScreenSnapshot {
  const term = t?.term || t;
  const buffer = term?.buffer?.active;
  const rows = Math.max(0, Number(term?.rows) || 0);
  const cols = Math.max(0, Number(term?.cols) || 0);
  const start = Math.max(0, Number(buffer?.viewportY) || 0);
  const lines: string[] = [];
  for (let i = 0; i < rows; i++) {
    lines.push(buffer?.getLine?.(start + i)?.translateToString(false) || '');
  }
  const rawType = buffer?.type;
  const bufferType: TerminalBufferType = rawType === 'alternate' || rawType === 'normal' ? rawType : 'unknown';
  return { bufferType, cols, rows, lines };
}

// 代替画面へ履歴入力を送れる戦略か。疑似スクロールレールの表示条件も同じ述語を
// 使う。Provider 固有事情は terminal-history-strategy.ts の capability profile に閉じる。
export function canPageAltBuffer(sessionId, t) {
  return terminalHistoryRoute(sessionId, t).strategy === 'alt-input-confirmed';
}

// alt buffer 中のスクロール操作は PTY 側アプリ（Claude Code / opencode 等の TUI）に
// ホイールイベントとして転送する。追跡モードを観測できないセッションでは PageUp /
// PageDown へフォールバックする。
// 戻り値: 転送した場合 true（呼び元は xterm scrollback 操作等をスキップ）。
export function scrollAltBufferPage(sessionId, t, direction) {
  if (!canPageAltBuffer(sessionId, t)) return false;
  // pending 中は PTY へも送らず、可視行 snapshot の再作成も避ける。
  if (hasPendingAltScrollNotch(sessionId)) {
    // 捨てた入力の数。ホイールを速く回したときに何回ぶん落ちているかを測る。
    probe('altscroll.drop', () => ({ sessionId, dir: direction }));
    return true;
  }
  const pending = beginAltScrollNotch(sessionId, direction, captureTerminalScreenSnapshot(t));
  // 1 件ずつ画面変化を確認する。同じ入力が pending 中の wheel/pump はここで吸収し、
  // PTY へ連投しない（呼び元には「代替画面経路で処理済み」と返す）。
  if (pending === 'busy') return true;
  const requestedMode: WheelEncoding = t.mouseMode?.tracking
    ? (t.mouseMode.sgr ? 'sgr' : 'x10')
    : 'page';
  // X10 は cols/rows が大きいと座標バイトが JSON/UTF-8 経由で 2 バイト化けするため、
  // その組み合わせのときだけ page（PageUp/PageDown）へ読み替える。
  const mode: WheelEncoding = requestedMode === 'x10' && !isX10CoordinateSafe(t.term.cols, t.term.rows)
    ? 'page'
    : requestedMode;
  const key = encodeWheelSeq(direction, t.term.cols, t.term.rows, mode);
  try {
    probe('geo.scroll', () => ({
      sessionId,
      direction,
      mode,
      cols: t.term.cols,
      rows: t.term.rows,
      lastSent: lastSentPtySize.get(sessionId) || '',
      elemW: t.container?.clientWidth ?? -1,
      elemH: t.container?.clientHeight ?? -1,
    }));
  } catch (_) {}
  const sent = sendText(sessionId, key);
  if (!sent) {
    if (pending === 'started') cancelAltScrollNotch(sessionId);
    return false;
  }
  return true;
}

// ↑ up / ↓ down ボタン（端まで移動）用。画面変化の確認を待たず、同じ方向の入力を
// count 個まとめて送る。止める判断は呼び元（alt-scroll-rail-view の画面静止検知）が持つ。
export function sendAltBufferBurst(sessionId, t, direction, count): boolean {
  if (!canPageAltBuffer(sessionId, t)) return false;
  const requestedMode: WheelEncoding = t.mouseMode?.tracking
    ? (t.mouseMode.sgr ? 'sgr' : 'x10')
    : 'page';
  const mode: WheelEncoding = requestedMode === 'x10' && !isX10CoordinateSafe(t.term.cols, t.term.rows)
    ? 'page'
    : requestedMode;
  const key = encodeWheelSeq(direction, t.term.cols, t.term.rows, mode);
  return sendText(sessionId, key.repeat(Math.max(1, count)));
}

// ページ送りで CLI が過去の画面を描いている最中か。
//
// 代替画面バッファの provider では、ホイールも ↑up / ↓down ボタンも疑似レールも
// scrollAltBufferPage() を通って CLI へ届く（マウス追跡が有効なら SGR/X10 ホイール、
// 無効なら従来どおり PageUp/PageDown）。つまりここでの
// 「スクロール」は xterm の scrollback 移動ではなく CLI 自身の再描画であり、遡って
// いる間は画面に過去の内容が載る。Hub の承認検出は VT ミラー＝今の画面を読むので、
// 遡り中かどうかを知らないと回答済みの承認が新しい候補として届く（実測は
// docs/local/bugfix_approval-bar-stale-options-scroll-mismatch_2026-08-19.md の
// 2026-08-23 追記。7 時間前に回答した承認ブロックが再描画されていた）。
export function isTerminalShowingHistory(id): boolean {
  return altScrollNotchesUp(id) > 0;
}

export function forwardWheelToAltBuffer(sessionId, t, deltaY) {
  if (!canPageAltBuffer(sessionId, t)) return false;
  // deltaY < 0 は上方向ホイール（過去へ遡る = notchesUp を増やす）
  const dir = deltaY < 0 ? 1 : -1;
  if (stepNotches(sessionId, dir)) {
    return true;
  }
  return scrollAltBufferPage(sessionId, t, deltaY < 0 ? -1 : 1);
}

export function isWheelTargetExcluded(target) {
  if (!(target instanceof Element)) return true;
  if (document.body && !document.body.contains(target)) return true;
  const input = document.getElementById('input');
  if (input && input.contains(target) && input.scrollHeight > input.clientHeight + 1) {
    return true;
  }
  if (target.closest('.card-actions')) return true;
  if (target.closest('[data-wheel-native]')) return true;
  if (target.closest('#settings-panel')) return true;
  // 承認バー（action-bar）は max-height:40vh / overflow-y:auto で自前のスクロール領域を持つ。
  // 除外しないと document レベルの wheel ハンドラが背後ターミナルへ横取りし、
  // 長い承認内容を action-bar 内でスクロールできなくなる（= 承認表示中にホイールが阻害される）。
  if (target.closest('#action-bar')) return true;
  // 左サイドバー（セッション一覧 / 新規セッションパネル / cwd 履歴ドロップダウン）は
  // ネイティブの wheel スクロールを使う。除外しないと document レベルのリスナーが
  // ターミナルへ転送して preventDefault し、サイドバー上でホイールが効かなくなる。
  if (target.closest('#session-list')) return true;
  // #display-area の中で端末以外のペイン（files / history / approval / orchestration …）は
  // 自前の overflow を持つ。id を 1 つずつ登録する方式は足すたびに漏れるので、
  // 「端末以外なら除外」という構造で判定する（オーバーレイ側の .aac-wheel-overlay と同じ考え方）。
  const inDisplayArea = target.closest('#display-area');
  if (inDisplayArea && !target.closest('#terminal-wrapper')) return true;
  // マルチ表示のタブ枠（files / history など端末以外のビューを載せる枠）は #display-area の外にあり、
  // 上の判定に掛からない。除外しないと端末へ転送されて、枠内のスクロールが効かなくなる。
  if (target.closest('.pane-tab-slot')) return true;
  return false;
}

export function getWheelTargetSessionId(target) {
  if (!(target instanceof Element)) return activeSessionId;

  const multiView = document.getElementById('multi-view');
  const mgr = window.multiPaneManager;
  if (multiView && !multiView.hidden && mgr) {
    const slotEl = target.closest('.pane-slot');
    if (slotEl && multiView.contains(slotEl)) {
      const idx = parseInt(slotEl.dataset.slotIdx || '', 10);
      const session = Number.isInteger(idx) && mgr.slots ? mgr.slots[idx]?.session : null;
      if (session && session.id !== undefined && terminals.has(session.id)) {
        return session.id;
      }
    }
  }

  return activeSessionId;
}

// xterm のネイティブ wheel は viewport.scrollTop を直接書き換える → scroll イベント →
// scrollLines という非同期チェーンを経て初めて BufferService.isUserScrolling=true になる。
// この間に PTY 出力が来ると、内部 scroll() が `isUserScrolling || (ydisp = ybase)` で
// 強制的に最下部に戻してしまう（= AI 実行中に wheel up しても戻されるバグの正体）。
// → capture phase で wheel を奪い、scrollLines() を同期で呼んで isUserScrolling を
//    確実に立ててから xterm に伝播させない。
document.addEventListener('wheel', (e) => {
  // モーダル/オーバーレイ（settings-panel / about-panel / model-picker / new-session-panel 等）表示中は、
  // この document レベルハンドラが背後ターミナルを scrollLines しないよう早期 return する。
  // settings-panel は画面全体を覆い、左ナビと右ペインがそれぞれ自分でスクロールするので、
  // ネイティブスクロールに任せる（以前の「パネル外のホイールを右ペインへ回す」処理は不要）。
  // ここを抜くと、モーダルの非スクロール領域でのホイールが背後 CLI に転送されてしまう。
  if (isModalOverlayOpen()) return;

  // マウスがチャットペイン上にある場合: 最近傍のスクロール可能要素へ明示スクロール
  if (e.target instanceof Element && e.target.closest('#chat-pane')) {
    let scrollEl = null;
    let el = e.target;
    while (el && el.id !== 'chat-pane') {
      const ov = window.getComputedStyle(el).overflowY;
      if ((ov === 'auto' || ov === 'scroll') && el.scrollHeight > el.clientHeight) {
        scrollEl = el;
        break;
      }
      el = el.parentElement;
    }
    if (!scrollEl) scrollEl = document.querySelector('#chat-pane .chat-timeline');
    if (scrollEl) {
      const unit = e.deltaMode === WheelEvent.DOM_DELTA_LINE ? 24
        : e.deltaMode === WheelEvent.DOM_DELTA_PAGE ? Math.max(1, scrollEl.clientHeight) : 1;
      scrollEl.scrollTop += e.deltaY * unit;
      e.preventDefault();
      e.stopPropagation();
    }
    return;
  }

  const targetSessionId = getWheelTargetSessionId(e.target);
  if (targetSessionId === null || targetSessionId === undefined) return;
  const t = terminals.get(targetSessionId);
  if (!t || !t.term) return;
  if (isWheelTargetExcluded(e.target)) return;

  if (forwardWheelToAltBuffer(targetSessionId, t, e.deltaY)) {
    markTerminalManualScrollIntent();
    e.preventDefault();
    e.stopPropagation();
    return;
  }

  // 専用 transcript viewer capability を持つ TUI で上方向ホイールが来たら、自動展開する。
  // 改行を出さず固定位置に上書き描画する TUI では xterm のスクロールバックが
  // 育たないため、ホイール上は無反応のままになる（履歴ボタンも表示条件 buf.length>rows を
  // 満たさず出ない）。「ボタンを押す」介在を挟まず、上方向ホイールで会話履歴へ導線する。
  // 生 PTY ログ再生（history-viewer）は絶対座標フレームの機械置換で読めない表示になるため、
  // 現在の grok-chat viewer は chat_history.jsonl 由来の整形表示を使う。
  const multiViewEl = document.getElementById('multi-view');
  const inMultiPane = !!(multiViewEl && !multiViewEl.hidden);
  const buf = t.term.buffer.active;
  // alt-input-confirmed は forwardWheelToAltBuffer で return 済み。transcript-viewer は
  // PTY 転送をしないためここへ到達する。
  // alt buffer は scrollback を持たず「上端」概念が無いので、常にビューア導線の対象にする。
  const atTop = buf.type === 'alternate' || buf.viewportY === 0;
  const historyRoute = terminalHistoryRoute(targetSessionId, t);
  if (historyRoute.strategy === 'transcript-viewer' && e.deltaY < 0 && atTop && targetSessionId === activeSessionId && !inMultiPane && openTranscriptViewerForRoute(targetSessionId, historyRoute)) {
    markTerminalManualScrollIntent();
    e.preventDefault();
    e.stopPropagation();
    return;
  }

  markTerminalManualScrollIntent();
  const lineHeight = 24;
  const lines = Math.sign(e.deltaY) * Math.max(1, Math.round(Math.abs(e.deltaY) / lineHeight));
  try { t.term.scrollLines(lines); } catch (_) {}
  t.autoScroll = isTerminalAtBottom(t);
  if (targetSessionId === activeSessionId) updateScrollLockBtn(!t.autoScroll);
  e.preventDefault();
  e.stopPropagation();
}, { passive: false, capture: true });

export let terminalBottomFollow: any = {
  id: null,
  startedAt: 0,
};

export let lastTerminalManualScrollAt = 0;

export function markTerminalManualScrollIntent() {
  lastTerminalManualScrollAt = Date.now();
  terminalBottomFollow.id = null;
}

export function scrollTerminalToBottomSoon(id, opts: any = {}) {
  const t = terminals.get(id);
  if (!t || !t.term) return;
  const force = !!opts.force;
  const passes = Math.max(1, opts.passes || 1);
  const startedAt = opts.startedAt || Date.now();

  const snap = () => {
    if (!terminals.has(id)) return;
    const tNext = terminals.get(id);
    if (!tNext || !tNext.term) return;
    if (force && lastTerminalManualScrollAt > startedAt) return;
    if (!force && !tNext.autoScroll) return;
    tNext.autoScroll = true;
    tNext.term.scrollToBottom();
    syncViewportScrollbarToBottom(tNext);
    if (id === activeSessionId) updateScrollLockBtn(false);
  };

  snap();
  let remaining = passes;
  const scheduleNext = () => {
    if (remaining <= 0) return;
    remaining--;
    requestAnimationFrame(() => {
      snap();
      scheduleNext();
    });
  };
  scheduleNext();
}

export function refitAndStickTerminalToBottomSoon(id, opts: any = {}) {
  if (id !== activeSessionId) return;
  const passes = Math.max(1, opts.passes || 4);
  const force = !!opts.force;
  const startedAt = opts.startedAt || Date.now();

  const run = () => {
    if (id !== activeSessionId) return;
    if (force && lastTerminalManualScrollAt > startedAt) return;
    const t = terminals.get(id);
    if (!canFitTerminal(t)) return;
    const prevCols = t.term.cols;
    const prevRows = t.term.rows;
    t.autoScroll = true;
    // 抑制中でも視覚的なフィットは行い（行数を縮小後の表示領域に合わせ）、
    // ポップアップ裏に CLI が切れて隠れるのを防ぐ。
    fitTerminalPreservingBottom(t, id, true);
    // SIGWINCH の送信は抑制中はスキップ（action-bar が閉じた時に正しいサイズで1回だけ送る）。
    if ((t.term.cols !== prevCols || t.term.rows !== prevRows) && !isPtyResizeSuppressed()) {
      sendResize(id, t.term.cols, t.term.rows, 'refit-stick-bottom');
    }
    scrollTerminalToBottomSoon(id, { force, passes: 1, startedAt });
  };

  requestAnimationFrame(() => {
    run();
    let remaining = passes - 1;
    const next = () => {
      if (remaining <= 0) return;
      remaining--;
      requestAnimationFrame(() => {
        run();
        next();
      });
    };
    next();
  });
}

export function refitAndStickTerminalToBottomAfterLayoutSettles(id, opts: any = {}) {
  const startedAt = opts.startedAt || Date.now();
  const force = !!opts.force;
  const passes = opts.passes || 4;
  const delays = opts.delays || [0, 80, 220];

  for (const delay of delays) {
    setTimeout(() => {
      if (activeSessionId !== id) return;
      if (force && lastTerminalManualScrollAt > startedAt) return;
      refitAndStickTerminalToBottomSoon(id, { force, passes, startedAt });
    }, delay);
  }
}

export function resumeTerminalBottomFollow(id, opts: any = {}) {
  if (id === null || id === undefined) return;
  const startedAt = opts.startedAt || Date.now();
  terminalBottomFollow.id = id;
  terminalBottomFollow.startedAt = startedAt;
  scrollTerminalToBottomSoon(id, { force: true, passes: 2, startedAt });
}

export function revealApprovalPromptForSession(id) {
  if (id === null || id === undefined) return;
  if (!isApprovalPending(id)) return;
  const startedAt = Date.now();
  scrollTerminalToBottomSoon(id, { force: true, passes: 4, startedAt });
  refitAndStickTerminalToBottomSoon(id, { force: true, passes: 4, startedAt });
  refitAndStickTerminalToBottomAfterLayoutSettles(id, {
    force: true,
    passes: 4,
    startedAt,
  });
}

export function refitActiveTerminalAfterLayout(stickToBottom) {
  if (activeSessionId === null) return;
  const id = activeSessionId;
  const t = terminals.get(id);
  if (!canFitTerminal(t)) return;
  if (stickToBottom) {
    t.autoScroll = true;
  }
  requestAnimationFrame(() => {
    if (activeSessionId !== id || !canFitTerminal(t)) return;
    const prevCols = t.term.cols;
    const prevRows = t.term.rows;
    fitTerminalPreservingBottom(t, id);
    const dimsChanged = t.term.cols !== prevCols || t.term.rows !== prevRows;
    if (dimsChanged) {
      if (!isPtyResizeSuppressed()) {
        sendResize(id, t.term.cols, t.term.rows, 'refit-after-layout');
      }
    }
    if (stickToBottom) {
      scrollTerminalToBottomSoon(id);
      // 入力欄の改行（Shift+Enter）等で寸法が変わると、Codex の Ink TUI が
      // SIGWINCH を受けて全画面を再描画し、スクリーンクリア系シーケンス
      // （\x1b[2J / \x1b[3J / \x1b[H 等）で viewportY を最上部へ落とす。
      // この再描画は上の単発スナップより遅れて届き、その際 onScroll が
      // autoScroll=false に倒すため snapToBottomAfterScreenClear も効かず、
      // ターミナルが最上部に張り付いてしまう。寸法が変わったときだけ、
      // レイアウト確定後に force 付きで数フレーム追従し直して取りこぼしを
      // 防ぐ（手動スクロール中は force 側が lastTerminalManualScrollAt を
      // 見て中断するため、上にスクロール中の表示位置は維持される）。
      if (dimsChanged) {
        refitAndStickTerminalToBottomAfterLayoutSettles(id, { force: true, startedAt: Date.now() });
      }
    }
  });
}

export function updateScrollLockBtn(_locked?: boolean) {
  // ボタンはアクティブセッションがある間は常時表示する。
  // 以前は viewportY で「最上部/最下部判定して hidden」していたが、
  // xterm の onScroll は viewportY が動いた時しか発火せず、
  // PTY 出力でバッファが伸びた場合などにボタン表示が更新されない事象があった。
  // 常時表示なら更新タイミングに依存しないし、すでに端に居る時に再度押しても無害。
  const topBtn = document.getElementById('scroll-to-top-btn');
  const bottomBtn = document.getElementById('scroll-to-bottom-btn');
  const hasSession = activeSessionId !== null && terminals.has(activeSessionId);
  if (topBtn) topBtn.hidden = !hasSession;
  if (bottomBtn) bottomBtn.hidden = !hasSession;
  // 端末右下の「✕ 承認」（#approval-recall-bar）は、承認パネルが開いている間だけ出す。
  // 出し入れは approval.ts の syncApprovalRecallBar が持つ。
}

document.getElementById('scroll-to-top-btn')?.addEventListener('click', () => {
  if (activeSessionId === null) return;
  const t = terminals.get(activeSessionId);
  if (!t) return;
  markTerminalManualScrollIntent();
  if (canPageAltBuffer(activeSessionId, t)) {
    // 画面が動かなくなるまで送り続けて最上部へ行く。レールが無い場合だけ 1 ノッチ直接送る。
    if (!requestEdge(activeSessionId, 'top')) {
      scrollAltBufferPage(activeSessionId, t, -1);
    }
    t.autoScroll = false;
    updateScrollLockBtn(true);
    return;
  }
  // スクロールバックが無い（固定位置に描く TUI / alt buffer）場合、
  // scrollToTop は無反応のままになる。ホイール経路と同じく、その状態の▲は
  // capability profile が宣言する専用 transcript viewer の導線として扱う。
  const historyRoute = terminalHistoryRoute(activeSessionId, t);
  if (openTranscriptViewerForRoute(activeSessionId, historyRoute)) {
    return;
  }
  t.autoScroll = false;
  t.term.scrollToTop();
  updateScrollLockBtn(true);
});

document.getElementById('scroll-to-bottom-btn')?.addEventListener('click', () => {
  if (activeSessionId === null) return;
  const t = terminals.get(activeSessionId);
  if (!t) return;
  if (canPageAltBuffer(activeSessionId, t)) {
    if (!requestEdge(activeSessionId, 'bottom')) {
      scrollAltBufferPage(activeSessionId, t, 1);
    }
    t.autoScroll = true;
    updateScrollLockBtn(false);
    return;
  }
  t.autoScroll = true;
  t.term.scrollToBottom();
  syncViewportScrollbarToBottom(t);
});

export const screenClearSeqBytePatterns = [
  asciiBytes('\x1b[2J'),
  asciiBytes('\x1b[3J'),
  asciiBytes('\x1b[H'),
  asciiBytes('\x1b[0;0H'),
  asciiBytes('\x1b[1;1H'),
  altScreenEnterSeq,
  altScreenExitSeq,
];
export const screenClearSeqCarryLength = Math.max(...screenClearSeqBytePatterns.map(pattern => pattern.length)) - 1;
export { hideCursorSeq, showCursorSeq };

// xterm 入口の [MANY-AI-CLI] タグ・[MANY-AI-CLI-DONE] タグ除去は
// hub-marker-filter.ts の純関数 filterHubMarkersPure に集約されている（DOM 非依存・
// node:test 検証可能）。本ラッパーは terminal の state（markerFilterCarry / inMarkerBlock /
// inDoneBlock）と純関数の state を橋渡しするだけ。
export function filterHubMarkersForDisplay(id, bytes) {
  const t = terminals.get(id);
  if (!t) return bytes;
  const before = { lineStart: t.markerLineStart ?? true, escPhase: t.markerEscPhase ?? 0, csiColumn: t.markerCsiColumn ?? 0, inDone: t.inDoneBlock || false, inMarker: t.inMarkerBlock || false, carry: (t.markerFilterCarry || new Uint8Array(0)).length };
  const { out, state } = filterHubMarkersPure(bytes, {
    carry: t.markerFilterCarry || new Uint8Array(0),
    inDone: t.inDoneBlock || false,
    inMarker: t.inMarkerBlock || false,
    markerSeen: t.markerSeen || 0,
    doneSeen: t.doneSeen || 0,
    lineStart: t.markerLineStart ?? true,
    escPhase: t.markerEscPhase ?? 0,
    csiColumn: t.markerCsiColumn ?? 0,
  });
  // 観測の記録点（挙動は変えない）。隠す処理を通したのにタグが残った瞬間を、sink が拾う。
  probe('marker.leak', () => ({ sessionId: id, input: bytes, out, before, after: { lineStart: state.lineStart, escPhase: state.escPhase, csiColumn: state.csiColumn, inDone: state.inDone, inMarker: state.inMarker, carry: state.carry.length } }));
  t.markerFilterCarry = state.carry;
  t.inDoneBlock = state.inDone;
  t.inMarkerBlock = state.inMarker;
  t.markerSeen = state.markerSeen;
  t.doneSeen = state.doneSeen;
  t.markerLineStart = state.lineStart;
  t.markerEscPhase = state.escPhase;
  t.markerCsiColumn = state.csiColumn;
  return out;
}

export function asciiBytes(str) {
  const bytes = new Uint8Array(str.length);
  for (let i = 0; i < str.length; i++) bytes[i] = str.charCodeAt(i) & 0xff;
  return bytes;
}

export function filterReverseVideoForDisplay(id, bytes) {
  const t = terminals.get(id);
  if (!t) return bytes;
  const carry = t.reverseVideoFilterCarry || new Uint8Array(0);
  const combined = new Uint8Array(carry.length + bytes.length);
  combined.set(carry, 0);
  combined.set(bytes, carry.length);

  const out = [];
  let i = 0;
  while (i < combined.length) {
    if (combined[i] !== 0x1b) {
      out.push(combined[i]);
      i++;
      continue;
    }
    if (i + 1 >= combined.length) break;
    if (combined[i + 1] !== 0x5b) {
      out.push(combined[i]);
      i++;
      continue;
    }

    let j = i + 2;
    while (j < combined.length && !(combined[j] >= 0x40 && combined[j] <= 0x7e)) j++;
    if (j >= combined.length) break;
    if (combined[j] !== 0x6d) {
      for (let k = i; k <= j; k++) out.push(combined[k]);
      i = j + 1;
      continue;
    }

    const params = Array.from(combined.slice(i + 2, j), b => String.fromCharCode(b)).join('');
    const parts = params.split(';');
    const hasReverse = parts.includes('7');
    const hasReverseOff = parts.includes('27');
    const filtered = parts.filter(p => p !== '7' && p !== '27');
    if (hasReverse) filtered.push('48', '5', '238');
    if (hasReverseOff) filtered.push('49');
    if (filtered.length > 0) {
      for (const b of asciiBytes(`\x1b[${filtered.join(';')}m`)) out.push(b);
    }
    i = j + 1;
  }

  t.reverseVideoFilterCarry = combined.slice(i);
  return new Uint8Array(out);
}

export function detectScreenClearSeqForAutoScroll(id, bytes) {
  const t = terminals.get(id);
  if (!t || !bytes || bytes.length === 0) return false;
  const carry = t.screenClearSeqCarry || new Uint8Array(0);
  const combined = new Uint8Array(carry.length + bytes.length);
  combined.set(carry, 0);
  combined.set(bytes, carry.length);

  let found = false;
  for (let i = 0; i < combined.length && !found; i++) {
    found = screenClearSeqBytePatterns.some(pattern => bytesStartWith(combined, i, pattern));
  }

  const carryStart = Math.max(0, combined.length - screenClearSeqCarryLength);
  t.screenClearSeqCarry = combined.slice(carryStart);
  return found;
}

export const eraseScrollbackSeqBytePatterns = [
  asciiBytes('\x1b[3J'),
];
export const eraseScrollbackSeqCarryLength = Math.max(...eraseScrollbackSeqBytePatterns.map(pattern => pattern.length)) - 1;

export function filterEraseScrollbackForDisplay(id, bytes) {
  const t = terminals.get(id);
  if (!t) return bytes;
  if (sessions.get(id)?.provider !== 'codex') return bytes;
  const carry = t.eraseScrollbackFilterCarry || new Uint8Array(0);
  const combined = new Uint8Array(carry.length + bytes.length);
  combined.set(carry, 0);
  combined.set(bytes, carry.length);

  const out: number[] = [];
  let i = 0;
  while (i < combined.length) {
    const seq = eraseScrollbackSeqBytePatterns.find(pattern => bytesStartWith(combined, i, pattern));
    if (seq) {
      i += seq.length;
      continue;
    }
    if (i >= Math.max(0, combined.length - eraseScrollbackSeqCarryLength)) {
      const maybePrefix = eraseScrollbackSeqBytePatterns.some((pattern) => {
        const remaining = combined.length - i;
        if (remaining >= pattern.length) return false;
        for (let j = 0; j < remaining; j++) {
          if (combined[i + j] !== pattern[j]) return false;
        }
        return true;
      });
      if (maybePrefix) break;
    }
    out.push(combined[i]);
    i++;
  }

  t.eraseScrollbackFilterCarry = combined.slice(i);
  return new Uint8Array(out);
}

export function snapToBottomAfterScreenClear(id) {
  const t = terminals.get(id);
  if (!t || !t.autoScroll) return;
  t.term.scrollToBottom();
  syncViewportScrollbarToBottom(t);
  if (id === activeSessionId) updateScrollLockBtn(false);
}

// \x1b[?25l（カーソル非表示）〜 \x1b[?25h（表示）ブロックの分類・破棄ロジック本体は
// cursor-hide-filter.ts の filterCursorHideBlocksPure に切り出した（node:test 検証のため）。
// 分類ルール・alt buffer 素通しの背景コメントもそちらを参照。
// 下のラッパーは terminal の state と純関数の state を橋渡しし、破棄/通過イベントを
// ライブ進捗行抽出（extractAndSetLiveStatus）へ配線するだけ。

export function filterCursorHideShowBlocksForDisplay(id, bytes) {
  const t = terminals.get(id);
  if (!t) return bytes;
  // 観察用の臨時バイパス: DevTools で `window.__bypassCursorHideFilter = true` をセットすると
  // 全バイトをそのまま xterm.js へ流す。OpenCode picker 等が描画反映されない不具合の
  // 原因がこのフィルタの「ステータスバー誤判定」かを実機で確認するための仮説検証用。
  if ((window as any).__bypassCursorHideFilter) {
    t.cursorHideFilterCarry = new Uint8Array(0);
    t.inCursorHideBlock = false;
    t.cursorHideBlockBuf = [];
    t.cursorHideHasAbsPos = false;
    t.cursorHideHasNewline = false;
    return bytes;
  }
  // Grok/Codex は CUP を本文・フルフレーム描画にも使うため素通しする。
  // Claude のメインバッファ上のスピナー除去と OpenCode の alt buffer 保護は維持する。
  if (shouldBypassCursorHideFilterForProvider(sessions.get(id)?.provider)) {
    return bytes;
  }
  const { out, state, events } = filterCursorHideBlocksPure(bytes, {
    carry: t.cursorHideFilterCarry || new Uint8Array(0),
    inBlock: t.inCursorHideBlock || false,
    blockBuf: t.cursorHideBlockBuf || [],
    hasAbsPos: t.cursorHideHasAbsPos || false,
    hasNewline: t.cursorHideHasNewline || false,
    altScreen: t.cursorHideAltScreen || false,
  });
  for (const ev of events) {
    // filter-discard: 従来どおり破棄ブロックからライブ進捗行を抽出。
    // block-passthrough-alt: alt buffer 中は画面にも描くが、ピル表示は従来どおり更新する。
    if (ev.kind === 'filter-discard' || ev.kind === 'block-passthrough-alt') {
      extractAndSetLiveStatus(id, ev.blockBuf);
    }
  }
  t.cursorHideFilterCarry = state.carry;
  t.inCursorHideBlock = state.inBlock;
  t.cursorHideBlockBuf = state.blockBuf;
  t.cursorHideHasAbsPos = state.hasAbsPos;
  t.cursorHideHasNewline = state.hasNewline;
  t.cursorHideAltScreen = state.altScreen;
  return out;
}

// ── スピナー等のライブ進捗行 ───────────────────────────────────────────────
// filterCursorHideShowBlocksForDisplay が破棄するステータスバーブロックから
// 可読テキストを取り出し、#terminal-live-status へ出す。スピナーは毎秒数回
// 更新されるため、更新が LIVE_STATUS_HIDE_MS 途切れたら稼働中→待機表示(idle)へ移す。
// 待機表示でも枠は消さず常時残し、「何も送られていない＝終わっている」を一目で分かるようにする。
const LIVE_STATUS_HIDE_MS = 1500;
// ライブステータス表示（#terminal-live-status）の有効/無効。
// 以前はステータス更新ブロックを「断片で丸ごと上書き」していたため `·ii` / `+49`
// のような断片しか出ず無効化していた（bugfix_live-status-spinner-fragments_2026-06-12.md）。
// 現在は列アドレス（CUP/CUF）でセッションごとの 1 行へ部分更新を適用する再構成方式に
// 置き換え、断片バグが構造的に再発しないため有効化。くるくる自体は Web 側の CSS
// アニメーション（.live-status-state.running）で描くので再構成精度に関係なく必ず回る。
// 再無効化したい場合は false に戻す（退路として残す）。
const LIVE_STATUS_ENABLED = true;
// 待機中に出す完了サマリーの上限。Hub 側で 320 文字に切られて届くが、帯は 1 行なので
// さらに詰める。全文はセッションカードの tooltip 側で読める。
const LIVE_STATUS_DONE_MAX_LEN = 160;
// done-* 修飾クラスの全集合。付け外しを 1 箇所で回すために持つ
// （個別に remove を並べると kind を増やしたときに書き忘れる）。
const DONE_KIND_CLASSES = ['done-success', 'done-failure', 'done-aborted', 'done-needs-action', 'done-unknown'];
const liveStatusDecoder = new TextDecoder('utf-8');

// ステータスバーブロック（絶対カーソル移動 + 部分書き換え）を、セッションごとの
// 仮想 1 行バッファ（列 → 文字のスパース配列）へ適用して全文テキストを組み立てる。
// 部分更新（スピナー記号だけ col1 / `↓` だけ col18 / 末尾だけ col29〜 等）が複数フレームに
// 分かれて来ても、列アドレスで同じ行へ重ね書きするため断片にならず全文が復元される。
function reconstructLiveLine(id, blockBuf): string {
  const t = terminals.get(id);
  if (!t) return '';
  let s = '';
  try { s = liveStatusDecoder.decode(new Uint8Array(blockBuf)); } catch (_) { return ''; }
  if (t.liveLineRow === undefined) t.liveLineRow = null;
  if (!t.liveLineCells) t.liveLineCells = [];
  const cells: string[] = t.liveLineCells;

  let row = t.liveLineRow ?? 1;        // 仮想カーソル行（液晶上の行番号）
  let col = 1;                         // 仮想カーソル列（1-based）
  const chars: string[] = Array.from(s); // コードポイント単位（全角は 1 要素 = 1 セル近似）

  for (let i = 0; i < chars.length; i++) {
    const ch = chars[i];
    if (ch === '\x1b') {
      const next = chars[i + 1];
      if (next === '[') {
        // CSI: パラメータ（0x20-0x3F）を読み、終端バイト（0x40-0x7E = @〜~）で確定
        let j = i + 2;
        let params = '';
        while (j < chars.length && !/[@-~]/.test(chars[j])) { params += chars[j]; j++; }
        const final = chars[j];
        if (final === 'H' || final === 'f') {            // CUP: 絶対位置
          const m = params.match(/^(\d*);?(\d*)$/);
          row = m && m[1] ? parseInt(m[1], 10) : 1;
          col = m && m[2] ? parseInt(m[2], 10) : 1;
        } else if (final === 'C') {                      // CUF: 右移動（実ログに [30C 等）
          col += params ? (parseInt(params, 10) || 1) : 1;
        } else if (final === 'D') {                      // CUB: 左移動
          col = Math.max(1, col - (params ? (parseInt(params, 10) || 1) : 1));
        } else if (final === 'G') {                      // CHA: 列絶対
          col = params ? (parseInt(params, 10) || 1) : 1;
        } else if (final === 'K') {                      // EL: 行消去（対象行のみ）
          if (row === t.liveLineRow) {
            const mode = params ? (parseInt(params, 10) || 0) : 0;
            if (mode === 0) cells.length = Math.min(cells.length, col);          // col 以降を消去
            else if (mode === 2) cells.length = 0;                               // 全消去
            else if (mode === 1) { for (let k = 1; k <= col && k < cells.length; k++) cells[k] = ' '; }
          }
        }
        // m（SGR 色）等その他の終端は読み飛ばすだけ
        i = (final === undefined) ? chars.length : j;
        continue;
      } else if (next === ']') {
        // OSC: BEL か ST（ESC \）まで読み飛ばす
        let j = i + 2;
        while (j < chars.length && chars[j] !== '\x07' && !(chars[j] === '\x1b' && chars[j + 1] === '\\')) j++;
        if (chars[j] === '\x1b') j++;
        i = j;
        continue;
      } else {
        i = i + 1; // 2 バイト ESC: 次を読み飛ばす
        continue;
      }
    }
    if (ch === '\r') { col = 1; continue; }
    if (ch === '\n') { row += 1; continue; }
    if (ch <= '\x1f' || ch === '\x7f') continue; // その他制御文字は無視
    // 印字可能文字
    if (row !== t.liveLineRow) {
      if (ch === ' ') { col += 1; continue; } // 別行への空白書き込み（[17;3H のカーソル退避先）は行を切り替えない
      // 文字・記号の実書き込みでこの行をステータス行として確定（端末スクロール追従）
      t.liveLineRow = row;
      cells.length = 0;
    }
    cells[col] = ch;
    col += 1;
  }

  let out = '';
  for (let k = 1; k < cells.length; k++) out += (cells[k] === undefined ? ' ' : cells[k]);
  out = out.replace(/\s+/g, ' ').trim();
  // 文字・数字を含まない（記号・空白だけの）段階では前回値を維持（''を返す）
  if (!/[\p{L}\p{N}]/u.test(out)) return '';
  return out;
}

export function extractAndSetLiveStatus(id, blockBuf) {
  if (!LIVE_STATUS_ENABLED) return; // 無効時はステータスバーブロックの破棄のみ行い、ライブ行へは出さない
  if (!blockBuf || blockBuf.length === 0) return;
  const text = reconstructLiveLine(id, blockBuf);
  // text が '' でも「ステータス更新フレームが来た」事実＝稼働中なので窓は出し続ける（くるくる継続）。
  setSessionLiveStatus(id, text);
}

// ── provider 別ライブステータス抽出（Codex/Copilot/Cursor 用） ─────────────────
// Claude は filterCursorHideShowBlocksForDisplay がステータスバーブロックを本文から
// 抜き取り、extractAndSetLiveStatus でピル内テキストを埋める。一方 Codex 等は別方式
// （Synchronized Update + 絶対カーソル移動でメインバッファへインライン全画面描画）の
// ため、このブロック抽出に乗らず liveStatusText が空になり「中のテキスト」が出ない。
// そこで本文（xterm バッファ）末尾を走査して進捗行を拾い、同じピルへ流し表示を統一する。
// スピナー回転自体は state=running 由来で別に回るため、ここでは中のテキストだけ補う。

// provider（小文字）→ 抽出関数。Claude は既存のブロック抽出経路を使うため載せない。
const liveStatusExtractors: Record<string, (id: number) => string> = {
  codex: id => extractCodexLiveStatusFromLines(scanBuffer(id, 48)),
  copilot: id => extractCopilotLiveStatusFromLines(scanBuffer(id, 48)),
  'cursor-agent': id => extractCursorAgentLiveStatusFromLines(scanBuffer(id, 64)),
};

// provider 別抽出を 250ms に間引いて実行し、ピル内テキストへ流す。leading 抑制
// （予約中は新規予約しない）で Codex の毎秒大量フレームでもバッファ走査を間引く。
const liveStatusExtractTimers = new Map();
export function scheduleLiveStatusExtract(id) {
  if (!LIVE_STATUS_ENABLED) return;
  if (liveStatusExtractTimers.has(id)) return;
  const provider = String(sessions.get(id)?.provider || '').toLowerCase();
  const extractor = liveStatusExtractors[provider];
  if (!extractor) return; // Claude 等は既存経路に任せる
  liveStatusExtractTimers.set(id, setTimeout(() => {
    liveStatusExtractTimers.delete(id);
    if (!terminals.get(id)) return;
    setSessionLiveStatus(id, extractor(id));
  }, 250));
}

export function setSessionLiveStatus(id, text) {
  const t = terminals.get(id);
  if (!t) return;
  // 再構成済みの綺麗なステータス行からも compact 開始／完了を拾う（生チャンクが分割
  // されて「Compacting conversation」「Conversation compacted」が途切れても、ここで確実
  // に検出できる）。完了マーカーが先に来ることはないので順序判定は不要。
  if (text) {
    if (COMPACT_DETECT_RE.test(text)) noteCompactStart(id);
    else if (COMPACT_DONE_RE.test(text)) noteCompactDone(id);
  }
  if (text) t.liveStatusText = text; // 意味のある全文だけ差し替え（記号だけの中間フレームでは前回値維持）
  // フレームが来た＝稼働中。判定タイマーをリセットして「稼働中」表示へ。
  if (t.liveStatusHideTimer) clearTimeout(t.liveStatusHideTimer);
  // 更新が LIVE_STATUS_HIDE_MS 途切れたらセッション状態ベースの表示へ。枠は消さず常時残す
  // （何も送られていない＝終わっている／承認待ち等を一目で判別できるようにする）。
  t.liveStatusHideTimer = setTimeout(() => {
    const cur = terminals.get(id);
    if (!cur) return;
    cur.liveStatusHideTimer = null;
    if (id === activeSessionId) { const v = liveStatusViewFor(id); renderLiveStatusDom(v.mode, v.text); }
  }, LIVE_STATUS_HIDE_MS);
  if (id === activeSessionId) renderLiveStatusDom('active', t.liveStatusText || '');
}

// ── compact（Claude /compact）専用のライブ表示 ────────────────────────────────
// Claude Code は compact の中間進捗（10%,20%…）を PTY へ出さず 0%→100% に飛ぶため、
// ターミナル内のバーは固まって見える。そこで many-ai-cli 側で経過秒を発番し、ライブ
// 進捗窓に「圧縮中…(Ns)」＋不定形バーを出して「動いている」ことを示す。正確な % の
// 再現はしない（PTY に無いものは作らない）。
const COMPACT_DETECT_RE = /Compacting conversation/i;
// compact 完了時に Claude Code が PTY へ出す確定マーカー。これを拾えば IDLE タイムアウトを
// 待たずに即時解除できる（compact 直後に通常応答が始まるとフレームが途切れず IDLE では
// 解除できないため、確定マーカーが無いと「圧縮中…(Ns)」のまま秒数だけ伸び続ける）。
const COMPACT_DONE_RE = /Conversation compacted/i;
// compact のステータス更新が途切れた（＝完了）とみなすまでの猶予。spinner 再描画間隔より長く。
const COMPACT_IDLE_MS = 1500;
let compactTickTimer: ReturnType<typeof setInterval> | null = null;

// compact 開始を記録し、ライブ表示（不定形バー）を起動する。生チャンク・再構成済み
// ステータス行のどちらから検出しても通れるよう共通化する（チャンク分割での取りこぼし防止）。
function noteCompactStart(id) {
  const t = terminals.get(id);
  if (!t) return;
  const justStarted = t.compactingSince == null;
  if (justStarted) t.compactingSince = Date.now();
  t.compactSeenAt = Date.now();
  if (id === activeSessionId && justStarted) {
    ensureCompactTick();
    renderLiveStatusDom('active', ''); // text は renderLiveStatusDom 側で compact 文言へ差し替え
  }
}

// compact 完了マーカー（"Conversation compacted"）を観測した瞬間に呼ぶ。フレーム途切れ
// による IDLE 解除に頼らず即時で通常表示へ戻す。compact 中でなければ何もしない。
function noteCompactDone(id) {
  const t = terminals.get(id);
  if (!t || t.compactingSince == null) return;
  t.compactingSince = null;
  t.compactDetectTail = '';
  if (id === activeSessionId) {
    stopCompactTick();
    syncLiveStatusDomForActive();
  }
}

// PTY 出力チャンクから compact を追従する。
// 注意: 「Compacting conversation」は compact の最初の数フレームにしか出ず、その後は
// 通常ターンと同じランダムな進行語（Combobulating/Churning/Actioning 等。compact 無しでも
// 出る汎用スピナー語）へ切り替わる。よって「この語が出続ける限り表示」だと 1.5s で消え、
// 長い compact 本体の間ずっと何も出ない。開始を一度捉えたら、以降は内容を問わず当該
// セッションのフレーム到来で生存を更新し（＝処理が続く限り表示）、フレームが
// COMPACT_IDLE_MS 途切れたら完了とみなす（tick 側で判定）。
export function markCompactActivity(id, textChunk) {
  const t = terminals.get(id);
  if (!t) return;
  if (t.compactingSince != null) {
    t.compactSeenAt = Date.now(); // compact 中は任意フレームで延命
    // ただし完了マーカー "Conversation compacted" が同チャンクに来ていたら即解除する。
    // compact 直後に通常応答（Read 等）が始まると PTY フレームが途切れず IDLE 解除が効か
    // ないので、確定マーカーを直接拾う必要がある。チャンク境界分断対策は開始検出と同じ
    // 末尾繰り越し方式。
    if (textChunk) {
      const probe = (t.compactDetectTail || '') + textChunk;
      if (COMPACT_DONE_RE.test(probe)) { noteCompactDone(id); return; }
      t.compactDetectTail = probe.slice(-24);
    }
    return;
  }
  if (!textChunk) return;
  // 検出語「Compacting conversation」は compact 全体で 1 回しか出ない（その後は通常ターンと
  // 同じ汎用スピナー語へ替わる）。この 1 回をチャンク境界で分断されても確実に拾うため、
  // 直前チャンク末尾を前置して判定し、未検出なら末尾だけ次回へ繰り越す。
  const probe = (t.compactDetectTail || '') + textChunk;
  if (COMPACT_DETECT_RE.test(probe)) { t.compactDetectTail = ''; noteCompactStart(id); return; }
  t.compactDetectTail = probe.slice(-24); // 検出語長(23)+余裕ぶんだけ繰り越す
}

// activeSession が compact 中なら経過秒（整数）、そうでなければ null。
function activeCompactElapsedSec(): number | null {
  const id = activeSessionId;
  const t = id != null ? terminals.get(id) : null;
  if (!t || t.compactingSince == null) return null;
  if (Date.now() - t.compactSeenAt > COMPACT_IDLE_MS) {
    t.compactingSince = null;
    t.compactDetectTail = '';
    return null;
  }
  return Math.max(0, Math.floor((Date.now() - t.compactingSince) / 1000));
}

// 経過秒を毎秒更新する単一タイマー。activeSession の compact が解除されたら停止する。
function ensureCompactTick() {
  if (compactTickTimer != null) return;
  compactTickTimer = setInterval(() => {
    const id = activeSessionId;
    const t = id != null ? terminals.get(id) : null;
    if (!t || t.compactingSince == null) { stopCompactTick(); return; }
    if (Date.now() - t.compactSeenAt > COMPACT_IDLE_MS) {
      // compact のステータス更新が途切れた＝完了とみなし、通常表示へ戻す。
      t.compactingSince = null;
      t.compactDetectTail = '';
      stopCompactTick();
      syncLiveStatusDomForActive();
      return;
    }
    renderLiveStatusDom('active', ''); // 経過秒を再計算して再描画
  }, 1000);
}

function stopCompactTick() {
  if (compactTickTimer != null) { clearInterval(compactTickTimer); compactTickTimer = null; }
}

// 現在のピル表示（mode + ラベル）を決める。フレーム流入中はライブテキスト、
// 途切れていればセッション状態（running/waiting/standby/error/disconnected）からラベルを引く。
// これにより「実行中／承認待ち／待機中（＝終わってる）／切断」がピルだけで分かる。
function liveStatusViewFor(sid) {
  const term = terminals.get(sid);
  const streaming = !!(term && term.liveStatusHideTimer);
  if (streaming) return { mode: 'active', text: (term && term.liveStatusText) || '' };
  const state = (sessions.get(sid)?.state as string) || 'standby';
  switch (state) {
    case 'running':      return { mode: 'active',  text: ti18n('live_status_running') };
    case 'waiting':      return { mode: 'waiting', text: ti18n('live_status_waiting') };
    case 'error':        return { mode: 'idle',    text: ti18n('live_status_error') };
    case 'disconnected': return { mode: 'idle',    text: ti18n('live_status_disconnected') };
    default: {
      // standby ＝ 待機中（送信待ち）。直前のターンが完了サマリーを出していれば、
      // 汎用ラベルより「何が終わったか」を優先する。端末側は CLI が描いた本文が
      // 流れていくだけなので（hub-marker-filter.ts の案 J）、ここが「直前のターンが
      // どう終わったか」を残す唯一の表示口になる。
      const done = doneSummaryDisplayText(getDoneSummary(sid), LIVE_STATUS_DONE_MAX_LEN);
      if (done) return { mode: 'done', text: done };
      return { mode: 'idle', text: ti18n('live_status_idle') };
    }
  }
}

// 帯の先頭に出す状態記号。形も意味づけもセッション帯（タブ）・サイドバーのカードと
// 共有する（session-list.ts の stateActivityDecoration / stateIconSvgHtml）＝帯だけが
// 別の記号で状態を描くと、同じセッションがタブと帯で違う状態に見える。
// ここが決めるのは「どの記号を、どのクラスで出すか」だけで、色と動きは CSS
// （terminal.css の .live-status-state）が持つ。
function liveStatusIconView(mode: string): { iconKind: string; classes: string[] } {
  // フレーム流入中・compact 中は、セッション状態がまだ running へ切り替わっていなくても
  // 回る輪にする。帯は「動いているか止まったか」を見る場所なので、ここだけは
  // セッション状態より流入の有無を優先する（記号を静止させない）。
  // ここはフレームごとに通るので、この場合は付帯状態の判定まで走らせない。
  if (mode === 'active') return { iconKind: 'ring', classes: ['live-status-state', 'running'] };
  const ses = activeSessionId !== null ? sessions.get(activeSessionId) : null;
  if (!ses) return { iconKind: 'dot', classes: ['live-status-state'] };
  const activity = stateActivityDecoration(ses);
  const classes = ['live-status-state'];
  if ((ses.state as string) === 'running') classes.push('running');
  // 付帯状態（承認待ち・入力待ち・子起動の確認待ち・workflow）は帯もタブと同じクラス名で
  // 出す。色の対応表は CSS 側に 1 つだけ置く。
  if (activity.className) classes.push(activity.className);
  return { iconKind: activity.iconKind, classes };
}

// ライブ進捗窓の描画。mode: 'active'（実行中・記号が回る）/ 'waiting'（アンバー・承認待ち）/
// 'idle'（グレー・記号は静止・状態ラベル／枠は残す）/ 'done'（直前ターンの完了サマリー）/
// 'hidden'（アクティブセッション無し時のみ）。
function renderLiveStatusDom(mode, text) {
  const el = document.getElementById('terminal-live-status');
  if (!el) return;
  const textEl = el.querySelector('.live-status-text') as HTMLElement | null;
  const barEl = el.querySelector('.live-compact-bar') as HTMLElement | null;
  const iconEl = el.querySelector('.live-status-state') as HTMLElement | null;
  if (!LIVE_STATUS_ENABLED || mode === 'hidden') {
    el.hidden = true;
    el.classList.remove('idle', 'waiting', 'done', ...DONE_KIND_CLASSES);
    if (textEl) textEl.textContent = '';
    if (iconEl) { iconEl.className = 'live-status-state'; iconEl.innerHTML = ''; delete iconEl.dataset.iconKind; }
    if (barEl) barEl.hidden = true;
    syncLiveStatusLongproc();
    return;
  }
  // compact 中は経過秒ラベル＋不定形バーへ差し替える。active の特殊形として扱い、
  // idle/waiting には落とさない（処理中であることを優先表示）。
  const compactSec = activeCompactElapsedSec();
  if (compactSec != null) {
    mode = 'active';
    text = ti18n('live_status_compacting', { sec: compactSec });
  }
  el.hidden = false;
  el.classList.toggle('idle', mode === 'idle');
  el.classList.toggle('waiting', mode === 'waiting');
  el.classList.toggle('done', mode === 'done');
  // 成否は記号（doneSummaryIcon）だけでも読めるが、色でも区別できるよう kind をクラスへ出す。
  const doneKind = mode === 'done' && activeSessionId !== null
    ? `done-${doneSummaryKindSuffix(getDoneSummary(activeSessionId)?.kind)}`
    : '';
  for (const cls of DONE_KIND_CLASSES) el.classList.toggle(cls, cls === doneKind);
  if (iconEl) {
    // 1Hz で呼ばれるので、変わっていないときは DOM に触らない（SVG を毎秒作り直すと
    // running の回転アニメーションが先頭へ巻き戻って、記号が止まって見える）。
    const view = liveStatusIconView(mode);
    const cls = view.classes.join(' ');
    if (iconEl.className !== cls) iconEl.className = cls;
    if (iconEl.dataset.iconKind !== view.iconKind) {
      iconEl.dataset.iconKind = view.iconKind;
      iconEl.innerHTML = stateIconSvgHtml(view.iconKind);
    }
  }
  if (barEl) barEl.hidden = (compactSec == null);
  if (textEl && textEl.textContent !== text) textEl.textContent = text || '';
  syncLiveStatusLongproc();
}

// 長時間処理中インジケータ（ライブ帯の右側・パレットボタンの左隣）。
// アクティブセッションが running に入ってからの経過と、provider transcript の停滞を
// 見て「⚠ 長時間処理中 38m」「⚠ 応答が進んでいません 12m」を帯の右側へ出す。
// しきい値と重大度の判定は longproc.ts が正本で、サイドバーのカードバッジ
// （session-list.ts の cardLiveRowHtml）と完全に同じ基準を使う。
// ライブ帯はアクティブセッションぶんしか表示しないため、追跡もアクティブ分だけ持つ。
const liveStatusRunningSince = new Map<number, number>();
const liveStatusMobileMql = (typeof window !== 'undefined' && typeof window.matchMedia === 'function')
  ? window.matchMedia('(max-width: 720px)') : null;

function isLiveStatusMobileViewport(): boolean {
  return !!liveStatusMobileMql?.matches;
}

export function syncLiveStatusLongproc(): void {
  const el = document.getElementById('terminal-live-status');
  if (!el) return;
  const id = activeSessionId;
  const ses = id != null ? sessions.get(id) : null;
  const state = ses ? (ses.state as string) : null;
  const lp = el.querySelector('.live-status-longproc') as HTMLElement | null;
  // running 以外（standby/waiting/error/切断）は追跡を捨てて非表示にする。
  if (id == null || state !== 'running') {
    if (id != null) liveStatusRunningSince.delete(id);
    if (lp) lp.hidden = true;
    return;
  }
  let since = liveStatusRunningSince.get(id);
  if (!since) { since = Date.now(); liveStatusRunningSince.set(id, since); }
  const now = Date.now();
  const sec = Math.max(0, Math.floor((now - since) / 1000));
  const status = longprocStatus(sec, ses?.transcript_grew_at, now, hasActiveHubWorkflow(id, now));
  let badge = lp;
  if (!badge) {
    badge = document.createElement('span');
    badge.className = 'live-status-longproc';
    // パレットボタンの左隣へ置く（パレットは buildUI で末尾に append される）。
    const paletteBtn = el.querySelector('.live-status-palette-btn');
    if (paletteBtn) el.insertBefore(badge, paletteBtn); else el.appendChild(badge);
  }
  if (status.level === 'none') { badge.hidden = true; return; }
  const stalled = status.level === 'stalled';
  const dur = formatLongprocDuration(stalled ? status.stalledSec : status.elapsedSec);
  const fullLabel = stalled
    ? `⚠ ${ti18n('card_stalled_label')} ${dur}`
    : `⚠ ${ti18n('card_longproc_label')} ${dur}`;
  // スマホ幅は帯が狭いので記号 + 経過だけにする（何分かが最も知りたい情報）。
  const label = isLiveStatusMobileViewport() ? `⚠${dur}` : fullLabel;
  if (badge.textContent !== label) badge.textContent = label;
  const cls = longprocBadgeClass('live-status-longproc', status.level);
  if (badge.className !== cls) badge.className = cls;
  const tip = stalled ? ti18n('card_stalled_title') : ti18n('card_longproc_title');
  if (badge.title !== tip) badge.title = tip;
  badge.hidden = false;
}

// セッション切替・状態変化時に、アクティブセッションの現在状態を DOM へ反映する。
// 枠は常時表示。アクティブセッションが無いときだけ枠ごと消す(hidden)。
export function syncLiveStatusDomForActive() {
  if (activeSessionId === null || !terminals.get(activeSessionId)) { stopCompactTick(); renderLiveStatusDom('hidden', ''); return; }
  // 切替先が compact 中なら経過秒タイマーを再開（非アクティブ中は tick を回していないため）。
  if (activeCompactElapsedSec() != null) ensureCompactTick();
  const v = liveStatusViewFor(activeSessionId);
  renderLiveStatusDom(v.mode, v.text);
}

// \r の直後へ \x1b[K（EL）を挿入して行末の残留を防ぐ本体は、node:test で検証できる
// よう cr-erase-filter.ts の filterBareCarriageReturnPure に切り出した。挿入の目的・
// alternate screen 中に挿入しない理由（Claude は alt buffer 上で「1 行描く → \r →
// カーソル下移動」と描くため、EL を入れると描いた行を毎回消してしまう）もそちら参照。
// 下のラッパーは terminal の state と純関数の state を橋渡しするだけ。
export function filterBareCarriageReturnForDisplay(id, bytes) {
  const t = terminals.get(id);
  if (!t) return bytes;
  const { out, state } = filterBareCarriageReturnPure(bytes, {
    carry: t.crFilterCarry || new Uint8Array(0),
    altScreen: t.crFilterAltScreen || false,
  });
  t.crFilterCarry = state.carry;
  t.crFilterAltScreen = state.altScreen;
  return out;
}

export function writePTYChunk(id, term, bytes, onFlush) {
  const t = terminals.get(id);
  const startupStartedAt = String(sessions.get(id)?.started_at || '');
  if (t) t.mouseMode = scanMouseModePure(bytes, t.mouseMode || initialMouseModeTrackerState());
  const hasScreenClearSeq = detectScreenClearSeqForAutoScroll(id, bytes);
  // Codex 等の同期描画（CSI ? 2026 h/l）は xterm.js が完成画面まで保留する。
  // ここで除去すると途中フレームが露出し、再描画が上から下へ流れて見えるため通す。
  const displayBytes = filterBareCarriageReturnForDisplay(id, filterCursorHideShowBlocksForDisplay(id, filterEraseScrollbackForDisplay(id, filterReverseVideoForDisplay(id, filterHubMarkersForDisplay(id, bytes)))));
  const wrappedFlush = () => {
    // Only displayed cells end startup feedback. Empty/control-only writes do not.
    if (t && terminals.get(id) === t && String(sessions.get(id)?.started_at || '') === startupStartedAt &&
        !t.startupOutputPainted && startupStartedAt && terminalHasVisibleContent(term)) {
      t.startupOutputPainted = true;
      sessionStartups.outputPainted({ id, startedAt: startupStartedAt });
    }
    if (hasScreenClearSeq) snapToBottomAfterScreenClear(id);
    primeScrollbarVisibility(term.element);
    // 入力送信時点では疑似位置を動かさない。xterm が PTY 応答を描画し終え、可視本文が
    // 実際に変わった場合だけ pending の 1 ノッチを確定する。
    if (hasPendingAltScrollNotch(id)) {
      confirmAltScrollNotch(id, captureTerminalScreenSnapshot(t || { term }));
    }
    // 代替画面への出入り（ESC[?1049h / l）は PTY 出力で起きるので、flush ごとに
    // 疑似レールの表示条件を取り直す。
    updateAltScrollRail(id);
    // 観測の記録点（挙動は変えない）。描画が終わった画面にタグの文字が並んでいないかを、sink が見る。
    probe('marker.screen', () => ({ sessionId: id, term }));
    if (onFlush) onFlush();
  };
  if (displayBytes.length === 0) {
    wrappedFlush();
    return;
  }
  if (t?.clearBeforeReplay) {
    // 直前の表示を消してから履歴を書き終えるまでを 1 つの同期描画（CSI ? 2026 h/l）にし、
    // 空の画面と、履歴が上から流れる途中を見せない。
    t.clearBeforeReplay = false;
    term.write('\x1b[?2026h', () => { try { term.clear(); } catch (_) {} });
    term.write(displayBytes);
    term.write('\x1b[?2026l', wrappedFlush);
    return;
  }
  // xterm.js accepts Uint8Array directly. Keeping bytes intact here avoids a
  // shared streaming TextDecoder carrying a partial UTF-8 sequence from one
  // session into another session's output.
  term.write(displayBytes, wrappedFlush);
}

// ---- バッファスキャン共通 ----

export function scanBuffer(id, limit?: number) {
  const t = terminals.get(id);
  if (!t || !t.term.buffer) return [];
  const buf = t.term.buffer.active;
  const start = (limit != null) ? Math.max(0, buf.length - limit) : 0;
  const lines = [];
  for (let i = start; i < buf.length; i++) {
    lines.push(buf.getLine(i)?.translateToString(true) || '');
  }
  return lines;
}

// ---- resize ----

// 直近に PTY へ通知できた寸法（session_id -> "COLSxROWS"）。
//
// 寸法が変わっていない pty_resize でも PTY には SIGWINCH が届き、TUI は画面を
// 作り直す。Ink 系（Claude Code）の再描画は ESC[H から viewport を上書きする方式で、
// 収まらない分は下端のスクロールで scrollback へ押し出されるため、同じ本文が
// 何度も積み上がる（2026-08-14 実測: 1 応答が 4 回書き直され画面に重複）。
// 承認バーの表示・非表示は syncPtySizeToViewportAfterLayout が「未通知かもしれない」
// 理由で無条件送信していたが、送れたことを覚えておけば無条件にする必要は無い。
// 送信できたときだけ記録し、WS 断・他 UI 発の resize では捨てて再送を許す。
const lastSentPtySize = new Map<number, string>();

export function forgetSentPtySize(sessionId?: number) {
  if (sessionId === undefined) lastSentPtySize.clear();
  else lastSentPtySize.delete(sessionId);
}

// 一時観測（instrumentation.json の terminal-grid-divergence）: 定期サンプラーが
// 「xterm の実寸」と「PTY へ通知できた実寸」のずれを測るための読み取り専用アクセサ。
// 原因が確定したら撤去する。
export function debugLastSentPtySize(sessionId: number): string {
  return lastSentPtySize.get(sessionId) || '';
}

// 一時観測: 「送ろうとした寸法」と「実際に送れたか」を分けて記録する。
// dedup / ws-closed で送られなかったときは xterm 側だけが動いた可能性がある。
function probeSendOutcome(sessionId, cols, rows, reason, outcome) {
  try {
    probe('geo.send', () => ({
      sessionId,
      cols,
      rows,
      reason,
      outcome,
      lastSent: lastSentPtySize.get(sessionId) || '',
    }));
  } catch (_) {}
}

export function sendResize(sessionId, cols, rows, reason = 'unknown', resizeIdentity: any = null) {
  // 別窓タブモードは端末を表示しない（マルチだけは端末を並べるので、別窓グリッドと同じく送る）。
  // 表示していない端末の寸法で PTY を動かさない。plan_detached-tab-windows.md C2
  if (isDetachedTabView() && detachedTabName() !== 'multi') return;
  if (!ws || ws.readyState !== WebSocket.OPEN) {
    probeSendOutcome(sessionId, cols, rows, reason, 'ws-closed');
  }
  if (ws && ws.readyState === WebSocket.OPEN) {
    const size = `${cols}x${rows}`;
    if (lastSentPtySize.get(sessionId) === size) {
      probeSendOutcome(sessionId, cols, rows, reason, 'dedup');
      return;
    }
    probeSendOutcome(sessionId, cols, rows, reason, 'sent');
    ws.send(JSON.stringify({ type: 'pty_resize', session_id: sessionId, cols, rows }));
    lastSentPtySize.set(sessionId, size);
    // SIGWINCH を受けた TUI（Codex 等）はトランスクリプト全体を再描画する。
    // 直後のバーストを一括描画して、全文が上から下へ流れて見えるのを防ぐ。
    beginLiveOutputBatchForResize(sessionId);
  }
}

export function claimPtyResizeOwnership(sessionId) {
  if (!ws || ws.readyState !== WebSocket.OPEN) return;
  const t = terminals.get(sessionId);
  const message: any = { type: 'ui_active_session', session_id: sessionId };
  if (canFitTerminal(t)) {
    message.cols = t.term.cols;
    message.rows = t.term.rows;
  }
  ws.send(JSON.stringify(message));
}

export function applyRemotePtyResize(sessionId, cols, rows) {
  const id = Number(sessionId || 0);
  const nextCols = Number(cols || 0);
  const nextRows = Number(rows || 0);
  if (!id || nextCols <= 0 || nextRows <= 0) return;
  const t = terminals.get(id);
  if (!t || !t.term) return;
  // Hub が pty_resize を broadcast してきた = PTY へ SIGWINCH が届いた直後。
  // 他 UI 発の resize でも TUI の全画面再描画バーストが来るため一括描画する。
  beginLiveOutputBatchForResize(id);
  // PTY の実寸はこの値になった。以後の同値送信は不要（重複再描画を増やすだけ）。
  lastSentPtySize.set(id, `${nextCols}x${nextRows}`);
  try {
    probe('geo.apply', () => ({
      sessionId: id,
      ptyCols: nextCols,
      ptyRows: nextRows,
      cols: t.term.cols,
      rows: t.term.rows,
      applied: !(t.term.cols === nextCols && t.term.rows === nextRows),
    }));
  } catch (_) {}
  if (t.term.cols === nextCols && t.term.rows === nextRows) return;
  const wasAtBottom = isTerminalAtBottom(t) || t.autoScroll;
  try {
    t.term.resize(nextCols, nextRows);
    if (wasAtBottom) {
      t.autoScroll = true;
      t.term.scrollToBottom();
      syncViewportScrollbarToBottom(t);
      if (id === activeSessionId) updateScrollLockBtn(false);
    }
  } catch (_) {}
}

export function canFitTerminal(t) {
  if (!t || !t.container || !t.container.isConnected) return false;
  if (!t.term || !t.term.element || !t.term.element.isConnected) return false;
  // display:none などで非表示状態だと offsetParent が null になり、幅も 0 になる。
  // この状態で fitAddon.fit() を呼ぶと cols が 1 桁台に潰れ、表示復帰後も narrow なまま残るので除外。
  if (t.container.offsetWidth <= 0 || t.container.offsetHeight <= 0) return false;
  return true;
}

export let lastDevicePixelRatio = window.devicePixelRatio || 1;
export let suppressPtyResizeUntil = 0;

export function suppressPtyResizeForInputLayout(durationMs = 300) {
  suppressPtyResizeUntil = Math.max(suppressPtyResizeUntil, Date.now() + durationMs);
}

export function clearSuppressPtyResize() {
  suppressPtyResizeUntil = 0;
}

export function isPtyResizeSuppressed() {
  return Date.now() < suppressPtyResizeUntil;
}

// 承認バー（action-bar）等の確定的なレイアウト変更後に、縮小/復帰した実 viewport の
// 行数を PTY(SIGWINCH) へ 1 回だけ反映して Codex 等を実サイズへ同期させる。
//
// 背景: 承認バー表示中に PTY リサイズを長時間抑制すると、Codex は元の（高い）行数の
// まま main buffer 上へ絶対位置で composer を再描画し続け、縮んだ viewport の下端を
// はみ出すたびにスクロールして空行が scrollback へ大量に化石化する（表示がまばらに
// なる）。そこでレイアウトが落ち着いた後に現在の viewport サイズを確実に送って不一致
// を解消する。fitTerminalPreservingBottom は抑制中でも「見た目のフィット」で xterm の
// 行数を縮めるため local 側は既に縮小済みのことがある。差分ではなく現在サイズを無条件
// に送る（reassertActivePtySize と同方針）。連続呼び出しは 1 本のタイマーへ束ねる。
let settlePtyResizeTimer: any = null;
let pendingLayoutResize: { id: number; stick: boolean; reason: string; identity?: any } | null = null;
export function syncPtySizeToViewportAfterLayout(id, stick = true, delayMs = 400, reason = 'settle-after-layout', identity: any = null) {
  pendingLayoutResize = { id, stick, reason, identity };
  if (settlePtyResizeTimer) { clearTimeout(settlePtyResizeTimer); settlePtyResizeTimer = null; }
  settlePtyResizeTimer = setTimeout(() => {
    settlePtyResizeTimer = null;
    const pending = pendingLayoutResize;
    pendingLayoutResize = null;
    if (!pending || pending.id !== activeSessionId) return;
    const t = terminals.get(pending.id);
    if (!canFitTerminal(t)) return;
    clearSuppressPtyResize();
    if (pending.stick) t.autoScroll = true;
    fitTerminalPreservingBottom(t, pending.id, true);
    // local が既に縮小済みでも Codex へ未通知の可能性があるため無条件に送る。
    sendResize(pending.id, t.term.cols, t.term.rows, pending.reason, pending.identity);
    // Codex は SIGWINCH で全画面再描画しスクロールが飛ぶため、確定後に最下部へ張り直す。
    if (pending.stick) scrollTerminalToBottomSoon(pending.id, { force: true, passes: 2, startedAt: Date.now() });
  }, delayMs);
}

export function refitAllTerminals(refreshRows = false) {
  terminals.forEach((t, id) => {
    if (!canFitTerminal(t)) return;
    const prevCols = t.term.cols;
    const prevRows = t.term.rows;
    fitTerminalPreservingBottom(t, id);
    if (refreshRows && t.term.rows > 0) {
      t.term.refresh(0, t.term.rows - 1);
    }
    if (t.term.cols !== prevCols || t.term.rows !== prevRows) {
      sendResize(id, t.term.cols, t.term.rows, 'refit-all');
    }
  });
}

export let _resizeRafPending = false;
export const resizeObserver = new ResizeObserver(() => {
  if (_resizeRafPending) return;
  _resizeRafPending = true;
  requestAnimationFrame(() => {
    _resizeRafPending = false;
    if (activeSessionId === null) return;
    const t = terminals.get(activeSessionId);
    if (!canFitTerminal(t)) return;
    const prevCols = t.term.cols;
    const prevRows = t.term.rows;
    const shouldFollowBottom = terminalBottomFollow.id === activeSessionId
      && lastTerminalManualScrollAt <= terminalBottomFollow.startedAt;
    if (shouldFollowBottom) {
      t.autoScroll = true;
    }
    fitTerminalPreservingBottom(t, activeSessionId);
    if (t.term.cols !== prevCols || t.term.rows !== prevRows) {
      if (!isPtyResizeSuppressed()) {
        sendResize(activeSessionId, t.term.cols, t.term.rows, 'resize-observer');
      }
    }
    if (shouldFollowBottom) {
      try { t.term.scrollToBottom(); syncViewportScrollbarToBottom(t); } catch (_) {}
      updateScrollLockBtn(false);
    }
  });
});

export const termArea = document.getElementById('terminal-area');
if (termArea) resizeObserver.observe(termArea);

window.addEventListener('resize', () => {
  const dpr = window.devicePixelRatio || 1;
  if (Math.abs(dpr - lastDevicePixelRatio) < 0.001) return;
  lastDevicePixelRatio = dpr;
  refitAllTerminals(true);
});

// フォーカス復帰時は visual fit のみ行い、実寸が変わった場合だけ resize を送る。
// サイズ権の取得はセッション操作または入力時に行うため、複数 UI がフォーカス移動
// だけで互いの PTY サイズを押し付け合うことはない。
export function reassertActivePtySize() {
  if (activeSessionId === null) return;
  if (isPtyResizeSuppressed()) return;
  const t = terminals.get(activeSessionId);
  if (!canFitTerminal(t)) return;
  const prevCols = t.term.cols;
  const prevRows = t.term.rows;
  fitTerminalPreservingBottom(t, activeSessionId);
  if (t.term.cols !== prevCols || t.term.rows !== prevRows) {
    sendResize(activeSessionId, t.term.cols, t.term.rows, 'reassert-active');
  }
}

window.addEventListener('focus', reassertActivePtySize);
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) reassertActivePtySize();
});
