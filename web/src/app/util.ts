// --- ESM imports (generated) ---
import { t } from '../i18n.js';
import {
  ASSET_TICKET_STORAGE_KEY, browserStores, createHubProofGate, currentPageKeepsTokenInTabOnly, loadToken,
  originPortOf, ticketStore,
} from './token-store.js';
import type { HubProofResult } from './token-store.js';

// --- ESM shared token (generated; moved from settings.js) ---
// token は初回ロード時に URL クエリから取得し、ブラウザの置き場へ退避したうえで
// history.replaceState によりアドレスバーから除去する（ブラウザ履歴・スクショ・
// 画面共有への露出対策）。
//
// 置き場は画面の origin で変わる（監査 N24。決め方と理由は token-store.ts）:
// - PC の手元の画面（127.0.0.1 / localhost を PC のブラウザで開いたもの）: タブの中
//   （sessionStorage）だけ。タブを閉じると消える。再読み込みと再接続は動く。新しいタブや
//   ブックマークからは開けず、many-ai-cli から開く。
// - それ以外（スマホ・タブレット・外からの画面）: localStorage。「QR/token 付き URL を一度開けば、以降は
//   token 無しの保存 URL（ブックマーク・ホーム画面ショートカット）でも再アクセスできる」運用の
//   ため。端末に token が残る点はトレードオフ（自分専用端末・VPN 網内アクセス前提）。
// Hub の token がローテートしたら保存値は無効になり、再度 token 付き URL が必要。
//
// token は cookie に置かない（監査 U05）。ブラウザは 127.0.0.1 の cookie を別のポートの
// サーバーにも送るので、同じ PC の別のプログラムが受け取れてしまうため。API は apiFetch が
// Authorization header で、WebSocket は最初のメッセージで token を送る。header を付けられない
// <img>・<video>・<audio>・ダウンロードのリンクは withAssetTicket() で読み取り専用の券を付ける。
const tokenStores = browserStores();
/** この画面が token をタブの中にだけ置く画面か（PC の手元の画面）。 */
export const tokenTabOnly = currentPageKeepsTokenInTabOnly();

function initToken(): string {
  let urlToken = '';
  try {
    const params = new URLSearchParams(location.search);
    urlToken = params.get('token') || '';
    if (urlToken) {
      params.delete('token');
      const qs = params.toString();
      try { history.replaceState(history.state, '', location.pathname + (qs ? `?${qs}` : '') + location.hash); } catch (_) { /* 失敗しても従来動作 */ }
    }
  } catch (_) { /* URL 解析失敗時は保存した値だけを見る */ }
  return loadToken(urlToken, tokenTabOnly, tokenStores);
}
// token は null を返さない（initToken が見つけられなければ空文字）。
// 生の `?token=${token}` 埋め込みが `?token=null` という不正トークン文字列を
// 送ってしまうと、サーバーの requestToken が cookie 認証へフォールバックできず
// unauthorized になる（特にスマホ/PWA でタブを開き直し sessionStorage が消えた場合）。
// 空文字なら `?token=` となりサーバーが認証 cookie へ正しくフォールバックする。
export const token = initToken();

// 未認証のページ遷移に対して Hub が返す再認証ページ（internal/hub/server.go の
// writeReauthPage）は、往復ループを防ぐため sessionStorage に 1 回きりのガードを張る。
// このモジュールが評価された ＝ 本体アプリの HTML が返った ＝ 認証は通っているので、
// ここでガードを外して次の cold launch でまた 1 回試せるようにする。
// キー名は writeReauthPage 側の reauthGuardKey と同じ値。片方だけ変えないこと。
try { sessionStorage.removeItem('many-ai-cli-reauth'); } catch (_) { /* private mode 等は無視 */ }

// ---- 相手が本物の Hub かを確かめてから送る（監査 K06。仕組みは token-store.ts）----
// token・PIN・読み取り専用の券は、今の接続の相手が同じ token を持つと確かめてから送る。
// 確かめは接続が切れるたびに（ws-client.ts が resetHubProof を呼ぶ）やり直す。
const HUB_PROOF_TIMEOUT_MS = 5000;
const hubProof = createHubProofGate({
  token,
  originPort: () => originPortOf(location),
  // 答えない相手で、待っている要求が止まったままにならないよう打ち切る（届かない扱い）。
  fetch: (url, init) => fetch(url, { ...init, signal: AbortSignal.timeout(HUB_PROOF_TIMEOUT_MS) }),
  randomBytes: (length) => crypto.getRandomValues(new Uint8Array(length)),
});

