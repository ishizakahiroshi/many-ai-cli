// --- ESM imports (generated) ---
import { t } from '../i18n.js';
import { apiFetch, showToast, withAssetTicket } from './util.js';
import { HOST_ONLY_REASON_KEY, hostActionsAvailable } from './host-actions.js';
import { sessions } from './state.js';
import { FilesTabManager, FilesPreview, resolveLiveSessionId } from './files-view.js';
import { saveTextToMemo } from './memo-model.js';
import { openDetachedFileWindow } from './detached-view-mode.js';
import type { DetachedWindowSize } from './detached-view-mode.js';
import {
  findPathCandidates,
  foldSlashDisk,
  isAbsolutePath,
  trimTerminalPathCandidate,
} from './path-detect.js';

export {
  ABS_UNIX_PATH_RE,
  ABS_WIN_PATH_RE,
  REL_PATH_RE,
  findPathCandidates,
  foldSlashDisk,
  isAbsolutePath,
  isLikelyRelPath,
  isTerminalPathStartBoundary,
  stripTerminalLineSuffix,
  trimTerminalPathCandidate,
  trimWindowsPathCandidate,
} from './path-detect.js';

// Extracted from app.js. Keep classic-script global scope; no module wrapper.

// ---- ターミナルパスリンクポップアップ ----

export let pathPopupEl = null;
export let pathPopupHideTimer = null;

export function cancelPathPopupHideTimer() {
  if (pathPopupHideTimer) {
    clearTimeout(pathPopupHideTimer);
    pathPopupHideTimer = null;
  }
}

export function getOrCreatePathPopup() {
  if (pathPopupEl) return pathPopupEl;
  pathPopupEl = document.createElement('div');
  pathPopupEl.id = 'path-link-popup';
  pathPopupEl.className = 'path-link-popup';
  pathPopupEl.addEventListener('mouseenter', () => { cancelPathPopupHideTimer(); });
  pathPopupEl.addEventListener('mouseleave', () => { scheduleHidePathPopup(); });
  pathPopupEl.addEventListener('mousedown', (e) => { e.stopPropagation(); });
  pathPopupEl.addEventListener('click', (e) => { e.stopPropagation(); });
  pathPopupEl.addEventListener('contextmenu', (e) => { e.stopPropagation(); });
  document.body.appendChild(pathPopupEl);
  return pathPopupEl;
}

export function scheduleHidePathPopup() {
  if (pathPopupHideTimer) clearTimeout(pathPopupHideTimer);
  pathPopupHideTimer = setTimeout(() => {
    if (pathPopupEl) pathPopupEl.hidden = true;
    pathPopupHideTimer = null;
  }, 300);
}

export async function copyPathText(text, anchor) {
  if (!text) return;
  await navigator.clipboard.writeText(text);
  showToast(t('copied_to_clipboard'), anchor);
}

export function isImagePath(filePath) {
  return /\.(png|jpe?g|gif|webp|bmp)$/i.test(String(filePath || '').trim());
}

export function isVideoPath(filePath) {
  return /\.(mp4|webm|ogv|mov|m4v)$/i.test(String(filePath || '').trim());
}

export function isMediaPath(filePath) {
  return isImagePath(filePath) || isVideoPath(filePath);
}

export function isTextPath(filePath) {
  const path = String(filePath || '').trim();
  if (/(^|[\\/])(Dockerfile|Makefile|README|LICENSE|CHANGELOG|NOTICE)$/i.test(path)) return true;
  return /\.(txt|md|markdown|rst|log|json|jsonl|yaml|yml|toml|ini|cfg|conf|env|csv|tsv|xml|html?|css|scss|sass|less|js|mjs|cjs|jsx|ts|tsx|vue|go|rs|py|rb|php|java|kt|kts|c|cc|cpp|cxx|h|hh|hpp|cs|sh|bash|zsh|fish|ps1|psm1|bat|cmd|sql|graphql|gql|proto|diff|patch|gitignore|gitattributes|editorconfig)$/i.test(path);
}

