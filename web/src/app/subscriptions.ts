// --- ESM imports (generated) ---
import { providerLongLabel } from './provider-declarations.js';
import { t } from '../i18n.js';
import { confirmationLabels } from './confirmation-labels.js';
import { apiFetch, escapeHtml, showToast } from './util.js';
import { appConfirm } from './settings.js';

// ---- Settings > Subscriptions（plan_multi-subscription-pool C4）----
//
// 1 つの AI CLI に複数のログインを持たせ、セッション起動時にどれを使うか選ぶための
// 管理画面。ここで扱うのは「profile が何個あって、どれが有効か」だけで、
// **token / 認証ファイルの中身は Hub API から返ってこないし、ここにも出さない。**

export interface SubscriptionProfileEntry {
  provider: string;
  id: string;
  name?: string;
  plan?: string;
  enabled: boolean;
  /** 利用者が申告した、この契約のアカウントでのブラウザ操作の可否。無いときは「不明」。 */
  browser_use?: 'yes' | 'no';
  /**
   * この契約で起動する CLI に、本人の skill と全体の指示を渡さないか。
   * 渡さないに対応する provider の契約（と、手で渡さないにされた契約）にだけ来る。
   */
  withhold_user_context?: boolean;
  profile_dir?: string;
  exists: boolean;
  issue?: string;
  /** この契約に足りない安全設定の項目名（値は来ない）。 */
  policy_missing?: string[];
  /** 同じアカウントでログインしている他の契約の表示名。アカウントの値そのものは来ない。 */
  same_account_as?: string[];
}

export interface SubscriptionProviderEntry {
  provider: string;
  supported: boolean;
  env_var?: string;
  /** 本人の skill と全体の指示を渡さない契約を作れる provider か。 */
  withhold_supported?: boolean;
  /** 本人が足した AI CLI（定義に設定フォルダの環境変数がある）。ログイン状態の確認は無い。 */
  registered?: boolean;
  profiles: SubscriptionProfileEntry[];
}

export interface BrowserCapability {
  status: 'ready' | 'installing' | 'partial' | 'missing' | 'na';
  declared: '' | 'yes' | 'no';
  detail: string[];
}

export interface SkillsCapability {
  status: 'ready' | 'withheld' | 'empty' | 'na';
  linked: boolean;
  count: number;
  withheld: boolean;
}

export interface McpCapability {
  supported: boolean;
  count: number;
  active_count: number;
}

export interface SeedDriftCapability {
  status: 'clean' | 'drifted' | 'pending' | 'policy_missing' | 'error' | 'na';
  added: string[];
  changed: string[];
  policy_missing: string[];
  pending_files: string[];
}

export interface ProfileCapabilities {
  provider: string;
  id: string;
  exists: boolean;
  browser: BrowserCapability;
  skills: SkillsCapability;
  mcp: McpCapability;
  seed: SeedDriftCapability;
}

// 2 本目の契約を足すときに 1 回だけ出す同意ゲート（localStorage で記憶）。
// mobile-connect の同意ゲートと同じ作りにしてある。
const LS_STACKING_CONSENT = 'ai_cli_hub_subscription_stacking_consent';

function lsGet(key: string): string | null {
  try { return localStorage.getItem(key); } catch (_) { return null; }
}
function lsSet(key: string, value: string): void {
  try { localStorage.setItem(key, value); } catch (_) { /* private mode 等は無視 */ }
}

/** README のセキュリティ節（複数契約の注意はこの中）。settings の README ボタンと同じ言語分岐。 */
function readmeSecurityUrl(): string {
  const base = 'https://github.com/ishizakahiroshi/many-ai-cli/blob/main/';
  if (window.__lang === 'ja') return base + 'README.ja.md#セキュリティ';
  if (window.__lang === 'vi') return base + 'README.vi.md';
  return base + 'README.md#security--privacy';
}

let cachedProviders: SubscriptionProviderEntry[] = [];
/** プロファイルごとの読み取り専用機能マトリクス（"provider/id"）。認証情報は含まれない。 */
let cachedCapabilities = new Map<string, ProfileCapabilities>();
/** ログインしていないと確認できた契約（"provider/id"）。 */
let loggedOut = new Set<string>();
let loadPromise: Promise<SubscriptionProviderEntry[]> | null = null;
let capabilitiesPromise: Promise<void> | null = null;
const changeListeners = new Set<() => void>();

function providerLabel(provider: string): string {
  return providerLongLabel(provider);
}

function subsApi(path: string, init?: RequestInit): Promise<Response> {
  return apiFetch(path, init);

}