/** 今の接続の相手を確かめる（確かめ済みならすぐ返る）。 */
export function ensureHubVerified(): Promise<HubProofResult> {
  return hubProof.ensure();
}

function stripTicketFromUrl(raw: string): string {
  try {
    const parsed = new URL(raw, location.origin);
    if (!parsed.searchParams.has('ticket')) return raw;
    parsed.searchParams.delete('ticket');
    const qs = parsed.searchParams.toString();
    if (raw.startsWith('/')) {
      return parsed.pathname + (qs ? `?${qs}` : '') + parsed.hash;
    }
    return parsed.href;
  } catch (_) {
    return raw;
  }
}

/** 監査 K06 (R1-5): 切断・リセット時に DOM 上に残った ?ticket= URL を回収する。 */
export function scrubDomAssetTickets(): void {
  if (typeof document === 'undefined' || typeof document.querySelectorAll !== 'function') return;
  try {
    for (const el of document.querySelectorAll('[src*="ticket="]')) {
      const val = el.getAttribute('src');
      if (val && val.includes('ticket=')) el.setAttribute('src', stripTicketFromUrl(val));
    }
    for (const el of document.querySelectorAll('[href*="ticket="]')) {
      const val = el.getAttribute('href');
      if (val && val.includes('ticket=')) el.setAttribute('href', stripTicketFromUrl(val));
    }
  } catch (_) { /* DOM の無いテスト環境は無視 */ }
}

/** 接続が切れた。次に token を送る前に確かめ直させる。 */
export function resetHubProof(): void {
  hubProof.reset();
  scrubDomAssetTickets();
}

/** 相手を確かめられなかったので送らなかった、という失敗。 */
export class HubUnverifiedError extends Error {
  readonly outcome: string;
  constructor(outcome: string) {
    super(t('hub_proof_request_blocked'));
    this.name = 'HubUnverifiedError';
    this.outcome = outcome;
  }
}

// apiFetch は Hub の `/api/*` を Authorization header 付きで呼ぶ共通ヘルパ。
// credentials 'same-origin' は遠隔の PIN の cookie を送るために残す。
// URL に `?token=` を付けないので、ブラウザ history / server access log / crash
// report へ token が出ない。
// 送る前に相手を確かめる（K06）。確かめられなければ何も送らず失敗にする。届かないときは
// fetch と同じ失敗を返す。本文に token や PIN を入れる呼び出しも、ここを通るので守られる。
export async function apiFetch(path: string, init: RequestInit = {}): Promise<Response> {
  const proof = await hubProof.ensure();
  if (proof.outcome === 'unreachable') throw proof.error ?? new TypeError('Failed to fetch');
  if (proof.outcome !== 'verified' && proof.outcome !== 'no-token') throw new HubUnverifiedError(proof.outcome);
  const headers = new Headers(init.headers);
  if (token && !headers.has('Authorization')) {
    headers.set('Authorization', `Bearer ${token}`);
  }
  const merged: RequestInit = {
    ...init,
    headers,
    credentials: init.credentials ?? 'same-origin',
  };
  try {
    return await fetch(path, merged);
  } catch (error) {
    // 監査 K06 (R1-7): 通信失敗後は相手が入れ替わっている可能性があるため証明を破棄する。
    resetHubProof();
    throw error;
  }
}

/**
 * 監査 K06 (R1-6): PIN など資格情報を送る要求向け。
 * token 無し（no-token）で相手の正体を確かめられない構成では送信を抑止する。
 */
export async function apiFetchVerified(path: string, init: RequestInit = {}): Promise<Response> {
  const proof = await hubProof.ensure();
  if (proof.outcome === 'unreachable') throw proof.error ?? new TypeError('Failed to fetch');
  if (proof.outcome !== 'verified') throw new HubUnverifiedError(proof.outcome);
  const headers = new Headers(init.headers);
  if (token && !headers.has('Authorization')) {
    headers.set('Authorization', `Bearer ${token}`);
  }
  const merged: RequestInit = {
    ...init,
    headers,
    credentials: init.credentials ?? 'same-origin',
  };
  try {
    return await fetch(path, merged);
  } catch (error) {
    resetHubProof();
    throw error;
  }
}

/**
 * 全アクセス失効で Hub が作り直した token を、いま開いている画面の置き場へ入れる（監査 C03）。
 * 受け取るのは、送る前に相手を確かめた（K06）この origin の応答だけ。URL には載せない。
 * 古い token から作った読み取り専用の券は捨てる。呼んだあと画面を読み込み直すこと。
 */