// MANY-AI-CLI 内蔵プレビューが扱える拡張子（バックエンド /api/files-content の許可リストと一致させること）
export function isAnyAiCliPreviewable(filePath) {
  return isTextPath(filePath) || isMediaPath(filePath);
}

export function getFilesAssetUrl(absPath, sessionId) {
  const sessionQs = sessionId ? `&session=${encodeURIComponent(sessionId)}` : '';
  // 画像・動画は header を付けられないので読み取り専用の券を付ける。token は属性に載せない（F-WEB-07）。
  return withAssetTicket(`/api/files-asset?path=${encodeURIComponent(absPath)}${sessionQs}`);
}

export function getFilesDownloadUrl(absPath, sessionId) {
  const sessionQs = sessionId ? `&session=${encodeURIComponent(sessionId)}` : '';
  return withAssetTicket(`/api/files-download?path=${encodeURIComponent(absPath)}${sessionQs}`);
}

export function getPathOpenItem(filePath, sessionId) {
  // 種別を問わず OS 既定の関連付けアプリで開く（画像・動画・テキスト・その他で挙動は同一）。
  return { icon: '🚀', key: 'link_open_default', action: () => callOpenApi('/api/open-default-file', filePath, 'link_open_default_error', sessionId) };
}

// pathContext: filesRoot / projectKey / relativeBase に加え、hideSaveToMemo（真なら「作業メモに保存」を出さない）と
// hideOpenInApp（真なら「MANY-AI-CLI で開く」を出さない）を受ける。作業メモ内のパスが使う（memo-panel.ts）。
export function showPathPopup(filePath, clientX, clientY, sessionId, pathType = 'file', extraItems: any[] = [], pathContext: any = {}) {
  cancelPathPopupHideTimer();
  const popup = getOrCreatePathPopup();
  popup.innerHTML = '';
  popup.hidden = false;
  const context = pathContext && typeof pathContext === 'object' ? pathContext : {};

  const items = [];
  const isDir = pathType === 'dir';
  // 呼び出し側固有の操作は、既存の共通メニューへ任意に追加する。
  if (Array.isArray(extraItems)) items.push(...extraItems);
  if (!isDir && isAnyAiCliPreviewable(filePath)) {
    if (!context.hideOpenInApp) items.push({
      icon: '📖',
      key: 'link_open_any_ai_cli',
      action: () => {
        const ses = sessions.get(sessionId);
        const sessionCwd = ses?.cwd || '';
        const filesRoot = context.filesRoot || sessionCwd;
        if (!filesRoot) { showToast(t('link_open_error')); return; }
        const projectKey = context.projectKey || basenameForPath(filesRoot) || filesRoot;
        FilesTabManager.openFilesTabAtFile(sessionId, projectKey, filesRoot, filesRoot, filePath);
      },
    });
    items.push({
      icon: '🗔',
      key: 'link_open_modal',
      action: () => openFileModal(filePath, sessionId),
    });
    items.push({
      icon: '🗗',
      key: 'detached_open_in_window',
      action: () => {
        const cwd = resolveFilePreviewCwd(filePath, sessionId);
        if (!cwd) { showToast(t('link_open_error')); return; }
        openFileInWindow(filePath, sessionId, cwd);
      },
    });
  }
  // 既定のアプリ・フォルダ・ターミナルで開くのは Hub の PC のデスクトップなので、離れた画面では出さない
  // （Hub が断る。host-actions.ts）。パスのコピーと、この画面の中で開く操作は残す。
  const hostActions = hostActionsAvailable();
  if (!isDir && hostActions) {
    items.push(getPathOpenItem(filePath, sessionId));
  }
  if (hostActions) items.push(
    { icon: '📁', key: 'link_open_folder', action: () => {
      if (isDir) return callOpenApi('/api/open-default-file', filePath, 'link_open_default_error', sessionId);
      return callOpenApi('/api/open-folder', filePath, 'link_open_error', sessionId);
    }},
    { icon: '💻', key: 'link_open_terminal', action: () => {
      const dir = isDir ? filePath : (dirnameForPath(filePath) || sessions.get(sessionId)?.cwd || filePath);
      callOpenApi('/api/open-terminal', dir, 'link_open_error', sessionId);
    }},
  );
  items.push(
    { icon: '📋', key: 'link_copy_path', action: (anchor) => {
      return copyPathText(filePath, anchor).catch(() => {});
    }},
    { icon: '📋', key: 'link_copy_rel_path', action: (anchor) => {
      const ses = sessions.get(sessionId);
      const sessionCwd = ses?.cwd || '';
      const relativeBase = context.relativeBase || sessionCwd;
      const rel = relativeBase ? computeRelPath(relativeBase, filePath) : filePath;
      return copyPathText(rel, anchor).catch(() => {});
    }},
    // 絶対パスのまま保存する。メモの分類先（project）は Hub がセッションの cwd から決めるので、
    // ここで相対にすると基点がずれうる（plan_path-menu-save-to-memo.md の方針）。
    ...(context.hideSaveToMemo ? [] : [{ icon: '📝', key: 'link_save_to_memo', action: (anchor) => saveTextToMemo(filePath, sessionId).then(
      (result) => showToast(t(result === 'exists' ? 'link_save_to_memo_exists' : 'link_save_to_memo_done'), anchor),
      (err) => showToast(err instanceof Error ? err.message : t('memo_request_failed'), anchor),
    )}]),
  );
  if (isDir) {
    items.push(
      { icon: '✏️', key: 'link_rename', action: () => renameFileViaApi(filePath, sessionId) },
      { icon: '🗑️', key: 'link_delete_dir', action: () => deleteDirViaApi(filePath, sessionId) },
    );
  } else {
    items.push(
      { icon: '✏️', key: 'link_rename', action: () => renameFileViaApi(filePath, sessionId) },
      { icon: '⬇️', key: 'link_download_file', action: (anchor) => downloadPathViaBrowser(filePath, sessionId, anchor) },
    );
  }

  renderPathPopupItems(popup, items, clientX, clientY);
}