const jsonInit = (bodyObj: unknown): RequestInit => ({
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify(bodyObj),
});

/** 直近に取得した provider 一覧（spawn パネルが同期的に参照する）。 */
export function getSubscriptionProviders(): SubscriptionProviderEntry[] {
  return cachedProviders;
}

/** provider の「選択できる」profile（有効かつ設定が壊れていないもの）だけを返す。 */
export function selectableProfiles(provider: string): SubscriptionProfileEntry[] {
  const entry = cachedProviders.find((p) => p.provider === provider);
  if (!entry || !entry.supported) return [];
  return entry.profiles.filter((p) => p.enabled && !p.issue);
}

/**
 * 起動画面の契約の選択肢に添える、ブラウザ操作の申告の短い表示。
 * 「不明」（未申告）のときは何も足さない。申告が無い契約を「使えない」と読ませないため。
 */
export function browserUseHint(p: SubscriptionProfileEntry): string {
  if (p.browser_use === 'yes') return t('spawn_subscription_browser_yes');
  if (p.browser_use === 'no') return t('spawn_subscription_browser_no');
  return '';
}

export function onSubscriptionsChanged(cb: () => void): void {
  changeListeners.add(cb);
}

function notifyChanged(): void {
  changeListeners.forEach((cb) => {
    try { cb(); } catch (_) {}
  });
}

function applyPayload(data: unknown): SubscriptionProviderEntry[] {
  const providers = (data as { providers?: SubscriptionProviderEntry[] })?.providers;
  cachedProviders = Array.isArray(providers) ? providers : [];
  notifyChanged();
  return cachedProviders;
}

/** 一覧を取り直す。失敗しても例外を投げず、空配列にフォールバックする。 */
export async function loadSubscriptions(force = false): Promise<SubscriptionProviderEntry[]> {
  if (!force && loadPromise) return loadPromise;
  loadPromise = (async () => {
    try {
      const res = await subsApi('/api/subscriptions');
      if (!res.ok) return cachedProviders;
      return applyPayload(await res.json());
    } catch (_) {
      return cachedProviders;
    }
  })();
  const result = await loadPromise;
  loadPromise = null;
  return result;
}

/** プロファイルごとの機能・設定同期状態を取り直す（読み取り専用・認証情報なし）。 */
export async function loadCapabilities(force = false): Promise<void> {
  if (!force && capabilitiesPromise) return capabilitiesPromise;
  capabilitiesPromise = (async () => {
    try {
      const res = await subsApi('/api/subscriptions/capabilities');
      if (!res.ok) return;
      const data = await res.json() as {
        providers?: { provider?: string; profiles?: ProfileCapabilities[] }[];
      };
      const next = new Map<string, ProfileCapabilities>();
      for (const entry of data.providers || []) {
        for (const cap of entry.profiles || []) {
          if (cap?.provider && cap?.id) next.set(`${cap.provider}/${cap.id}`, cap);
        }
      }
      cachedCapabilities = next;
    } catch (_) {
      /* 取得できないときは既存の表示を保つ */
    }
  })();
  await capabilitiesPromise;
  capabilitiesPromise = null;
}

function capPill(text: string, tone: 'ok' | 'warn' | 'muted', tooltip?: string): string {
  const tip = tooltip ? ` data-tooltip="${escapeHtml(tooltip)}"` : '';
  return `<span class="subs-cap-pill subs-cap-pill--${tone}"${tip}>${escapeHtml(text)}</span>`;
}