export function adoptRotatedToken(next: unknown): boolean {
  if (typeof next !== 'string' || !next) return false;
  loadToken(next, tokenTabOnly, tokenStores);
  try { ticketStore(tokenTabOnly, tokenStores)?.removeItem(ASSET_TICKET_STORAGE_KEY); } catch (_) { /* private mode 等 */ }
  return loadToken('', tokenTabOnly, tokenStores) === next;
}

// ---- 読み取り専用の券（asset ticket）----
// <img>・<video>・<audio>・ダウンロードのリンクは header を付けられないので、Hub の
// 画像・ファイルの GET にだけ通る券を URL に付ける。券は token から作られ 12 時間で切れ、
// token を作り直すと全部使えなくなる。読み込みのたびに待たないよう保存しておき、
// 起動時と 1 時間ごとに取り直す。保存先は token と同じ決め方（手元の画面ではタブの中だけ）。
const ASSET_ROUTE_PREFIXES = [
  '/api/files-asset?', '/api/files-download?', '/api/memo-images/', '/api/provider-icons/',
  '/api/user-prefs/notify-sound-custom', '/api/avatar',
];

function storedAssetTicket(): string {
  try {
    const stored = ticketStore(tokenTabOnly, tokenStores)?.getItem(ASSET_TICKET_STORAGE_KEY) || '';
    const expiry = Number(stored.split('.')[0]);
    // 期限の 1 分前からは使わない。
    if (stored && Number.isFinite(expiry) && expiry * 1000 > Date.now() + 60_000) return stored;
  } catch (_) { /* private mode 等 */ }
  return '';
}

let assetTicket = token ? storedAssetTicket() : '';

// 切れた後で相手をまだ確かめ直していない間は、券を付けない（K06。同じポートの別のプログラムへ
// 券が渡らないように）。ページを読み込んだ直後は、ページを返した相手に付ける。
export function withAssetTicket(url: string): string {
  if (!assetTicket || typeof url !== 'string' || hubProof.suspect()) return url;
  if (!ASSET_ROUTE_PREFIXES.some((prefix) => url.startsWith(prefix))) return url;
  const separator = url.includes('?') ? '&' : '?';
  return `${url}${separator}ticket=${encodeURIComponent(assetTicket)}`;
}

// WebSocket も header を付けられない。券を URL に載せると、Hub は認証済みの待ち枠へ入れる
// （待ち枠を選ぶだけで、接続の認証は最初のメッセージの token で行う）。
export function webSocketTicketQuery(): string {
  return assetTicket && !hubProof.suspect() ? `?ticket=${encodeURIComponent(assetTicket)}` : '';
}

export async function refreshAssetTicket(): Promise<void> {
  if (!token) return;
  try {
    const res = await apiFetch('/api/asset-ticket');
    if (!res.ok) return;
    const data = await res.json();
    if (typeof data?.ticket !== 'string' || !data.ticket) return;
    assetTicket = data.ticket;
    try { ticketStore(tokenTabOnly, tokenStores)?.setItem(ASSET_TICKET_STORAGE_KEY, data.ticket); } catch (_) { /* private mode 等 */ }
  } catch (_) { /* 次の取り直しで再試行する */ }
}

// token を持たずに開いたとき（保存が消えた・別のブラウザ）は、Hub が token 無しを許して
// いない限り、何もできない画面のまま黙らず、token 付きの URL を開くよう伝える。
function showSignedOut(): void {
  const box = document.createElement('div');
  box.className = 'signed-out-notice';
  box.setAttribute('role', 'alert');
  // 言語のファイルがまだ読めていなければ英語の文を出す。
  const text = (key: string, fallback: string) => {
    const value = t(key);
    return value && value !== key ? value : fallback;
  };
  const title = document.createElement('p');
  title.textContent = text('signed_out_title', 'This browser is not signed in to the Hub.');
  const body = document.createElement('p');
  // PC の手元の画面では token をタブの中にしか置かないので、開き直し方が違う（監査 N24）。
  body.textContent = tokenTabOnly
    ? text(
      'signed_out_local_body',
      'Open the dashboard from many-ai-cli (or the tray). On this computer the sign-in is kept only until the tab is closed, so a bookmark, a new tab or the installed app cannot open it by itself.',
    )
    : text(
      'signed_out_body',
      'Open the dashboard from many-ai-cli (or the tray), or open the Hub URL that includes ?token= once. Settings > Mobile connect shows a QR code for it.',
    );
  box.append(title, body);
  document.body.replaceChildren(box);
}