// renderPathPopupItems は items 配列をボタン化して popup に並べ、画面端からはみ出さない
// よう位置調整する。showPathPopup から利用する。
export function renderPathPopupItems(popup, items, clientX, clientY) {
  for (const item of items) {
    const btn = document.createElement('button');
    btn.className = 'ui-button ui-button--quiet ui-button--compact ui-button--menu-item path-link-popup-item';
    btn.textContent = item.icon + ' ' + (item.label || t(item.key));
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      Promise.resolve(item.action(btn)).finally(() => {
        popup.hidden = true;
      });
    });
    popup.appendChild(btn);
  }

  // 位置調整: 画面端からはみ出さないようにする
  popup.style.left = '0';
  popup.style.top = '0';
  const rect = popup.getBoundingClientRect();
  const vw = window.innerWidth, vh = window.innerHeight;
  let left = clientX + 8;
  let top = clientY + 8;
  if (left + rect.width > vw - 8) left = clientX - rect.width - 8;
  if (top + rect.height > vh - 8) top = clientY - rect.height - 8;
  popup.style.left = Math.max(4, left) + 'px';
  popup.style.top = Math.max(4, top) + 'px';
}

// ---- ファイルプレビューモーダル（FilesPreview をツリー無しで単体表示）----

export let fileModalEl = null;
let fileModalKeyHandler = null;
let fileModalOnClose: (() => void) | null = null;

/**
 * 開いているファイルのモーダルを閉じる。閉じたら（または開いていなければ）true。
 * 中のプレビューに保存していない編集があり、捨てないと選ばれたときは閉じずに false。
 */