function capabilitiesRowHtml(provider: string, id: string): string {
  const cap = cachedCapabilities.get(`${provider}/${id}`);
  if (!cap) return '';
  if (!cap.exists && cap.seed.status !== 'policy_missing' && cap.seed.status !== 'pending') return '';

  const pills: string[] = [];

  const browserStatus = cap.browser?.status || 'na';
  if (browserStatus !== 'na') {
    const tone = browserStatus === 'ready' ? 'ok' : (browserStatus === 'installing' ? 'muted' : 'warn');
    const key =
      browserStatus === 'ready' ? 'subs_cap_browser_ready' :
      browserStatus === 'installing' ? 'subs_cap_browser_installing' :
      browserStatus === 'partial' ? 'subs_cap_browser_partial' :
      'subs_cap_browser_missing';
    const detail = Array.isArray(cap.browser.detail) && cap.browser.detail.length > 0
      ? cap.browser.detail.join(', ')
      : browserStatus;
    pills.push(capPill(t(key), tone, t('subs_cap_browser_tooltip', { detail })));
  }

  const skills = cap.skills;
  if (skills && skills.status !== 'na') {
    let text = t('subs_cap_skills_empty');
    let tone: 'ok' | 'warn' | 'muted' = 'muted';
    if (skills.withheld || skills.status === 'withheld') {
      text = t('subs_cap_skills_withheld');
      tone = 'muted';
    } else if (skills.linked) {
      text = t('subs_cap_skills_linked', { count: skills.count });
      tone = 'ok';
    } else if (skills.count > 0) {
      text = t('subs_cap_skills_ready', { count: skills.count });
      tone = 'ok';
    }
    pills.push(capPill(text, tone, t('subs_cap_skills_tooltip')));
  }

  const mcp = cap.mcp;
  if (mcp && mcp.supported) {
    const text = mcp.active_count !== mcp.count
      ? t('subs_cap_mcp_active', { active: mcp.active_count, count: mcp.count })
      : t('subs_cap_mcp_count', { count: mcp.count });
    const tone: 'ok' | 'warn' | 'muted' = mcp.active_count > 0 ? 'ok' : 'muted';
    pills.push(capPill(text, tone, t('subs_cap_mcp_tooltip')));
  }

  const seed = cap.seed;
  if (seed && seed.status !== 'na') {
    let text = t('subs_cap_seed_clean');
    let tone: 'ok' | 'warn' | 'muted' = 'ok';
    let items: string[] = [];
    if (seed.status === 'policy_missing') {
      text = t('subs_cap_seed_policy');
      tone = 'warn';
      items = seed.policy_missing || [];
    } else if (seed.status === 'drifted') {
      items = [...(seed.added || []), ...(seed.changed || [])];
      text = t('subs_cap_seed_drifted', { count: items.length });
      tone = 'warn';
    } else if (seed.status === 'pending') {
      items = seed.pending_files || [];
      text = t('subs_cap_seed_pending', { count: items.length });
      tone = 'muted';
    } else if (seed.status === 'error') {
      text = t('subs_cap_seed_error');
      tone = 'warn';
    }
    const tip = items.length > 0 ? t('subs_cap_seed_tooltip', { items: items.join(', ') }) : undefined;
    pills.push(capPill(text, tone, tip));
  }

  if (pills.length === 0) return '';
  return `<div class="subs-caps">${pills.join('')}</div>`;
}

function setError(message: string): void {
  const el = document.getElementById('subs-error');
  if (!el) return;
  el.textContent = message;
  el.hidden = !message;
}

function sameAccountNames(p: SubscriptionProfileEntry): string {
  return Array.isArray(p.same_account_as) ? p.same_account_as.join(', ') : '';
}

function statusText(p: SubscriptionProfileEntry): string {
  if (p.issue) return p.issue;
  if (!p.enabled) return t('subs_status_disabled');
  const missing = p.policy_missing?.length ? t('subs_status_policy_missing') : '';
  if (!p.exists || loggedOut.has(`${p.provider}/${p.id}`)) {
    return missing ? `${t('subs_status_needs_login')}・${missing}` : t('subs_status_needs_login');
  }
  if (missing) return missing;
  const base = p.plan ? t('subs_status_ready_plan', { plan: p.plan }) : t('subs_status_ready');
  const names = sameAccountNames(p);
  // 別の契約として並べたのに実際は同じアカウント、という取り違えを見えるようにする。
  return names ? `${base} ${t('subs_status_same_account', { names })}` : base;
}

/** 行の「ブラウザ操作」の選択欄。値は 不明 / 使える / 使えない の 3 つで、不明が既定。 */
function browserUseControl(p: SubscriptionProfileEntry): string {
  const current = p.browser_use === 'yes' || p.browser_use === 'no' ? p.browser_use : 'unknown';
  const option = (value: string, key: string) =>
    `<option value="${value}"${value === current ? ' selected' : ''}>${escapeHtml(t(key))}</option>`;
  return (
    `<label class="subs-browser" data-tooltip="${escapeHtml(t('subs_browser_tooltip'))}">` +
    `<span class="subs-browser-label">${escapeHtml(t('subs_browser_label'))}</span>` +
    `<select class="ui-input subs-browser-select" aria-label="${escapeHtml(t('subs_browser_label'))}">` +
    option('unknown', 'subs_browser_unknown') +
    option('yes', 'subs_browser_yes') +
    option('no', 'subs_browser_no') +
    `</select></label>`
  );
}

/**
 * 「本人の skill と全体の指示を渡さない」の切り替え。行では値が来る契約にだけ出し、
 * 追加欄では対応する provider にだけ、入った状態で出す（新しい契約の既定は渡さない）。
 */
