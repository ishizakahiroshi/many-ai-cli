// 全部承認（Hub の rust/src/approval/approve_all.rs）。画面の前にいる人が、選んだセッション
// （または全セッション）の承認の確認へ、Hub に「1回だけ許可」を返させる。
//
// 決まりは Hub 側が持つ。ここは読んで描くだけで、判断を足さない。
// - オンにできるのは画面の操作だけ（Hub が画面の証明を確かめる。Hub の token だけでは 403）
// - 危険度が high の確認は止まり、承認パネルに残る
// - 画面が 1 分なくなると、Hub がすべてオフにする。Hub を起動し直してもオフ
import { t } from '../i18n.js';
import { apiFetch, escapeHtml, showToast } from './util.js';
import { uiButtonClass } from './ui-components.js';
import type { ConfirmationAction } from './confirmation-labels.js';

// 確認ダイアログ（settings.ts の appConfirm）は app.ts から渡す。ここから settings.ts を import
// すると、大きな循環の評価順が変わって読み込みが TDZ で止まる（scripts/check-web-module-init.mjs）。
type Confirm = (options: { message: string; action: ConfirmationAction }) => Promise<boolean>;
let confirmDialog: Confirm | null = null;
export function useApproveAllConfirm(confirm: Confirm): void {
  confirmDialog = confirm;
}

const PATH = '/api/auto-approval/approve-all';
// Hub の auto_approval_applied が text に入れる規則の名前（approve_all::RULE_ID）。
export const APPROVE_ALL_RULE_ID = 'approve-all';

let allSessions = false;
let sessionIds = new Set<number>();
let refreshSeq = 0;
let banner: HTMLElement | null = null;
const listeners = new Set<() => void>();
// 承認の履歴で「全部承認で通した」と分かるようにする印。Hub の台帳は誰が答えたかを
// 持たないので、この画面が受け取った通知だけを覚える（再読み込みで消える）。
const approvedKeys = new Set<string>();
const APPROVED_KEYS_LIMIT = 500;

/** このセッションの確認に、いま全部承認が効くか（全体のオンを含む）。 */
export function isApproveAllOn(id: number): boolean {
  return allSessions || sessionIds.has(Number(id));
}
/** セッションごとの切り替えがオンか（全体のオンは含まない）。 */
export function isApproveAllSessionOn(id: number): boolean {
  return sessionIds.has(Number(id));
}
export function isApproveAllEverySession(): boolean {
  return allSessions;
}
export function onApproveAllChange(listener: () => void): void {
  listeners.add(listener);
}

function apply(data: any): void {
  allSessions = !!data?.all_sessions;
  const ids = Array.isArray(data?.sessions) ? data.sessions : [];
  sessionIds = new Set(ids.map(Number).filter((id: number) => Number.isFinite(id) && id > 0));
  renderBanner();
  listeners.forEach((listener) => {
    try { listener(); } catch (_) {}
  });
}

/** Hub から今の状態を読み直す（起動時・再接続時・approve_all_changed を受けたとき）。 */
export async function refreshApproveAll(): Promise<void> {
  const seq = ++refreshSeq;
  try {
    const res = await apiFetch(PATH);
    if (!res.ok || seq !== refreshSeq) return;
    const data = await res.json();
    if (seq !== refreshSeq) return;
    apply(data);
  } catch (_) {}
}

/** sessionId が 0 のときは全セッション。オンにする前に注意書きを出す。 */
export async function setApproveAll(sessionId: number, on: boolean): Promise<boolean> {
  const id = Math.max(0, Number(sessionId) || 0);
  if (on) {
    // 注意書きを出せないときはオンにしない。
    const accepted = confirmDialog ? await confirmDialog({
      action: 'enable',
      message: id ? t('approve_all_confirm_session', { id }) : t('approve_all_confirm_all'),
    }) : false;
    if (!accepted) return false;
  }
  const seq = ++refreshSeq;
  try {
    const res = await apiFetch(PATH, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ session_id: id, on }),
    });
    if (res.status === 403) {
      showToast(t('approve_all_dashboard_only'));
      void refreshApproveAll();
      return false;
    }
    if (!res.ok) throw new Error('approve all failed');
    const data = await res.json();
    if (seq === refreshSeq) apply(data);
    return true;
  } catch (_) {
    showToast(t('approve_all_failed'));
    void refreshApproveAll();
    return false;
  }
}

async function turnEverythingOff(): Promise<void> {
  if (allSessions) await setApproveAll(0, false);
  for (const id of Array.from(sessionIds)) await setApproveAll(id, false);
}

/** auto_approval_applied のうち、全部承認で通したものを覚える。 */
export function noteApproveAllApplied(sessionId: number, sig: string): void {
  if (!sig) return;
  approvedKeys.add(`${Number(sessionId) || 0}:${sig}`);
  if (approvedKeys.size > APPROVED_KEYS_LIMIT) {
    const oldest = approvedKeys.values().next().value;
    if (oldest !== undefined) approvedKeys.delete(oldest);
  }
}
export function wasApprovedByApproveAll(sessionId: number, sig: string): boolean {
  return !!sig && approvedKeys.has(`${Number(sessionId) || 0}:${sig}`);
}

function renderBanner(): void {
  if (!allSessions && sessionIds.size === 0) {
    banner?.remove();
    banner = null;
    return;
  }
  if (!banner) {
    banner = document.createElement('div');
    banner.className = 'approve-all-banner';
    banner.setAttribute('role', 'status');
    document.body.appendChild(banner);
  }
  const scope = allSessions
    ? t('approve_all_banner_scope_all')
    : Array.from(sessionIds).sort((a, b) => a - b).map((id) => `#${id}`).join(' ');
  banner.innerHTML = `<span class="approve-all-banner-text">${escapeHtml(t('approve_all_banner', { scope }))}</span>`
    + `<button type="button" class="${uiButtonClass('secondary', 'compact')} approve-all-banner-off">${escapeHtml(t('approve_all_turn_off_everything'))}</button>`;
  banner.querySelector('.approve-all-banner-off')?.addEventListener('click', () => { void turnEverythingOff(); });
}