export function closeFileModal(): boolean {
  // _filesPreview は FilesPreview.bind が付ける外部 API（files-view.ts）。ssh 先のモーダルには無い。
  const preview = (fileModalEl?.querySelector('.aac-file-modal-body') as any)?._filesPreview;
  if (preview?.confirmDiscard && !preview.confirmDiscard()) return false;
  if (fileModalKeyHandler) {
    document.removeEventListener('keydown', fileModalKeyHandler, true);
    fileModalKeyHandler = null;
  }
  if (fileModalEl) {
    fileModalEl.remove();
    fileModalEl = null;
  }
  const onClose = fileModalOnClose;
  fileModalOnClose = null;
  if (onClose) onClose();
  return true;
}

/**
 * ファイルのモーダルの枠（背景・パネル・本文の入れ物）を作って画面に置く。Esc と背景クリックで閉じる。
 * 開いている枠は常に 1 枚で、先に開いていたものはここで閉じる。openFileModal と ssh 先のファイルの
 * モーダル（remote-file-view.ts）が同じ枠を使うので、どちらを後から開いても 2 枚は重ならない。
 * onClose は閉じるときに 1 回だけ呼ばれる（通信の中止・Blob URL の解放などの後始末用）。
 * 先に開いていたモーダルの保存していない編集を捨てないと選ばれたときは、新しい枠を作らずに null を返す。
 */
export function openFileModalShell(onClose?: () => void): { dialogEl: HTMLElement; body: HTMLElement } | null {
  if (!closeFileModal()) return null; // 二重起動防止

  const overlay = document.createElement('div');
  overlay.className = 'aac-file-modal-overlay aac-wheel-overlay';
  const dialogEl = document.createElement('div');
  dialogEl.className = 'ui-modal ui-modal--lg aac-file-modal';
  const body = document.createElement('div');
  body.className = 'ui-modal__body aac-file-modal-body';
  dialogEl.appendChild(body);
  overlay.appendChild(dialogEl);
  document.body.appendChild(overlay);
  fileModalEl = overlay;
  fileModalOnClose = onClose || null;

  // 背景（オーバーレイ自身）クリックで閉じる。パネル内クリックは閉じない。
  overlay.addEventListener('click', (e) => { if (e.target === overlay) closeFileModal(); });

  // Esc で閉じる（capture で他ハンドラより先に処理し、ターミナル等への波及を防ぐ）
  fileModalKeyHandler = (e) => {
    if (e.key === 'Escape') { e.stopPropagation(); closeFileModal(); }
  };
  document.addEventListener('keydown', fileModalKeyHandler, true);

  return { dialogEl, body };
}

/** プレビューの起点（相対パス表示と FilesPreview の filesRoot / gitRoot）。モーダルと別窓で同じ決め方にする。 */
export function resolveFilePreviewCwd(filePath, sessionId, cwdOverride = '') {
  return sessions.get(sessionId)?.cwd || cwdOverride || dirnameForPath(filePath);
}

/**
 * 入れ物に FilesPreview をツリー無しで載せ、1 ファイルを読む。モーダル（openFileModal）と
 * ファイルの別窓（detached-view.ts）が使う。戻り値のツールバーへ、呼び出し側が自分のボタンを足す。
 */
export function mountSingleFilePreview(host, filePath, sessionId, cwd) {
  FilesPreview.bind(host, { sessionId, gitRoot: cwd, filesRoot: cwd });

  // FilesPreview 内蔵の閉じる(✕)はプレビューを空にするだけで入れ物は残るため隠す。
  const toolbar = host.querySelector('.files-preview-toolbar') as HTMLElement | null;
  if (toolbar) {
    toolbar.querySelectorAll('.files-preview-toolbar-btn[data-preview-close]').forEach((b) => {
      (b as HTMLElement).hidden = true;
    });
  }

  // _filesPreview は FilesPreview.bind が要素へ動的に付与する外部 API（files-view.ts 参照）。
  // 型定義上は存在しないため any 経由でアクセスする。
  const preview = (host as any)._filesPreview;
  if (preview) preview.loadFile(filePath, computeRelPath(cwd, filePath));
  return toolbar;
}