function withholdControl(checked: boolean): string {
  return (
    `<label class="subs-withhold">` +
    `<input type="checkbox" class="subs-withhold-check"${checked ? ' checked' : ''}>` +
    `<span class="subs-withhold-label">${escapeHtml(t('subs_withhold_label'))}</span></label>`
  );
}

function renderList(): void {
  const host = document.getElementById('subs-list');
  if (!host) return;
  const supported = cachedProviders.filter((entry) => entry.supported || entry.profiles.length > 0);
  if (supported.length === 0) {
    host.innerHTML = `<div class="settings-note">${escapeHtml(t('subs_none_supported'))}</div>`;
    updateSummary();
    return;
  }
  const listHtml = supported.map((entry) => {
    // 足した AI CLI にはログイン状態を確かめるコマンドが無いので「確認」を出さない。
    const testButton = entry.registered
      ? ''
      : `<button type="button" class="ui-button ui-button--secondary ui-button--compact settings-inline-btn subs-test">${escapeHtml(t('subs_test'))}</button>`;
    const rows = entry.profiles.map((p) => {
      const disabledCls = p.enabled ? '' : ' subs-row--off';
      const issueCls = p.issue ? ' subs-row--issue' : '';
      // ID は「追加した時の表示名」から 1 回だけ採番され、以後 rename しても変わらない
      // （認証ディレクトリ名そのものなので追随させられない）。ラベル無しで表示名の隣に
      // 裸の slug を置くと、表示名と競合する別名に見える。ラベルと tooltip で
      // 「これは保存先の名前で、表示名とは別物」と分かる形にしている。
      return (
        `<div class="subs-row${disabledCls}${issueCls}" data-provider="${escapeHtml(entry.provider)}" data-id="${escapeHtml(p.id)}">` +
        `<input class="ui-input subs-name settings-input-text" type="text" value="${escapeHtml(p.name || '')}" ` +
        `placeholder="${escapeHtml(t('subs_name_placeholder'))}" aria-label="${escapeHtml(t('subs_name_placeholder'))}">` +
        `<span class="subs-id" data-tooltip="${escapeHtml(t('subs_id_tooltip'))}">` +
        `<span class="subs-id-label">${escapeHtml(t('subs_id_label'))}</span>` +
        `<span class="subs-id-value">${escapeHtml(p.id)}</span></span>` +
        browserUseControl(p) +
        (typeof p.withhold_user_context === 'boolean' ? withholdControl(p.withhold_user_context) : '') +
        `<span class="subs-status${sameAccountNames(p) ? ' subs-status--warn' : ''}">${escapeHtml(statusText(p))}</span>` +
        `<div class="subs-actions">` +
        (p.policy_missing?.length
          ? `<button type="button" class="ui-button ui-button--primary ui-button--compact settings-inline-btn subs-policy">${escapeHtml(t('subs_policy_copy'))}</button>`
          : '') +
        `<button type="button" class="ui-button ui-button--secondary ui-button--compact settings-inline-btn subs-login">${escapeHtml(t('subs_login'))}</button>` +
        testButton +
        `<button type="button" class="ui-button ui-button--secondary ui-button--compact settings-inline-btn subs-toggle">${escapeHtml(p.enabled ? t('subs_disable') : t('subs_enable'))}</button>` +
        `<button type="button" class="ui-button ui-button--danger ui-button--compact settings-inline-btn danger subs-remove">${escapeHtml(t('subs_remove'))}</button>` +
        `</div>` +
        (p.issue ? '' : capabilitiesRowHtml(entry.provider, p.id)) +
        `</div>`
      );
    }).join('');
    const envNote = entry.env_var
      ? `<span class="subs-envvar" data-tooltip="${escapeHtml(t('subs_env_var_tooltip'))}">${escapeHtml(entry.env_var)}</span>`
      : '';
    const unsupported = entry.supported
      ? ''
      : `<div class="settings-note settings-note-warn">${escapeHtml(t('subs_provider_unsupported'))}</div>`;
    const addRow = entry.supported
      ? `<div class="subs-add" data-provider="${escapeHtml(entry.provider)}">` +
        `<input class="ui-input subs-add-name settings-input-text" type="text" placeholder="${escapeHtml(t('subs_add_placeholder'))}" ` +
        `aria-label="${escapeHtml(t('subs_add_placeholder'))}">` +
        (entry.withhold_supported ? withholdControl(true) : '') +
        `<button type="button" class="ui-button ui-button--secondary ui-button--compact settings-inline-btn subs-add-btn">${escapeHtml(t('subs_add'))}</button>` +
        `</div>`
      : '';
    // 何が隠れて何が残るか、切り替えたあといつ効くかは、触る前に読めるよう地の文で出す。
    // 複数アカウントを持ってよいかは会社ごとに違う。足した AI CLI は本人の判断で使うことを、契約の上に常に出す。
    const registeredNote = entry.registered
      ? `<div class="settings-note settings-note-warn subs-registered-note">${escapeHtml(t('subs_registered_note', { provider: providerLabel(entry.provider) }))}</div>`
      : '';
    const withholdNote = entry.withhold_supported
      ? `<div class="settings-note subs-withhold-note">${escapeHtml(t('subs_withhold_note', { provider: providerLabel(entry.provider) }))}</div>`
      : '';
    return (
      `<div class="subs-provider" data-provider="${escapeHtml(entry.provider)}">` +
      `<div class="subs-provider-head"><span class="subs-provider-name">${escapeHtml(providerLabel(entry.provider))}</span>${envNote}</div>` +
      unsupported + registeredNote + rows + addRow + withholdNote +
      `</div>`
    );
  }).join('');
  // 同意ダイアログは 1 回で消えるが、複数契約を積んでいる状態は続く。
  // 状態が続くあいだは注意も出し続ける（mobile-connect の警告バーと同じ考え方）。
  const stacked = supported.some((entry) => entry.profiles.length >= 2);
  const noteHtml = stacked
    ? `<div class="settings-note settings-note-warn subs-stacking-note">` +
      `${escapeHtml(t('subs_stacking_note'))} ` +
      `<a href="${escapeHtml(readmeSecurityUrl())}" target="_blank" rel="noopener noreferrer">` +
      `${escapeHtml(t('subs_consent_readme'))}</a></div>`
    : '';
  host.innerHTML = listHtml + noteHtml;
  updateSummary();
}

