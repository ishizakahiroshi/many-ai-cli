// AI CLI の追加・削除の確認ダイアログ。
//
// `many-ai-cli provider add` / `remove` を Hub のトークンだけで頼まれたとき、Hub は反映せずに
// 確認待ちとして保ち、この画面へ知らせる（WebSocket の provider_confirmation）。ここでは
// 待っている依頼を読み、何が実行されるか（ID・コマンド・引数。ツールを自動で許可する引数と、
// 宣言した選択肢に無い許可モードは「危険」の印つき）を見せて、本人の承認か拒否を Hub へ返す。
// 承認が効くのは、この画面（署名つきの cookie と同一オリジンのヘッダ）から送ったときだけ。
// 見た目は #model-picker-overlay を使う既存の確認枠と同じ（他の確認が出ている間は待つ）。
import { t } from '../i18n.js';
import { apiFetch, escapeHtml, showToast } from './util.js';
import { uiButtonClass, uiModalClass } from './ui-components.js';
import {
  decisionResultKey,
  expiryDelayMs,
  nextDueConfirmation,
  parsePending,
  type ConfirmField,
  type ConfirmItem,
  type ConfirmSummary,
  type PendingConfirmation,
} from './provider-confirm-model.js';
import { visibleHtml } from './visible-text.js';

const BASE = '/api/providers/confirmations';
// 他の確認が出ているときに、読み直すまでの間隔。
const RETRY_MS = 2000;
let showing = false;
// 依頼ごとに最後に出した時刻。「あとで決める」で閉じたものを、通知の繰り返しですぐ開き直さない。
const shownAt = new Map<string, number>();
// 画面の時計で時間切れにした依頼。Hub の一覧に一瞬残っていても、もう出さない。
const expiredIds = new Set<string>();
let retryTimer: ReturnType<typeof setTimeout> | null = null;

// 画面に出す文字は、見えない制御文字を U+XXXX の形で見せてからエスケープする（visible-text.ts）。
function shown(value: string): string {
  return visibleHtml(value);
}
function itemHtml(item: ConfirmItem): string {
  const mark = item.dangerous
    ? ` <span class="provider-confirm-danger" title="${escapeHtml(t('provider_confirm_danger_arg'))}">${escapeHtml(t('provider_confirm_danger'))}</span>`
    : '';
  return `<li class="${item.dangerous ? 'provider-confirm-arg--danger' : ''}"><code>${shown(item.text)}</code>${mark}</li>`;
}
function fieldHtml(field: ConfirmField): string {
  const notes: string[] = [];
  if (field.dangerous) notes.push(`<span class="provider-confirm-danger">${escapeHtml(t('provider_confirm_danger'))}</span>`);
  if (field.nameDangerous) notes.push(`<span class="provider-confirm-note">${escapeHtml(t('provider_confirm_danger_name'))}</span>`);
  if (field.notInChoices) notes.push(`<span class="provider-confirm-note">${escapeHtml(t('provider_confirm_not_in_choices'))}</span>`);
  const list = field.items.length
    ? `<ul class="provider-confirm-args">${field.items.map(itemHtml).join('')}</ul>`
    : `<span class="provider-confirm-none">${escapeHtml(t('provider_confirm_no_args'))}</span>`;
  return `<div class="provider-confirm-row"><div class="provider-confirm-label"><code>${shown(field.path)}</code></div><div class="provider-confirm-value">${notes.join(' ')}${list}</div></div>`;
}
function row(label: string, valueHtml: string): string {
  return `<div class="provider-confirm-row"><div class="provider-confirm-label">${escapeHtml(label)}</div><div class="provider-confirm-value">${valueHtml}</div></div>`;
}

export function summaryHtml(summary: ConfirmSummary): string {
  const parts = [row(t('provider_confirm_id'), `<code>${shown(summary.id)}</code>`)];
  if (summary.displayName) parts.push(row(t('provider_confirm_name'), shown(summary.displayName)));
  if (summary.kind === 'remove') {
    if (summary.command) parts.push(row(t('provider_confirm_command'), `<code>${shown(summary.command)}</code>`));
  } else {
    // 実行されうるものは全部出す（コマンド・実行ファイルの候補・引数・環境変数。モードごと・版ごとも）。
    for (const field of summary.fields) parts.push(fieldHtml(field));
    if (summary.humanOnly) parts.push(row('', escapeHtml(t('provider_confirm_human_only'))));
    if (summary.unattendedBoardRuns) {
      parts.push(
        row('', `<span class="provider-confirm-danger">${escapeHtml(t('provider_confirm_unattended_board_runs'))}</span>`),
      );
    }
  }
  return parts.join('');
}