if (token) {
  void refreshAssetTicket();
  setInterval(() => { void refreshAssetTicket(); }, 60 * 60 * 1000);
} else {
  void signInOrShowSignedOut();
}

// token を持たずに開いたとき、tailscale serve 経由で、Hub の設定（hub.tailscale_logins）が
// 許した Tailscale のアカウントの端末なら、Hub が token を渡す（判定は Hub の pin::tailscale）。
// 渡されたら置き場へ入れて読み直す。渡されなければ、今までどおり未サインインの案内を出す。
async function signInOrShowSignedOut(): Promise<void> {
  // tailscale serve の網の中の住所は HTTPS。PC の手元の http の画面では聞かない（Hub も断る）。
  if (globalThis.location?.protocol === 'https:' && await trySignInWithTailscale()) return;
  try {
    const res = await fetch('/api/auth/status', { credentials: 'same-origin' });
    if (res.status === 401) showSignedOut();
  } catch (_) { /* Hub に届かないときは接続の表示に任せる */ }
}

async function trySignInWithTailscale(): Promise<boolean> {
  try {
    const res = await fetch('/api/auth/tailscale', { method: 'POST', credentials: 'same-origin' });
    if (res.ok) {
      const data = await res.json();
      if (typeof data?.token === 'string' && data.token) {
        loadToken(data.token, tokenTabOnly, tokenStores);
        // 置けたかを読み直して確かめる。置けないブラウザで読み直すと、同じ所を回り続けるため。
        if (loadToken('', tokenTabOnly, tokenStores) === data.token) {
          location.reload();
          return true;
        }
      }
    }
  } catch (_) { /* 渡されなければ未サインインの確かめへ進む */ }
  return false;
}

// Extracted from app.js. Keep classic-script global scope; no module wrapper.

// ---- トースト通知 ----
export let _toastTimer: ReturnType<typeof setTimeout> | null = null;

export type ToastAnchor = Element | MouseEvent | { clientX: number; clientY: number } | null | undefined;

export function getToastAnchorRect(anchor: ToastAnchor): DOMRect | { left: number; right: number; top: number; height: number } | null {
  if (!anchor) return null;
  if (anchor instanceof Element && typeof anchor.getBoundingClientRect === 'function') {
    // 非表示（display:none）やデタッチ済みの要素は getClientRects() が空になる。
    // その場合は全 0 の矩形が返り、トーストが左上に貼り付くため、
    // アンカー無し扱いにして既定の下中央表示へフォールバックさせる。
    if (anchor.getClientRects().length === 0) return null;
    return anchor.getBoundingClientRect();
  }
  if ('clientX' in anchor && 'clientY' in anchor && typeof anchor.clientX === 'number' && typeof anchor.clientY === 'number') {
    return {
      left: anchor.clientX,
      right: anchor.clientX,
      top: anchor.clientY,
      height: 0,
    };
  }
  return null;
}

export function showToast(msg: string, anchor?: ToastAnchor, durationMs = 1800): void {
  let el = document.getElementById('toast');
  if (!el) {
    el = document.createElement('div');
    el.id = 'toast';
    document.body.appendChild(el);
  }
  el.textContent = msg;
  // トーストは常に画面下中央へ固定表示する。anchor 引数は呼び出し側の後方互換の
  // ため残すが、位置決めには使わない（ボタン隣表示はボタンごとに縦位置が変わり
  // 「バラバラ」に見えるため、全体で下中央に統一した）。
  void anchor;
  el.style.left = '';
  el.style.top = '';
  el.style.bottom = '';
  el.classList.remove('toast--anchored');
  el.classList.add('show');
  if (_toastTimer) clearTimeout(_toastTimer);
  _toastTimer = setTimeout(() => { el.classList.remove('show'); el.classList.remove('toast--anchored'); }, durationMs);
}

// i18n フォールバックヘルパ: t() がキー文字列をそのまま返した（未登録）場合に
// fallback を返す。t()自体は key を確実に返す仕様なので、簡易判定で問題ない。
export function ti18n(key: string, fallback?: string | null, vars?: Record<string, unknown>): string {
  const v = window.t ? window.t(key, vars) : key;
  return (v === key && fallback != null) ? fallback : v;
}

export function escapeHtml(str: unknown): string {
  return String(str).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
}

export function formatStartedAt(isoStr?: string | null): string {
  if (!isoStr) return '';
  const d = new Date(isoStr);
  if (isNaN(d.getTime())) return '';
  const elapsed = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000));
  const p = (n: number) => String(n).padStart(2, '0');
  const s = elapsed % 60;
  const m = Math.floor(elapsed / 60) % 60;
  const h = Math.floor(elapsed / 3600);
  return h > 0 ? `[${h}:${p(m)}:${p(s)}]` : `[${p(m)}:${p(s)}]`;
}