function updateSummary(): void {
  const el = document.querySelector('.settings-section-current[data-section="subscriptions"]') as HTMLElement | null;
  if (!el) return;
  const count = cachedProviders.reduce((n, entry) => n + entry.profiles.length, 0);
  el.textContent = count === 0 ? t('subs_summary_none') : t('subs_summary_count', { count });
  // 左ナビの現在値は各節の span の写しなので、書き換えたらナビへ知らせる（settings.ts が受ける）。
  document.dispatchEvent(new CustomEvent('settings-current-updated'));
}

function rowContext(el: Element): { provider: string; id: string } | null {
  const row = el.closest('.subs-row') as HTMLElement | null;
  if (!row) return null;
  const provider = row.dataset.provider || '';
  const id = row.dataset.id || '';
  if (!provider || !id) return null;
  return { provider, id };
}

async function postAndRefresh(path: string, body: unknown, btn: HTMLElement, failKey: string): Promise<boolean> {
  try {
    const res = await subsApi(path, jsonInit(body));
    if (!res.ok) {
      const detail = await res.json().catch(() => ({} as { detail?: string }));
      const message = (detail && typeof detail.detail === 'string' && detail.detail) ? detail.detail : t(failKey);
      setError(message);
      showToast(t(failKey), btn);
      return false;
    }
    setError('');
    applyPayload(await res.json().catch(() => ({})));
    renderList();
    void loadCapabilities(true).then(() => {
      if (!document.getElementById('subs-list')?.contains(document.activeElement)) renderList();
    });
    return true;
  } catch (_) {
    showToast(t(failKey), btn);
    return false;
  }
}

/**
 * 2 本目以降の契約を足す前に 1 回だけ出す同意ゲート。
 *
 * 出すのは「規約に適合するか」を Hub 側で判定できないからで、判定の代わりに
 * 材料を渡している。1 本目（＝実質は既定ログインのまま）では出さない。spawn 側の
 * 契約セレクタが profiles.length >= 2 で初めて現れるのと同じ境界。
 *
 * 同意は localStorage に持つ。証跡を作るのが目的ではなく、利用者が 1 度は読んだ
 * 状態を作るのが目的なので、ブラウザを変えたらまた出るくらいで足りる。
 */