/**
 * ファイルのプレビューを別窓で開く（モーダルの 🗗 とパスのメニューから）。
 * サブモニターへ置いた窓があれば、その窓の中身が差し替わる。開けたら true。
 */
export function openFileInWindow(filePath, sessionId, cwd, size: DetachedWindowSize | null = null) {
  // 別窓はセッション一覧が届く前に読み込みを始めるので、生きているセッションをここで決めて渡す
  // （閉じたセッションの ID のままだと、Hub は起動ディレクトリ基準で許可を判定する）。
  const liveSid = Number(resolveLiveSessionId(sessionId, cwd, cwd)) || 0;
  if (openDetachedFileWindow(filePath, liveSid, cwd, size)) return true;
  showToast(t('detached_popup_blocked'), undefined, 6000);
  return false;
}

export function openFileModal(filePath, sessionId, cwdOverride = '') {
  const cwd = resolveFilePreviewCwd(filePath, sessionId, cwdOverride);
  if (!cwd) { showToast(t('link_open_error')); return; }
  const shell = openFileModalShell(); // 先に開いていたモーダルはここで閉じる（二重起動防止）
  if (!shell) return; // 先のモーダルの編集を残すと選ばれた
  const { dialogEl, body } = shell;

  // モーダルなので filesRoot/gitRoot は cwd 起点。内蔵の ✕ の代わりに、モーダル全体を閉じる専用ボタンを置く。
  const toolbar = mountSingleFilePreview(body, filePath, sessionId, cwd);
  if (toolbar) {
    // サブモニターへ置いて表示しておきたいとき用。モーダルを閉じ、同じファイルを別窓で開く
    // （作業メモのドロワーの 🗗 と同じ文言・同じ動き）。
    const popOut = document.createElement('button');
    popOut.className = 'ui-button ui-button--quiet ui-button--compact files-preview-toolbar-btn';
    popOut.title = t('detached_open_in_window');
    popOut.setAttribute('aria-label', t('detached_open_in_window'));
    popOut.textContent = '🗗';
    popOut.addEventListener('click', () => {
      const preview = (body as any)._filesPreview;
      if (preview?.isEditing?.()) { showToast(t('files_popout_editing'), undefined, 5000); return; }
      // Markdown のリンクで別のファイルへ移っていることがあるので、開いたときではなく表示中のパスを渡す
      const current = preview?.currentPath?.() || filePath;
      // 別窓はモーダルと同じ大きさで開く（位置はブラウザ任せ。サブモニターへは自分で動かす）
      const rect = dialogEl.getBoundingClientRect();
      if (openFileInWindow(current, sessionId, cwd, { width: rect.width, height: rect.height })) closeFileModal();
    });
    toolbar.appendChild(popOut);

    const modalClose = document.createElement('button');
    modalClose.className = 'ui-button ui-button--quiet ui-button--compact files-preview-toolbar-btn';
    modalClose.title = t('files_preview_close_tooltip') || 'Close';
    modalClose.textContent = '✕';
    modalClose.addEventListener('click', () => closeFileModal());
    toolbar.appendChild(modalClose);
  }
}

export function basenameForPath(filePath) {
  const normalized = String(filePath || '').replace(/[\\/]+$/, '');
  const slash = Math.max(normalized.lastIndexOf('/'), normalized.lastIndexOf('\\'));
  return slash >= 0 ? normalized.slice(slash + 1) : normalized;
}