// 自分の枠のほかに、本人が向き合っている確認が開いているか。子の起動の確認は <dialog> の
// showModal で一番上に出るので、その下にこの確認を重ねると、見えないまま Esc 1 回で両方が閉じる。
function anotherModalOpen(own: HTMLElement): boolean {
  for (const el of document.querySelectorAll<HTMLElement>('dialog[open], .aac-wheel-overlay')) {
    if (el === own || own.contains(el)) continue;
    if (el.tagName === 'DIALOG') {
      if ((el as HTMLDialogElement).open) return true;
      continue;
    }
    if (el.hidden) continue;
    if (getComputedStyle(el).display === 'none') continue;
    return true;
  }
  return false;
}

async function decide(pending: PendingConfirmation, action: 'approve' | 'deny'): Promise<void> {
  let key = 'provider_confirm_failed';
  try {
    const response = await apiFetch(`${BASE}/${encodeURIComponent(pending.id)}/${action}`, { method: 'POST' });
    const body = await response.json().catch(() => null) as { status?: number } | null;
    key = decisionResultKey(action, response, body);
  } catch (_) {
    // 通信に失敗したら、押した結果は分からない。Hub 側の依頼は時間切れで消える。
  }
  showToast(t(key), undefined, 4000);
}

// answered: 承認か拒否を送った。later: 本人が「あとで決める」か Esc で閉じた。
// expired: Hub の時間切れで閉じた。displaced: 他の確認に枠を取られた（本人は何もしていない）。
type DialogOutcome = 'answered' | 'later' | 'expired' | 'displaced';