function confirmStackingConsent(): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    const overlay = document.getElementById('model-picker-overlay');
    if (!overlay) { resolve(window.confirm(t('subs_consent_title'))); return; }

    const close = (value: boolean) => {
      overlay.removeEventListener('click', onOverlayClick);
      document.removeEventListener('keydown', onKeyDown);
      overlay.hidden = true;
      overlay.innerHTML = '';
      if (value) lsSet(LS_STACKING_CONSENT, '1');
      resolve(value);
    };
    // 設定パネルの「パネル外クリックで閉じる」に拾われないよう伝播を止める（appConfirm と同じ）。
    const onOverlayClick = (e: MouseEvent) => {
      e.stopPropagation();
      if (e.target === overlay) close(false);
    };
    // Enter で確定させない。チェックを入れる操作を省かせないため。
    const onKeyDown = (e: KeyboardEvent) => { if (e.key === 'Escape') close(false); };

    overlay.innerHTML = '';
    overlay.hidden = false;

    const dialog = document.createElement('div');
    dialog.className = 'ui-modal ui-modal--sm confirm-dialog confirm-dialog--warn subs-consent-dialog';
    dialog.innerHTML =
      `<div class="confirm-icon" aria-hidden="true">!</div>` +
      `<div class="ui-modal__body confirm-body">` +
      `<div class="ui-modal__title confirm-title">${escapeHtml(t('subs_consent_title'))}</div>` +
      `<div class="confirm-message">${t('subs_consent_body')}</div>` +
      `<div class="subs-consent-link">` +
      `<a href="${escapeHtml(readmeSecurityUrl())}" target="_blank" rel="noopener noreferrer">` +
      `${escapeHtml(t('subs_consent_readme'))}</a></div>` +
      `<label class="confirm-check">` +
      `<input type="checkbox" id="subs-consent-agree">` +
      `<span>${escapeHtml(t('subs_consent_agree'))}</span></label>` +
      `</div>` +
      `<div class="ui-modal__actions confirm-actions">` +
      `<button class="ui-button ui-button--secondary ui-button--regular confirm-btn" id="subs-consent-cancel">${escapeHtml(confirmationLabels('add').decline)}</button>` +
      `<button class="ui-button ui-button--primary ui-button--regular confirm-btn primary" id="subs-consent-ok">${escapeHtml(confirmationLabels('add').accept)}</button>` +
      `</div>`;
    overlay.appendChild(dialog);

    const chk = document.getElementById('subs-consent-agree') as HTMLInputElement | null;
    const okBtn = document.getElementById('subs-consent-ok') as HTMLButtonElement | null;
    if (okBtn) okBtn.disabled = true;
    chk?.addEventListener('change', () => { if (okBtn) okBtn.disabled = !chk.checked; });
    document.getElementById('subs-consent-cancel')?.addEventListener('click', () => close(false));
    okBtn?.addEventListener('click', () => { if (chk?.checked) close(true); });
    overlay.addEventListener('click', onOverlayClick);
    document.addEventListener('keydown', onKeyDown);
    setTimeout(() => chk?.focus(), 0);
  });
}

async function addProfile(btn: HTMLElement): Promise<void> {
  const box = btn.closest('.subs-add') as HTMLElement | null;
  const provider = box?.dataset.provider || '';
  const input = box?.querySelector('.subs-add-name') as HTMLInputElement | null;
  const name = (input?.value || '').trim();
  if (!provider) return;
  if (!name) {
    showToast(t('subs_add_name_required'), btn);
    input?.focus();
    return;
  }
  // 2 本目を足す＝ spawn 時に契約を選べるようになる境界。ここで 1 度だけ同意を取る。
  const existing = cachedProviders.find((p) => p.provider === provider)?.profiles.length ?? 0;
  if (existing >= 1 && lsGet(LS_STACKING_CONSENT) !== '1') {
    const agreed = await confirmStackingConsent();
    if (!agreed) return;
  }
  // 渡さないに対応する provider だけ、追加欄の切り替えの値を送る（無ければ Hub の既定）。
  const withhold = box?.querySelector('.subs-withhold-check') as HTMLInputElement | null;
  const body = withhold ? { provider, name, withhold_user_context: withhold.checked } : { provider, name };
  const ok = await postAndRefresh('/api/subscriptions', body, btn, 'subs_add_failed');
  if (ok && input) input.value = '';
}

async function renameProfile(input: HTMLInputElement): Promise<void> {
  const ctx = rowContext(input);
  if (!ctx) return;
  await postAndRefresh('/api/subscriptions/update', { ...ctx, name: input.value.trim() }, input, 'subs_rename_failed');
}

async function changeBrowserUse(select: HTMLSelectElement): Promise<void> {
  const ctx = rowContext(select);
  if (!ctx) return;
  const ok = await postAndRefresh('/api/subscriptions/update', { ...ctx, browser_use: select.value }, select, 'subs_browser_failed');
  // 保存できなかったときは、画面だけ新しい値のまま残さず、保存されている値へ戻す。
  if (!ok) renderList();
}