export function downloadPathViaBrowser(filePath, sessionId, anchorEl = null) {
  const path = String(filePath || '').trim();
  if (!path) {
    showToast(t('link_open_error'), anchorEl);
    return;
  }
  const a = document.createElement('a');
  a.href = getFilesDownloadUrl(path, sessionId);
  a.download = basenameForPath(path) || 'download';
  a.hidden = true;
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  a.remove();
}

export async function renameFileViaApi(filePath, sessionId) {
  const current = basenameForPath(filePath);
  const input = window.prompt(t('link_rename_prompt') || 'Enter new file name', current);
  if (input == null) return;
  const newName = input.trim();
  if (!newName || newName === current) return;
  try {
    const sessionQs = sessionId ? `?session=${encodeURIComponent(sessionId)}` : '';
    const url = `/api/files-rename${sessionQs}`;
    const res = await apiFetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ src: filePath, newName }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || !data.ok) {
      const msg = (data && (data.detail || data.error)) ? (data.detail || data.error) : ('HTTP ' + res.status);
      showToast(`${t('link_rename_failed') || 'Failed to rename'}: ${msg}`);
      return;
    }
    window.dispatchEvent(new CustomEvent('many-ai-cli:files-changed', {
      detail: { kind: 'rename', oldAbs: filePath, newAbs: data.newAbs },
    }));
  } catch (err) {
    showToast(`${t('link_rename_failed') || 'Failed to rename'}: ${String(err)}`);
  }
}