function showDialog(pending: PendingConfirmation, overlay: HTMLElement): Promise<DialogOutcome> {
  return new Promise((resolve) => {
    const summary = pending.summary;
    const adding = summary.kind === 'add';
    const dialog = document.createElement('div');
    dialog.className = `confirm-dialog confirm-dialog--${summary.dangerous ? 'danger' : 'default'} ${uiModalClass('md')} provider-confirm-dialog`;
    dialog.innerHTML = `
      <div class="confirm-icon" aria-hidden="true">!</div>
      <div class="confirm-body ui-modal__body">
        <div class="confirm-title ui-modal__title">${escapeHtml(t(adding ? 'provider_confirm_title_add' : 'provider_confirm_title_remove'))}</div>
        <div class="confirm-message">${escapeHtml(t(adding ? 'provider_confirm_lead_add' : 'provider_confirm_lead_remove'))}</div>
        ${summary.dangerous ? `<div class="provider-confirm-banner">${escapeHtml(t('provider_confirm_danger_banner'))}</div>` : ''}
        <div class="provider-confirm-summary">${summaryHtml(summary)}</div>
        <div class="provider-confirm-expires" data-provider-confirm-expires></div>
      </div>
      <div class="confirm-actions ui-modal__actions">
        <button class="${uiButtonClass('quiet')}" id="provider-confirm-later">${escapeHtml(t('provider_confirm_later'))}</button>
        <button class="${uiButtonClass('secondary')}" id="provider-confirm-deny">${escapeHtml(t('provider_confirm_deny'))}</button>
        <button class="${uiButtonClass(summary.dangerous || !adding ? 'danger' : 'primary')}" id="provider-confirm-approve">${escapeHtml(t(adding ? 'provider_confirm_approve_add' : 'provider_confirm_approve_remove'))}</button>
      </div>
    `;
    overlay.innerHTML = '';
    overlay.hidden = false;
    overlay.appendChild(dialog);
    let closed = false;
    // 残り時間の表示と、Hub の時間切れに合わせて自分で閉じる時計。Hub は時間切れの依頼に答えを
    // 受けないので、開いたままにすると、押しても「もう待っていない」としか返らない。
    const deadline = Date.now() + expiryDelayMs(pending);
    const expiresEl = dialog.querySelector('[data-provider-confirm-expires]') as HTMLElement | null;
    const renderLeft = () => {
      const seconds = Math.max(0, Math.ceil((deadline - Date.now()) / 1000));
      if (expiresEl) expiresEl.textContent = t('provider_confirm_expires', { seconds: String(seconds) });
    };
    renderLeft();
    const ticker = setInterval(renderLeft, 1000);
    const expiryTimer = setTimeout(() => {
      if (closed) return;
      close('expired');
      showToast(t('provider_confirm_expired'), undefined, 4000);
    }, Math.max(0, deadline - Date.now()));
    // 他の確認枠（appConfirm など）が枠を使い始めたら、自分のダイアログは取り除かれる。
    // そのときも後始末（待ちの解除・キー監視・時計の解除）をして、次の確認が出せる状態に戻す。
    const watcher = new MutationObserver(() => { if (!dialog.isConnected) close('displaced'); });
    function close(outcome: DialogOutcome, resolveNow = true): void {
      if (closed) return;
      closed = true;
      watcher.disconnect();
      clearInterval(ticker);
      clearTimeout(expiryTimer);
      document.removeEventListener('keydown', onKey);
      // 枠がまだ自分のものであるときだけ片づける（他の確認が使い始めていたら触らない）。
      if (dialog.isConnected) {
        overlay.hidden = true;
        overlay.innerHTML = '';
      }
      if (resolveNow) resolve(outcome);
    }
    const answer = (action: 'approve' | 'deny') => async (event: Event) => {
      event.stopPropagation();
      if (closed) return;
      close('answered', false);
      await decide(pending, action);
      resolve('answered');
    };
    // Escape と「あとで決める」は答えない。依頼は時間切れまで待ち、時間切れなら何も変わらない。
    // 上に別の確認（子の起動の <dialog> など）が開いているときの Esc は、そちらのもの。
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || anotherModalOpen(overlay)) return;
      close('later');
    };
    dialog.querySelector('#provider-confirm-later')?.addEventListener('click', (event) => { event.stopPropagation(); close('later'); });
    dialog.querySelector('#provider-confirm-deny')?.addEventListener('click', answer('deny'));
    dialog.querySelector('#provider-confirm-approve')?.addEventListener('click', answer('approve'));
    document.addEventListener('keydown', onKey);
    watcher.observe(overlay, { childList: true });
    // 既定の操作は拒否側（危険なものを誤って承認しない）。
    (dialog.querySelector('#provider-confirm-deny') as HTMLButtonElement | null)?.focus();
  });
}

function scheduleRetry(): void {
  if (retryTimer) clearTimeout(retryTimer);
  retryTimer = setTimeout(() => { retryTimer = null; void checkProviderConfirmations(); }, RETRY_MS);
}

// 待っている依頼を読み、今出してよいものを 1 件ずつ見せる。「あとで決める」で閉じたものは間隔が
// 空くまで飛ばし、その後ろに待っている依頼を続けて出す。他の確認が出ているときは少し待って読み直す。
export async function checkProviderConfirmations(): Promise<void> {
  if (showing) return;
  showing = true;
  try {
    for (let guard = 0; guard < 8; guard += 1) {
      const response = await apiFetch(BASE);
      if (!response.ok) return;
      const list = parsePending(await response.json().catch(() => null)).filter((p) => !expiredIds.has(p.id));
      const next = nextDueConfirmation(list, shownAt, Date.now());
      if (!next) return;
      const overlay = document.getElementById('model-picker-overlay');
      if (!overlay) return;
      if (!overlay.hidden || anotherModalOpen(overlay)) {
        scheduleRetry();
        return;
      }
      shownAt.set(next.id, Date.now());
      const outcome = await showDialog(next, overlay);
      if (outcome === 'expired') expiredIds.add(next.id);
      if (outcome === 'displaced') {
        // 本人はまだ見ていない。他の確認が済んだあとに、もう一度出す。
        shownAt.delete(next.id);
        scheduleRetry();
        return;
      }
    }
  } catch (_) {
    // 読めなければ出さない。次の通知か読み込みでもう一度読む。
  } finally {
    showing = false;
  }
}