/** 行の「本人の skill と全体の指示を渡さない」を保存する。次のその契約の起動から効く。 */
async function changeWithhold(check: HTMLInputElement): Promise<void> {
  const ctx = rowContext(check);
  if (!ctx) return;
  const ok = await postAndRefresh('/api/subscriptions/update', { ...ctx, withhold_user_context: check.checked }, check, 'subs_withhold_failed');
  // 保存できなかったときは、画面だけ新しい値のまま残さず、保存されている値へ戻す。
  if (!ok) renderList();
}

async function toggleProfile(btn: HTMLElement): Promise<void> {
  const ctx = rowContext(btn);
  if (!ctx) return;
  const entry = cachedProviders.find((p) => p.provider === ctx.provider);
  const profile = entry?.profiles.find((p) => p.id === ctx.id);
  if (!profile) return;
  await postAndRefresh('/api/subscriptions/update', { ...ctx, enabled: !profile.enabled }, btn, 'subs_update_failed');
}

async function removeProfile(btn: HTMLElement): Promise<void> {
  const ctx = rowContext(btn);
  if (!ctx) return;
  // 既定は many-ai-cli の登録解除のみ。vendor CLI の認証ファイル削除は
  // 2 段目の確認を通ったときだけ行う（誤操作で再ログインを強いられないように）。
  const ok = await appConfirm({
    action: 'remove',
    message: t('subs_remove_confirm_message'),
    kind: 'warn',
  });
  if (!ok) return;
  const alsoDelete = await appConfirm({
    title: t('subs_remove_credentials_title'),
    message: t('subs_remove_credentials_message'),
    confirmText: t('subs_remove_credentials_confirm'),
    cancelText: t('subs_remove_credentials_keep'),
    kind: 'danger',
  });
  await postAndRefresh('/api/subscriptions/remove', { ...ctx, delete_credentials: alsoDelete }, btn, 'subs_remove_failed');
}

/** ログインの有無は CLI への問い合わせで分かるので、一覧のあとから反映する。 */
async function refreshLoginState(retries = 3): Promise<void> {
  try {
    const res = await subsApi('/api/subscription-usage');
    if (!res.ok) return;
    const data = await res.json() as {
      providers?: { provider: string; profiles?: { id: string; auth_status?: string; auth_checking?: boolean }[] }[];
    };
    const next = new Set<string>();
    let checking = false;
    for (const entry of data.providers || []) {
      for (const p of entry.profiles || []) {
        if (p.auth_status === 'login_required') next.add(`${entry.provider}/${p.id}`);
        if (p.auth_checking) checking = true;
      }
    }
    const changed = next.size !== loggedOut.size || [...next].some((key) => !loggedOut.has(key));
    loggedOut = next;
    // 名前の入力中に描き直すと入力が消えるので、そのときは次の描画に任せる。
    if (changed && !document.getElementById('subs-list')?.contains(document.activeElement)) renderList();
    if (checking && retries > 0) setTimeout(() => { void refreshLoginState(retries - 1); }, 2500);
  } catch (_) { /* 分からないときは今の表示のまま */ }
}

/** 足りない安全設定の項目名を見せ、承認されたら普段の設定から写す。 */
async function copyPolicy(btn: HTMLButtonElement): Promise<void> {
  const ctx = rowContext(btn);
  if (!ctx) return;
  const names = cachedProviders.find((p) => p.provider === ctx.provider)
    ?.profiles.find((p) => p.id === ctx.id)?.policy_missing || [];
  const ok = await appConfirm({
    action: 'copy',
    title: t('subs_policy_copy'),
    message: t('subs_policy_confirm_message', { items: names.join(', ') }),
    kind: 'warn',
  });
  if (!ok) return;
  btn.disabled = true;
  try {
    const res = await subsApi('/api/subscriptions/policy', jsonInit({ ...ctx, apply: true }));
    if (!res.ok) {
      const detail = await res.json().catch(() => ({} as { detail?: string }));
      setError(detail.detail || t('subs_policy_failed'));
      showToast(t('subs_policy_failed'), btn);
      return;
    }
    setError('');
    showToast(t('subs_policy_copied'), btn);
    await loadSubscriptions(true);
    await loadCapabilities(true);
    renderList();
  } catch (_) {
    showToast(t('subs_policy_failed'), btn);
  } finally {
    btn.disabled = false;
  }
}

