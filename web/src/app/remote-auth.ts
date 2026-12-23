// --- ESM imports (generated) ---
import { t } from '../i18n.js';
import { adoptRotatedToken, apiFetch, apiFetchVerified, showToast } from './util.js';
import { appConfirm } from './settings.js';

// ---- リモートアクセス保護（plan_hub-remote-auth.md C3）----
//   - 全アクセス失効ボタン（キルスイッチ / B）: token + cookie secret をローテーションし全端末を弾く。
//   - 任意リモート PIN（A）: 設定/変更/解除。remote 未認証なら PIN ログインモーダルを出す。
//   - ロックアウト中は Retry-After を表示する。
// loopback（このPC）からは PIN 不要・モーダルも出さない。

function authApi(path: string, init?: RequestInit): Promise<Response> {
  return apiFetch(path, init);

}

const jsonInit = (bodyObj: unknown): RequestInit => ({
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify(bodyObj),
});

// ---- B: 全アクセス失効 ----
async function revokeAll(btn: HTMLElement): Promise<void> {
  const ok = await appConfirm({
    action: 'revoke',
    message: t('revoke_all_confirm_message'),
    kind: 'danger',
  });
  if (!ok) return;
  try {
    const res = await authApi('/api/auth/revoke-all', { method: 'POST' });
    if (!res.ok) {
      showToast(t('revoke_all_failed'), btn);
      return;
    }
    const data = await res.json().catch(() => ({}));
    // この画面自身も新しい token に切り替わる。新 token は、今この画面を開いている origin
    // （送る前に hub-proof で確かめた相手）の保存先にだけ入れ、URL には載せない。
    // 固定の 127.0.0.1 の URL へ移すと、別の端末・別のポートでは token が別のプログラムへ
    // 渡るか、履歴に残る（監査 C03）。保存できなければ、token なしの再読み込みで再認証へ進む。
    adoptRotatedToken(data?.token);
    location.reload();
  } catch (_) {
    showToast(t('revoke_all_failed'), btn);
  }
}

// ---- A: 任意 PIN 設定/状態 ----
async function loadPINStatus(): Promise<void> {
  const statusEl = document.getElementById('remote-pin-status');
  const clearBtn = document.getElementById('remote-pin-clear-btn') as HTMLButtonElement | null;
  try {
    const res = await authApi('/api/auth/status');
    if (!res.ok) return;
    const data = await res.json();
    const enabled = !!data.pin_enabled;
    if (statusEl) statusEl.textContent = enabled ? t('settings_remote_pin_on') : t('settings_remote_pin_off');
    if (clearBtn) clearBtn.hidden = !enabled;
    // 遠隔公開設定（allowed_hosts / trusted_networks）があるのに PIN 未設定なら
    // ヒントを出す（2026-09-01 監査 MAC-04 の代替。必須化はしない）。
    const exposedHint = document.getElementById('remote-pin-exposed-hint');
    if (exposedHint) exposedHint.hidden = !(data.remote_exposed && !enabled);
  } catch (_) {}
}

async function setPIN(btn: HTMLElement): Promise<void> {
  const input = document.getElementById('remote-pin-input') as HTMLInputElement | null;
  const pin = (input?.value || '').trim();
  if (!/^[0-9]{6,}$/.test(pin)) {
    showToast(t('settings_remote_pin_format'), btn);
    return;
  }
  try {
    const res = await apiFetchVerified('/api/auth/set-pin', jsonInit({ pin }));
    if (!res.ok) {
      showToast(t('settings_remote_pin_set_failed'), btn);
      return;
    }
    if (input) input.value = '';
    showToast(t('settings_remote_pin_set_done'), btn);
    void loadPINStatus();
  } catch (_) {
    showToast(t('settings_remote_pin_set_failed'), btn);
  }
}

