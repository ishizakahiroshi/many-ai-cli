// ESM entry point (generated). Imports modules in original load order for side effects.
// boot-guard は必ず最初に import する（最初に評価され、ほかのモジュールの評価中の例外を受け取る）。
// 最後の文の markAppEntryEvaluated() と合わせて scripts/check-web-module-init.mjs が CI で確かめる。
import { markAppEntryEvaluated } from './app/boot-guard.js';
import './i18n.js';
import './app/util.js';
import './app/user-prefs.js';
import './app/state.js';
import './app/multi-pane.js';
import './app.js';
import './app/session-list.js';
import './app/path-links.js';
import './app/terminal.js';
import './app/history-viewer.js';
import './app/settings.js';
import './app/ws-client.js';
import './app/approval-parser.js';
import './app/approval-ui.js';
import './app/approval.js';
import './app/approval-queue-tab.js';
import './app/session-swipe.js';
import './app/chat-history.js';
import './app/attachments.js';
import './app/spawn-panel.js';
import './app/provider-manager.js';
import './app/voice.js';
import './app/git-view.js';
import './app/review-view.js';
import './app/files-view.js';
import { initFlexiblePaneViews } from './app/flexible-pane-views.js';
import './app/pane-placement-menu.js';
import './app/pwa.js';
import { initTokenStatusbar } from './app/token-statusbar.js';
import { initDetachedGridMode } from './app/detached-grid.js';
import { initDetachedTabMode } from './app/detached-view.js';
import { initServerModal } from './app/server-modal.js';
import { initWorkflowProgress } from './app/workflow-modal.js';
import { initLiveStatusColor } from './app/live-status-color.js';
import { initMobileConnect } from './app/mobile-connect.js';
import { initHostExpose } from './app/host-expose.js';
import { applyHostActionVisibility } from './app/host-actions.js';
import { initRemoteAuth } from './app/remote-auth.js';
import { initActionBarResize } from './app/action-bar-resize.js';
import { initApprovalDock } from './app/approval-dock.js';
import { initSessionSearchPalette } from './app/session-search-palette.js';
import { initShortcutHelp } from './app/shortcut-help.js';
import { initFirstRunTour } from './app/first-run-tour.js';
import { initHistoryLite } from './app/history-lite.js';
import { initMobileShortNudge } from './app/mobile-short-nudge.js';
import { initMobileApprovalOnly } from './app/mobile-approval-only.js';
import { initBugReportModal } from './app/bug-report-modal.js';
import { initSubscriptions } from './app/subscriptions.js';
import { initTabBarOrder } from './app/tab-bar-order.js';
import { initInputToolsOrder } from './app/input-tools-order.js';
import { initUiSide } from './app/ui-side.js';
import { initLayoutPreset } from './app/layout-preset.js';
import { initSessionListTabLayout } from './app/session-list-tab-layout.js';
import { initSessionStrip } from './app/session-strip.js';
import { initProviderDeclarations } from './app/provider-store.js';
// ステータスバー初期化（/api/user-prefs から enabled を読む）
initTokenStatusbar();
// detached-grid モード判定（/?view=detached-grid の場合のみ初期化）
initDetachedGridMode();
// タブ 1 枚・作業メモの別窓（/?view=detached-tab）。本体の窓では窓どうしの連絡と右クリックの配線
initDetachedTabMode();
// 🖥 Server モーダル（内蔵リモート接続）の配線
initServerModal();
// Workflow ライブ進捗ピル + モーダルのポーリング開始
initWorkflowProgress();
// ライブステータス帯の配色パレット（右端ボタン）を構築 + 保存色を適用
initLiveStatusColor();
// ヘッダーの Web メニュー（Hub 自体への操作）を初期化
// 📱 モバイル接続ウィザード（QR）の配線
initMobileConnect();
// 🌐 外部公開（Tailscale serve）トグル＋状態ドットの配線
initHostExpose();
// 🔒 リモートアクセス保護（全アクセス失効 / 任意 PIN / PIN ログイン）の配線
initRemoteAuth();
// 離れた画面では、この PC のデスクトップで何かを開くボタン（フォルダを開く・参照…など）を隠す
applyHostActionVisibility();
// 質問エリア（#action-bar）の上端ドラッグで縦に伸縮
initActionBarResize();
// 質問エリアの下端を入力欄・添付欄の帯まで下げる（デスクトップのみ・ターミナルを覆わない）
initApprovalDock();
initSessionSearchPalette();
initShortcutHelp();
initFirstRunTour();
initHistoryLite();
initMobileShortNudge();
initMobileApprovalOnly();
initBugReportModal();
// Settings > Subscriptions（複数サブスクリプションの登録・ログイン・有効/無効）
initSubscriptions();
// 統合タブバーのタブをドラッグ&ドロップで並べ替え（順序は localStorage 保存）
initTabBarOrder();
// 画面の配置の型（下寄せ / 上寄せ）を読み body のクラスへ反映（localStorage 保存）。
// 入力欄のボタンは帯の位置から座標を決めるので、ボタンの初期化より先に型を反映しておく。
initLayoutPreset();
// 入力欄の下段ボタン列をドラッグ&ドロップで並べ替え（順序は localStorage 保存）
initInputToolsOrder();
// 操作系（カード列 / 入力欄ツール / ✕）の左右位置（localStorage 保存）
initUiSide();
// サイドバーのタブを横一列にするか左の縦レールにするか（localStorage 保存）
initSessionListTabLayout();
// 端末の上のセッション帯（いま開いている箱のセッション一覧 + 高さの掴み帯）
initSessionStrip();
initFlexiblePaneViews();
// provider ごとの宣言（名前・頭文字・並び順・使用量リンクなど）を Hub から取る。取れたら画面を描き直す
initProviderDeclarations();
// ここまで評価が届いたら初期化は完了。これより後に文を足さない（足した文の例外は、
// 「画面を読み込めませんでした」の表示に乗らない）。
markAppEntryEvaluated();