async function testProfile(btn: HTMLButtonElement): Promise<void> {
  const ctx = rowContext(btn);
  if (!ctx) return;
  btn.disabled = true;
  const row = btn.closest('.subs-row');
  const statusEl = row?.querySelector('.subs-status') as HTMLElement | null;
  if (statusEl) statusEl.textContent = t('subs_status_checking');
  try {
    const res = await subsApi('/api/subscriptions/test', jsonInit(ctx));
    const data = await res.json().catch(() => ({} as Record<string, unknown>));
    if (!res.ok) {
      const detail = typeof data.detail === 'string' ? data.detail : t('subs_test_failed');
      if (statusEl) statusEl.textContent = detail;
      setError(detail);
      return;
    }
    setError('');
    if (statusEl) {
      statusEl.textContent = data.logged_in
        ? (data.plan ? t('subs_status_signed_in_plan', { plan: String(data.plan) }) : t('subs_status_signed_in'))
        : t('subs_status_needs_login');
    }
    // plan が返った場合 Hub 側が config に書き戻すので一覧を取り直す。
    await loadSubscriptions(true);
    await loadCapabilities(true);
    renderList();
  } catch (_) {
    if (statusEl) statusEl.textContent = t('subs_test_failed');
  } finally {
    btn.disabled = false;
  }
}

async function loginProfile(btn: HTMLButtonElement): Promise<void> {
  const ctx = rowContext(btn);
  if (!ctx) return;
  btn.disabled = true;
  try {
    const res = await subsApi('/api/subscriptions/login', jsonInit(ctx));
    if (!res.ok) {
      const detail = await res.json().catch(() => ({} as { detail?: string }));
      const message = (detail && typeof detail.detail === 'string' && detail.detail) ? detail.detail : t('subs_login_failed');
      setError(message);
      // 下の欄は画面の外になりやすいので、押した行にも理由を出す。
      const rowStatus = btn.closest('.subs-row')?.querySelector('.subs-status');
      if (rowStatus) rowStatus.textContent = `${t('subs_login_failed')}: ${message}`;
      showToast(t('subs_login_failed'), btn);
      return;
    }
    setError('');
    showToast(t('subs_login_started'), btn);
  } catch (_) {
    showToast(t('subs_login_failed'), btn);
  } finally {
    btn.disabled = false;
  }
}

export function initSubscriptions(): void {
  const host = document.getElementById('subs-list');
  if (!host) return;

  host.addEventListener('click', (e) => {
    const target = e.target as HTMLElement | null;
    if (!target) return;
    e.stopPropagation();
    if (target.classList.contains('subs-policy')) { void copyPolicy(target as HTMLButtonElement); return; }
    if (target.classList.contains('subs-add-btn')) { void addProfile(target); return; }
    if (target.classList.contains('subs-test')) { void testProfile(target as HTMLButtonElement); return; }
    if (target.classList.contains('subs-login')) { void loginProfile(target as HTMLButtonElement); return; }
    if (target.classList.contains('subs-toggle')) { void toggleProfile(target); return; }
    if (target.classList.contains('subs-remove')) { void removeProfile(target); return; }
  });

  host.addEventListener('change', (e) => {
    const target = e.target as HTMLElement | null;
    if (target?.classList.contains('subs-name')) void renameProfile(target as HTMLInputElement);
    else if (target?.classList.contains('subs-browser-select')) void changeBrowserUse(target as HTMLSelectElement);
    // 追加欄の切り替えは「追加」を押したときに送るので、ここでは行の分だけ保存する。
    else if (target?.classList.contains('subs-withhold-check') && target.closest('.subs-row')) {
      void changeWithhold(target as HTMLInputElement);
    }
  });

  host.addEventListener('keydown', (e) => {
    const ev = e as KeyboardEvent;
    const target = ev.target as HTMLElement | null;
    if (ev.key !== 'Enter' || !target) return;
    if (target.classList.contains('subs-add-name')) {
      ev.preventDefault();
      const btn = target.parentElement?.querySelector('.subs-add-btn') as HTMLElement | null;
      if (btn) void addProfile(btn);
    } else if (target.classList.contains('subs-name')) {
      ev.preventDefault();
      (target as HTMLInputElement).blur();
    }
  });

  // 設定パネルを開いたときに取り直す。spawn パネル側も起動時に 1 回読む。
  document.getElementById('settings-btn')?.addEventListener('click', () => {
    void loadSubscriptions(true).then(() => {
      renderList();
      void refreshLoginState();
      void loadCapabilities(true).then(() => {
        if (!document.getElementById('subs-list')?.contains(document.activeElement)) renderList();
      });
    });
  });

  // 初回描画が i18n 辞書のロードより先に走ると、ラベルが翻訳キーのまま出る。
  // 辞書が届いた時点で 1 回描き直す。
  document.addEventListener('i18n-ready', () => renderList(), { once: true });
  void loadSubscriptions(true).then(() => {
    renderList();
    void loadCapabilities().then(() => {
      if (!document.getElementById('subs-list')?.contains(document.activeElement)) renderList();
    });
  });
}