async function clearPIN(btn: HTMLElement): Promise<void> {
  const ok = await appConfirm({
    action: 'clear',
    message: t('settings_remote_pin_clear_msg'),
    kind: 'warn',
  });
  if (!ok) return;
  try {
    const res = await authApi('/api/auth/set-pin', jsonInit({ clear: true }));
    if (!res.ok) {
      showToast(t('settings_remote_pin_clear_failed'), btn);
      return;
    }
    showToast(t('settings_remote_pin_clear_done'), btn);
    void loadPINStatus();
  } catch (_) {
    showToast(t('settings_remote_pin_clear_failed'), btn);
  }
}

// ---- A: PIN ログインモーダル ----
function showPINLogin(): void {
  const overlay = document.getElementById('pin-login-overlay');
  if (!overlay) return;
  overlay.hidden = false;
  const input = document.getElementById('pin-login-input') as HTMLInputElement | null;
  input?.focus();
}

async function submitPINLogin(): Promise<void> {
  const input = document.getElementById('pin-login-input') as HTMLInputElement | null;
  const errEl = document.getElementById('pin-login-error');
  const submitBtn = document.getElementById('pin-login-submit') as HTMLButtonElement | null;
  const pin = (input?.value || '').trim();
  if (!pin) return;
  if (errEl) errEl.hidden = true;
  if (submitBtn) submitBtn.disabled = true;
  try {
    const res = await apiFetchVerified('/api/auth/login', jsonInit({ pin }));
    if (res.ok) {
      // 認証成功 → cookie が付いた状態でリロードし WS 等を張り直す。
      location.reload();
      return;
    }
    let msg = t('pin_login_wrong');
    if (res.status === 429) {
      const ra = res.headers.get('Retry-After');
      msg = ra ? t('pin_login_locked').replace('{sec}', ra) : t('pin_login_locked_generic');
    }
    if (errEl) {
      errEl.textContent = msg;
      errEl.hidden = false;
    }
    if (input) input.value = '';
  } catch (_) {
    if (errEl) {
      errEl.textContent = t('pin_login_error');
      errEl.hidden = false;
    }
  } finally {
    if (submitBtn) submitBtn.disabled = false;
    input?.focus();
  }
}

// The server also recognizes forwarded loopback connections as remote.
// Recheck after WS closure so expiry does not leave the browser retrying unseen.
async function checkRemotePINGate(): Promise<void> {
  try {
    const res = await authApi('/api/auth/status');
    if (!res.ok) return;
    const data = await res.json();
    if (data.pin_enabled && data.remote && !data.authed) {
      showPINLogin();
    } else {
      const overlay = document.getElementById('pin-login-overlay');
      if (overlay) overlay.hidden = true;
    }
  } catch (_) {}
}

export function initRemoteAuth(): void {
  document.addEventListener('remote-auth-check', () => void checkRemotePINGate());
  const revokeBtn = document.getElementById('revoke-all-btn');
  revokeBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    void revokeAll(revokeBtn);
  });

  const setBtn = document.getElementById('remote-pin-set-btn');
  setBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    void setPIN(setBtn);
  });

  const clearBtn = document.getElementById('remote-pin-clear-btn');
  clearBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    void clearPIN(clearBtn);
  });

  const setInput = document.getElementById('remote-pin-input');
  setInput?.addEventListener('keydown', (e) => {
    if ((e as KeyboardEvent).key === 'Enter') {
      e.preventDefault();
      if (setBtn) void setPIN(setBtn);
    }
  });

  const submitBtn = document.getElementById('pin-login-submit');
  submitBtn?.addEventListener('click', () => void submitPINLogin());
  const loginInput = document.getElementById('pin-login-input');
  loginInput?.addEventListener('keydown', (e) => {
    if ((e as KeyboardEvent).key === 'Enter') {
      e.preventDefault();
      void submitPINLogin();
    }
  });

  // 設定パネルを開いたら PIN 状態を更新。
  document.getElementById('settings-btn')?.addEventListener('click', () => void loadPINStatus());

  void checkRemotePINGate();
}