export async function callOpenApi(endpoint, path, errorKey = 'link_open_error', sessionId = null) {
  // 離れた画面からは Hub が断る。押せる場所が残っていても、理由を出して送らない。
  if (!hostActionsAvailable()) {
    showToast(t(HOST_ONLY_REASON_KEY));
    return;
  }
  try {
    const sessionQs = (sessionId != null && sessionId !== '') ? `?session=${encodeURIComponent(sessionId)}` : '';
    const res = await apiFetch(`${endpoint}${sessionQs}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ path }),
    });
    if (res.ok) {
      const data = await res.json();
      if (!data.ok) {
        const msg = data.detail || data.error;
        showToast(msg ? `${t(errorKey)}: ${msg}` : t(errorKey));
      } else if (data.revealed) {
        // Hub は許可した種類のファイルだけを既定のアプリで開き、それ以外はフォルダで選択して見せる。
        showToast(t('link_open_revealed'));
      }
    } else {
      const data = await res.json().catch(() => ({}));
      const msg = data.detail || data.error;
      showToast(msg ? `${t(errorKey)}: ${msg}` : t(errorKey));
    }
  } catch (_) { showToast(t(errorKey)); }
}

export function dirnameForPath(filePath) {
  const normalized = String(filePath || '').replace(/[\\/]+$/, '');
  const slash = Math.max(normalized.lastIndexOf('/'), normalized.lastIndexOf('\\'));
  if (slash <= 0) return '';
  if (/^[A-Za-z]:[\\/]?[^\\/]*$/.test(normalized)) return normalized.slice(0, slash + 1);
  return normalized.slice(0, slash);
}

export function computeRelPath(from, to) {
  // 異なるファイルシステム間（Windows ドライブ ↔ Unix ルート、ドライブ違い、UNC 等）は
  // 相対化不能なので絶対パスをそのまま返す。
  const fromDrive = /^([A-Za-z]:)[\\/]/.exec(from);
  const toDrive = /^([A-Za-z]:)[\\/]/.exec(to);
  const fromUnix = from.startsWith('/');
  const toUnix = to.startsWith('/');
  if (!!fromDrive !== !!toDrive) return to;
  if (fromDrive && toDrive && fromDrive[1].toUpperCase() !== toDrive[1].toUpperCase()) return to;
  if (fromUnix !== toUnix && !fromDrive && !toDrive) return to;
  // OS セパレータを / に正規化
  const sep = to.includes('\\') ? '\\' : '/';
  const fromParts = from.replace(/\\/g, '/').split('/').filter(Boolean);
  const toParts = to.replace(/\\/g, '/').split('/').filter(Boolean);
  let common = 0;
  while (common < fromParts.length && common < toParts.length && fromParts[common] === toParts[common]) common++;
  const ups = fromParts.length - common;
  const rel = [...Array(ups).fill('..'), ...toParts.slice(common)].join(sep);
  return rel || '.';
}

export function joinPath(base, rel) {
  if (!base || !rel) return rel || base || '';
  const sep = base.includes('\\') ? '\\' : '/';
  const baseNorm = base.replace(/[\\/]+$/, '');
  return normalizePathSegments(baseNorm + sep + rel.replace(/^[\\/]+/, '').replace(/[\\/]/g, sep), sep);
}

export function normalizePathSegments(path, sep) {
  const drive = /^[A-Za-z]:/.test(path) ? path.slice(0, 2) : '';
  const rest = drive ? path.slice(2) : path;
  const rooted = rest.startsWith(sep);
  const parts = rest.split(/[\\/]+/);
  const out = [];
  for (const part of parts) {
    if (!part || part === '.') continue;
    if (part === '..' && out.length > 0 && out[out.length - 1] !== '..') out.pop();
    else if (part !== '..' || !rooted) out.push(part);
  }
  return drive + (rooted ? sep : '') + out.join(sep);
}

export function resolveTerminalPathCandidate(path, sessionId) {
  const cleaned = foldSlashDisk(trimTerminalPathCandidate(path));
  if (!cleaned) return '';
  if (isAbsolutePath(cleaned)) return cleaned;
  const cwd = sessions.get(sessionId)?.cwd || '';
  if (!cwd) return cleaned;
  return joinPath(cwd, cleaned);
}

export function appendLinkedText(container, text, sessionId) {
  const candidates = findPathCandidates(text);
  if (candidates.length === 0) {
    container.textContent = text;
    return;
  }
  container.textContent = '';
  let pos = 0;
  for (const c of candidates) {
    if (c.start > pos) container.appendChild(document.createTextNode(text.slice(pos, c.start)));
    const resolvedPath = resolveTerminalPathCandidate(c.text, sessionId);
    const link = document.createElement('span');
    link.className = 'tool-output-path-link';
    link.textContent = c.text;
    link.tabIndex = 0;
    link.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      showPathPopup(resolvedPath, e.clientX, e.clientY, sessionId);
    });
    link.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      e.stopPropagation();
      showPathPopup(resolvedPath, e.clientX, e.clientY, sessionId);
    });
    link.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        const r = link.getBoundingClientRect();
        showPathPopup(resolvedPath, r.left, r.bottom, sessionId);
      }
    });
    container.appendChild(link);
    pos = c.end;
  }
  if (pos < text.length) container.appendChild(document.createTextNode(text.slice(pos)));
}

export async function deleteDirViaApi(filePath, sessionId) {
  const name = basenameForPath(filePath);
  const message = (t('link_delete_dir_confirm') || 'Delete this folder and all contents?').replace('{name}', name);
  if (!window.confirm(message)) return;
  try {
    const sessionQs = sessionId ? `?session=${encodeURIComponent(sessionId)}` : '';
    const url = `/api/files-delete-dir${sessionQs}`;
    const res = await apiFetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ src: filePath }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || !data.ok) {
      const msg = (data && (data.detail || data.error)) ? (data.detail || data.error) : ('HTTP ' + res.status);
      showToast(`${t('link_delete_dir_failed') || 'Failed to delete folder'}: ${msg}`);
      return;
    }
    window.dispatchEvent(new CustomEvent('many-ai-cli:files-changed', {
      detail: { kind: 'delete-dir', oldAbs: filePath },
    }));
  } catch (err) {
    showToast(`${t('link_delete_dir_failed') || 'Failed to delete folder'}: ${String(err)}`);
  }
}
