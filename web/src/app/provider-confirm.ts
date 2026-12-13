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
  dueForDisplay,
  parsePending,
  showInvisible,
  type ConfirmField,
  type ConfirmItem,
  type ConfirmSummary,
  type PendingConfirmation,
} from './provider-confirm-model.js';

const BASE = '/api/providers/confirmations';
let showing = false;
// 依頼ごとに最後に出した時刻。「あとで決める」で閉じたものを、通知の繰り返しですぐ開き直さない。
const shownAt = new Map<string, number>();
let retryTimer: ReturnType<typeof setTimeout> | null = null;

// 画面に出す文字は、見えない制御文字を U+XXXX の形で見せてからエスケープする。
function shown(value: string): string {
  return escapeHtml(showInvisible(value));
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
  }
  return parts.join('');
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

function showDialog(pending: PendingConfirmation): Promise<void> {
  return new Promise((resolve) => {
    const overlay = document.getElementById('model-picker-overlay');
    if (!overlay || !overlay.hidden) { resolve(); return; }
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
        <div class="provider-confirm-expires">${escapeHtml(t('provider_confirm_expires', { seconds: String(pending.expiresInSeconds) }))}</div>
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
    // 他の確認枠（appConfirm など）が枠を使い始めたら、自分のダイアログは取り除かれる。
    // そのときも後始末（待ちの解除・キー監視の解除）をして、次の確認が出せる状態に戻す。
    const watcher = new MutationObserver(() => { if (!dialog.isConnected) close(); });
    const close = () => {
      if (closed) return;
      closed = true;
      watcher.disconnect();
      document.removeEventListener('keydown', onKey);
      // 枠がまだ自分のものであるときだけ片づける（他の確認が使い始めていたら触らない）。
      if (dialog.isConnected) {
        overlay.hidden = true;
        overlay.innerHTML = '';
      }
      resolve();
    };
    const answer = (action: 'approve' | 'deny') => async (event: Event) => {
      event.stopPropagation();
      close();
      await decide(pending, action);
    };
    // Escape と「あとで決める」は答えない。依頼は時間切れまで待ち、時間切れなら何も変わらない。
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') close(); };
    dialog.querySelector('#provider-confirm-later')?.addEventListener('click', (event) => { event.stopPropagation(); close(); });
    dialog.querySelector('#provider-confirm-deny')?.addEventListener('click', answer('deny'));
    dialog.querySelector('#provider-confirm-approve')?.addEventListener('click', answer('approve'));
    document.addEventListener('keydown', onKey);
    watcher.observe(overlay, { childList: true });
    // 既定の操作は拒否側（危険なものを誤って承認しない）。
    (dialog.querySelector('#provider-confirm-deny') as HTMLButtonElement | null)?.focus();
  });
}

// 待っている依頼を読み、1 件ずつ見せる。他の確認枠が出ているときは少し待って読み直す。
export async function checkProviderConfirmations(): Promise<void> {
  if (showing) return;
  showing = true;
  try {
    for (let guard = 0; guard < 8; guard += 1) {
      const response = await apiFetch(BASE);
      if (!response.ok) return;
      const list = parsePending(await response.json().catch(() => null));
      const next = list[0];
      if (!next) return;
      const overlay = document.getElementById('model-picker-overlay');
      if (!overlay || !overlay.hidden) {
        if (retryTimer) clearTimeout(retryTimer);
        retryTimer = setTimeout(() => { void checkProviderConfirmations(); }, 2000);
        return;
      }
      if (!dueForDisplay(next.id, shownAt, Date.now())) return;
      shownAt.set(next.id, Date.now());
      await showDialog(next);
      // 「あとで決める」で閉じたものを続けて出し直さない（間隔が空いたあとの通知か読み込みで出る）。
      return;
    }
  } catch (_) {
    // 読めなければ出さない。次の通知か読み込みでもう一度読む。
  } finally {
    showing = false;
  }
}