export function formatLastOutputAt(isoStr?: string | null): string {
  if (!isoStr) return '';
  const d = new Date(isoStr);
  if (isNaN(d.getTime())) return '';
  const p = (n: number) => String(n).padStart(2, '0');
  const now = new Date();
  const sameDay = d.getFullYear() === now.getFullYear() &&
                  d.getMonth() === now.getMonth() &&
                  d.getDate() === now.getDate();
  const time = `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  if (sameDay) return time;
  let DOW;
  try { DOW = JSON.parse(t('dow')); }
  catch { DOW = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']; }
  return `${d.getFullYear()}-${p(d.getMonth()+1)}-${p(d.getDate())}(${DOW[d.getDay()]}) ${time}`;
}

export function cleanCopiedText(linesOrText: string | string[] | null | undefined): string {
  const lines = Array.isArray(linesOrText)
    ? linesOrText.slice()
    : String(linesOrText || '').replace(/\r\n?/g, '\n').split('\n');
  const cleaned = lines.map(line => String(line || '').replace(/[ \t]+$/g, ''));

  while (cleaned.length > 0 && cleaned[0].trim() === '') cleaned.shift();
  while (cleaned.length > 0 && cleaned[cleaned.length - 1].trim() === '') cleaned.pop();

  const indents = cleaned
    .filter(line => line.trim() !== '')
    .map(line => (line.match(/^[ \t]*/) || [''])[0].length);
  const minIndent = indents.length > 0 ? Math.min(...indents) : 0;
  if (minIndent <= 0) return cleaned.join('\n');

  return cleaned
    .map(line => line.trim() === '' ? '' : line.slice(minIndent))
    .join('\n');
}

// コピー操作のアイコンはアプリ全体でこの 1 組に揃える（📋 → 押した直後だけ ✓）。
// 新しいコピーボタンは別の記号（⧉ ⎘ 等）や文字ラベルを使わず、これを使う。
export const COPY_ICON = '📋';
export const COPIED_ICON = '✓';

/** コピーボタンの表示を一瞬 ✓ にして、ms 後に 📋 へ戻す。 */
export function flashCopied(btn: HTMLElement, ms = 1000): void {
  btn.textContent = COPIED_ICON;
  btn.classList.add('copied');
  setTimeout(() => { btn.textContent = COPY_ICON; btn.classList.remove('copied'); }, ms);
}

export async function copyCleanText(linesOrText: string | string[] | null | undefined, anchor?: ToastAnchor): Promise<void> {
  const text = cleanCopiedText(linesOrText);
  if (!text) return;
  await navigator.clipboard.writeText(text);
  showToast(t('copied_to_clipboard'), anchor);
}

// TUI がハード改行で折り返した複数行コマンドを 1 行に戻す。
// 折り返しは単語境界（スペース位置）で起きるため、各行 trim → スペース 1 個で join する。
// xterm.js の soft wrap（isWrapped 行）は getSelection() が連結済みなのでここには来ない。
export function cleanOneLineText(text: string | null | undefined): string {
  return String(text || '')
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .map(line => line.trim())
    .filter(line => line !== '')
    .join(' ');
}

export async function copyOneLineText(text: string | null | undefined, anchor?: ToastAnchor): Promise<void> {
  const oneLine = cleanOneLineText(text);
  if (!oneLine) return;
  await navigator.clipboard.writeText(oneLine);
  showToast(t('copied_to_clipboard'), anchor);
}

// ── DOM ヘルパ ────────────────────────────────────────────────────────────────
// `document.createElement` に class / text / html / attrs を一括で渡す薄いラッパー。
// mobile-connect.ts / host-expose.ts に同じ定義が並んでいたので集約した。
// generics 版で受けるとタグごとの正しい戻り型（HTMLDivElement 等）が伝播する。
export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  opts?: { class?: string; text?: string; html?: string; attrs?: Record<string, string> },
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (opts?.class) node.className = opts.class;
  if (opts?.text != null) node.textContent = opts.text;
  if (opts?.html != null) node.innerHTML = opts.html;
  if (opts?.attrs) for (const [k, v] of Object.entries(opts.attrs)) node.setAttribute(k, v);
  return node;
}

// --- ESM window-interop publish (generated; preserves dynamic window.* lookups) ---
if (typeof window !== 'undefined') window.showToast = showToast;
