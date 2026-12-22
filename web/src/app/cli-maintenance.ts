// cli-maintenance.ts — 導入状況一覧の「導入済み」行の共通部品（画面案 S-01〜S-03）。
// 初回画面（zero-session-empty-state.ts）と「設定 → AI CLI 連携」（provider-manager.ts）
// の両方から mountCliMaintenance(container, installed) で呼ばれる。
// plan_provider-cli-update_c4_list-ui.md。
//
// 「未導入」行（インストール手順リンク）は呼び出し側がそのまま持つ（子 plan C2:
// 「未導入の行の『インストール手順』リンクは今のまま残す」）。ここは provider 一覧
// そのものは受け取り、バージョン確認・更新可否・更新ジョブの API だけを自分で持つ。
import { t } from '../i18n.js';
import { confirmationLabels } from './confirmation-labels.js';
import {
  cliCompatibilityWarning,
  cliUpdateEligibleCount,
  cliUpdateFailureDetail,
  cliUpdateFailureOutput,
  cliUpdatePlanGroups,
  cliUpdateRowState,
  cliUpdateSummaryCounts,
  cliUpdateSummaryParts,
  cliUpdateToggleShown,
  cliVersionCellText,
  formatCliDateTime,
  type CliCompatibilityRecord,
  type CliInstallStatus,
  type CliUpdateEligibilityEntry,
  type CliUpdateExcludedEntry,
  type CliUpdateProviderStatus,
  type CliVersionResult,
  type I18nMessage,
} from './cli-availability.js';
import { loadProviderSummaries, setProviderUpdateEnabled } from './provider-store.js';
import { providerIconHtml, stateIconSvgHtml } from './session-list.js';
import { apiFetch, escapeHtml } from './util.js';

// fetchInstallLinkDefaults は provider id → 公式インストール手順 URL。元は
// zero-session-empty-state.ts だけが持っていたが、導入状況一覧の取得元をここへ一本化
// したのでこちらへ移した（取得できなくても一覧は出す方針なので、失敗時は空 map）。
export async function fetchInstallLinkDefaults(): Promise<Record<string, string>> {
  try {
    const res = await apiFetch('/api/install-link-defaults');
    if (!res.ok) return {};
    const body = await res.json();
    return body && typeof body === 'object' ? body : {};
  } catch (_) {
    return {};
  }
}

// missingCliRowsHtml は「未導入」行（zero-session-empty-state.ts の元の
// renderInstallStatusList から移した・見た目とキーは変えていない）。導入済みの行は
// mountCliMaintenance が別に描くので、ここは未導入の行だけを組み立てる。
export function missingCliRowsHtml(missing: CliInstallStatus[]): string {
  if (!missing.length) return '';
  const items = missing.map((status) => {
    const link = status.installUrl
      ? `<a class="zero-session-cli-install-link" href="${escapeHtml(status.installUrl)}" target="_blank" rel="noopener">${t('zero_session_install_link_label')}</a>`
      : `<span class="zero-session-cli-install-unavailable">${t('zero_session_install_link_unavailable')}</span>`;
    return (
      `<li class="zero-session-cli-item zero-session-cli-item-missing">` +
      providerIconHtml(status.id, 16) +
      `<span class="zero-session-cli-label">${escapeHtml(status.displayName)}</span>` +
      `<span class="zero-session-cli-status">${t('zero_session_install_status_missing')}</span>` +
      link +
      `</li>`
    );
  }).join('');
  return `<ul class="zero-session-cli-list zero-session-install-list">${items}</ul>`;
}

type CliVersionsResponse = { checked_at?: string; results: CliVersionResult[] };

async function fetchCliVersions(method: 'GET' | 'POST'): Promise<CliVersionsResponse | null> {
  try {
    const res = await apiFetch(
      '/api/cli-versions',
      method === 'POST'
        ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ providers: [] }) }
        : undefined,
    );
    if (!res.ok) return null;
    const body = await res.json();
    return body && Array.isArray(body.results) ? body : { results: [] };
  } catch (_) {
    return null;
  }
}

async function fetchCliUpdateEligibility(): Promise<CliUpdateEligibilityEntry[] | null> {
  try {
    const res = await apiFetch('/api/cli-update-eligibility');
    if (!res.ok) return null;
    const body = await res.json();
    return Array.isArray(body?.results) ? body.results : [];
  } catch (_) {
    return null;
  }
}

async function fetchCliCompatibility(): Promise<CliCompatibilityRecord[] | null> {
  try {
    const res = await apiFetch('/api/cli-compatibility');
    if (!res.ok) return null;
    const body = await res.json();
    return Array.isArray(body?.results) ? body.results : [];
  } catch (_) {
    return null;
  }
}

type CliUpdateCreateResponse = { job_id: string; accepted: string[]; excluded: CliUpdateExcludedEntry[] };

async function postCliUpdates(providers: string[], serial: boolean): Promise<CliUpdateCreateResponse | null> {
  try {
    const res = await apiFetch('/api/cli-updates', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ providers, serial }),
    });
    if (!res.ok) return null;
    const body = await res.json();
    return body && typeof body.job_id === 'string' ? body : null;
  } catch (_) {
    return null;
  }
}

type CliUpdateJobResponse = {
  job_id: string;
  started_at: string;
  serial: boolean;
  providers: CliUpdateProviderStatus[];
  excluded: CliUpdateExcludedEntry[];
};

async function fetchCliUpdateJob(jobId: string): Promise<CliUpdateJobResponse | null> {
  try {
    const res = await apiFetch(`/api/cli-updates/${encodeURIComponent(jobId)}`);
    if (!res.ok) return null;
    const body = await res.json();
    return body && Array.isArray(body.providers) ? body : null;
  } catch (_) {
    return null;
  }
}

async function fetchCliUpdateLog(jobId: string, providerId: string): Promise<{ content: string; truncated: boolean } | null> {
  try {
    const res = await apiFetch(`/api/cli-updates/${encodeURIComponent(jobId)}/${encodeURIComponent(providerId)}/log`);
    if (!res.ok) return null;
    const body = await res.json();
    return body && typeof body.content === 'string' ? body : null;
  } catch (_) {
    return null;
  }
}

const FAILING_STATES = new Set(['failed', 'file_in_use', 'login_required', 'unknown']);
const IN_FLIGHT_STATES = new Set(['queued', 'running']);

type RowRuntime = {
  version?: CliVersionResult;
  checking?: boolean;
  eligibility?: CliUpdateEligibilityEntry;
  compatibility?: CliCompatibilityRecord;
  jobStatus?: CliUpdateProviderStatus;
  jobId?: string;
};

export type CliMaintenanceHandle = {
  // refresh は provider 一覧が変わったとき（追加・削除・有効/無効切り替え）に
  // 呼び出し側が渡す最新の「導入済み」一覧で作り直す。バージョン確認・更新可否は
  // 内部で引き直す。
  refresh: (installed: CliInstallStatus[]) => Promise<void>;
  // reorder は同じ行を別の順で描き直すだけ（バージョン確認等は引き直さない）。
  reorder: (installed: CliInstallStatus[]) => void;
  destroy: () => void;
};

export type CliMaintenanceOptions = {
  // onReorder を渡すと行をドラッグで並べ替えられる（初回画面。並び順は「新しいセッション」の
  // provider 一覧と共有する）。受け取るのは並べ替え後の導入済み id の列。更新ジョブの実行中は
  // 並べ替えない（行が描き直され続けるため）。
  onReorder?: (ids: string[]) => void;
};

// mountCliMaintenance は container の中身を「導入済み」行の一覧にする。provider
// 一覧そのもの（未導入行を含む）は呼び出し側が持ち、installed（導入済みのものだけ）を
// 渡す。バージョン確認・更新可否・更新ジョブの取得と実行はここが持つ。
export function mountCliMaintenance(container: HTMLElement, installed: CliInstallStatus[], options: CliMaintenanceOptions = {}): CliMaintenanceHandle {
  const rows = new Map<string, RowRuntime>();
  let statuses: CliInstallStatus[] = installed;
  let checkedAt: string | undefined;
  let checkingAll = false;
  let justSettledSummary: { updated: number; latest: number; failed: number } | null = null;
  let activeJob: { id: string; serial: boolean; pending: Set<string>; total: number } | null = null;
  let pollTimer: ReturnType<typeof setInterval> | null = null;
  let destroyed = false;
  const togglePending = new Set<string>();

  function dow(): string[] {
    try {
      const parsed = JSON.parse(t('dow'));
      if (Array.isArray(parsed) && parsed.length === 7) return parsed;
    } catch (_) { /* fallthrough */ }
    return ['日', '月', '火', '水', '木', '金', '土'];
  }

  function tx(key: string, fallback: string, vars: Record<string, unknown> = {}): string {
    let value = t(key, vars);
    if (value === key) {
      value = fallback;
      Object.entries(vars).forEach(([name, replacement]) => {
        value = value.replaceAll(`{${name}}`, String(replacement));
      });
    }
    return value;
  }

  function txm(msg: I18nMessage): string {
    return tx(msg.key, msg.fallback, msg.vars || {});
  }

  function canReorder(): boolean {
    return !!options.onReorder && !activeJob && statuses.length > 1;
  }

  function rowDragClass(): string {
    return canReorder() ? ' is-reorderable' : '';
  }

  function rowDragAttrs(): string {
    if (!canReorder()) return '';
    return ` draggable="true" title="${escapeHtml(tx('cli_maintenance_reorder_hint', 'ドラッグで並べ替え（新しいセッションの一覧と同じ順番になります）'))}"`;
  }

  function displayNameFor(id: string): string {
    return statuses.find((s) => s.id === id)?.displayName || id;
  }

  // --- データ取得 ---------------------------------------------------------

  async function loadVersionsAndEligibility(): Promise<void> {
    if (destroyed) return;
    const [versions, eligibility, compatibility] = await Promise.all([
      fetchCliVersions('GET'),
      fetchCliUpdateEligibility(),
      fetchCliCompatibility(),
    ]);
    if (destroyed) return;
    if (versions) {
      checkedAt = versions.checked_at;
      for (const result of versions.results) {
        const r = rows.get(result.provider) || {};
        r.version = result;
        r.checking = false;
        rows.set(result.provider, r);
      }
    }
    if (eligibility) {
      for (const entry of eligibility) {
        const r = rows.get(entry.provider) || {};
        r.eligibility = entry;
        rows.set(entry.provider, r);
      }
    }
    if (compatibility) {
      for (const rec of compatibility) {
        const r = rows.get(rec.provider) || {};
        r.compatibility = rec;
        rows.set(rec.provider, r);
      }
    }
    render();
  }

  // refresh は provider 一覧そのものが変わったときに呼び出し側が使う（追加・削除・
  // 有効/無効切り替え後）。バージョン確認・更新可否は毎回引き直す。
  async function refresh(nextInstalled: CliInstallStatus[]): Promise<void> {
    statuses = nextInstalled;
    await loadVersionsAndEligibility();
  }

  // reorder は並び順だけが変わったとき（別の画面で並べ替えた等）に使う。取得はし直さない。
  function reorder(nextInstalled: CliInstallStatus[]): void {
    statuses = nextInstalled;
    render();
  }

  // --- 描画 ----------------------------------------------------------------

  function progressVars(): { done: number; total: number } {
    if (!activeJob) return { done: 0, total: 0 };
    return { done: activeJob.total - activeJob.pending.size, total: activeJob.total };
  }

  function updateButtonHtml(status: CliInstallStatus, state: ReturnType<typeof cliUpdateRowState>): string {
    if (state.kind === 'ready') {
      return `<button type="button" class="ui-button ui-button--secondary ui-button--regular cli-maint-btn" data-action="update-one" data-provider="${escapeHtml(status.id)}">${escapeHtml(tx('cli_maintenance_update_btn', '更新'))}</button>`;
    }
    if (state.kind === 'running') {
      return `<span class="cli-maint-btn is-disabled" aria-disabled="true">${escapeHtml(tx('cli_maintenance_update_btn_running', '更新（実行中）'))}</span>`;
    }
    const note = txm(state.note);
    const pill = state.reason === 'running_sessions' && typeof state.note.vars?.count === 'number'
      ? `<span class="cli-maint-pill">${escapeHtml(tx('cli_maintenance_running_pill', '実行中 {count}', { count: state.note.vars.count }))}</span>`
      : '';
    return `<span class="cli-maint-note-inline" title="${escapeHtml(note)}">${escapeHtml(note)}</span>${pill}`;
  }

  // 更新の対象にするかのスイッチ。更新コマンドが無い・未インストール・試験モード・あなただけが
  // 起動する AI は、スイッチで変えられないので出さない（cliUpdateToggleShown）。OFF かどうかは
  // 更新できない理由（update_disabled / login_may_be_required）から読む。
  function updateToggleHtml(status: CliInstallStatus, entry: CliUpdateEligibilityEntry | undefined): string {
    if (!entry) return '';
    const reason = entry.reason || '';
    if (!cliUpdateToggleShown(reason)) return '';
    const on = reason !== 'update_disabled' && reason !== 'login_may_be_required';
    const label = tx('cli_maintenance_update_toggle', '更新の対象');
    const pending = togglePending.has(status.id);
    return `<label class="cli-maint-toggle" title="${escapeHtml(tx('cli_maintenance_update_toggle_hint', 'ON にすると「全部更新」と「更新」ボタンの対象になります'))}">` +
      `<input type="checkbox" data-action="toggle-update" data-provider="${escapeHtml(status.id)}"${on ? ' checked' : ''}${pending ? ' disabled' : ''}>` +
      `<span>${escapeHtml(label)}</span></label>`;
  }

  function installedRowHtml(status: CliInstallStatus): string {
    const r = rows.get(status.id) || {};
    const name = escapeHtml(status.displayName);
    const icon = providerIconHtml(status.id, 18);
    if (r.jobStatus) return jobRowHtml(status, r);
    const cell = cliVersionCellText(r.version || null, !!r.checking, dow());
    const versionText = cell.kind === 'ok' ? (cell.versionText || '') : (cell.primary ? txm(cell.primary) : '');
    const detailText = cell.detail ? txm(cell.detail) : '';
    const detailHtml = detailText ? `<span class="cli-maint-version-sub" title="${escapeHtml(detailText)}">${escapeHtml(detailText)}</span>` : '';
    const btnState = cliUpdateRowState(r.eligibility || null, false);
    const compatWarn = cliCompatibilityWarning(r.compatibility, status.displayName);
    const compatRow = compatWarn
      ? `<div class="cli-maint-failure-row" data-provider="${escapeHtml(status.id)}">${escapeHtml(txm(compatWarn))}</div>`
      : '';
    return `<div class="cli-maint-row${rowDragClass()}" data-provider="${escapeHtml(status.id)}"${rowDragAttrs()}>
      <span class="cli-maint-chk" aria-hidden="true">✓</span>
      ${icon}
      <span class="cli-maint-name">${name}</span>
      <span class="cli-maint-version-cell"><span class="cli-maint-version cli-maint-version-${cell.kind}">${escapeHtml(versionText)}</span>${detailHtml}</span>
      <span class="cli-maint-status">${escapeHtml(tx('zero_session_install_status_installed', 'インストール済み'))}</span>
      <span class="cli-maint-actions">${updateToggleHtml(status, r.eligibility)}${updateButtonHtml(status, btnState)}</span>
    </div>${compatRow}`;
  }

  function stateTagClass(state: string): string {
    switch (state) {
      case 'updated': return 'is-ok';
      case 'running':
      case 'queued': return 'is-accent';
      case 'unknown': return 'is-warn';
      case 'latest': return '';
      default: return 'is-bad';
    }
  }

  const STATE_FALLBACK: Record<string, string> = {
    queued: '待機中', running: '更新中', updated: '更新しました', latest: 'もともと最新',
    unknown: '判定不可', failed: '失敗', file_in_use: '失敗', login_required: '失敗',
  };

  function jobRowHtml(status: CliInstallStatus, r: RowRuntime): string {
    const st = r.jobStatus!;
    const inFlight = IN_FLIGHT_STATES.has(st.state);
    const versionText = (!inFlight && st.version_before && st.version_after && st.version_before !== st.version_after)
      ? `${st.version_before} → ${st.version_after}`
      : (st.version_after || st.version_before || (inFlight ? tx('cli_maintenance_version_checking', '確認中…') : ''));
    const logBtn = (st.log_available && r.jobId)
      ? `<button type="button" class="ui-button ui-button--secondary ui-button--regular cli-maint-btn" data-action="show-log" data-provider="${escapeHtml(status.id)}" data-job="${escapeHtml(r.jobId)}">${escapeHtml(tx('cli_maintenance_log_btn', 'ログ'))}</button>`
      : '';
    const failureDetail = cliUpdateFailureDetail(st, status.displayName);
    const failureOutput = cliUpdateFailureOutput(st, status.displayName);
    const detailRow = failureDetail
      ? `<div class="cli-maint-failure-row" data-provider="${escapeHtml(status.id)}">${escapeHtml(txm(failureDetail))}${failureOutput ? `<div class="cli-maint-failure-output">${escapeHtml(txm(failureOutput))}</div>` : ''}</div>`
      : '';
    return `<div class="cli-maint-row${rowDragClass()}" data-provider="${escapeHtml(status.id)}"${rowDragAttrs()}>
      <span class="cli-maint-chk${inFlight ? ' cli-maint-updating' : ''}" aria-hidden="true">${inFlight ? stateIconSvgHtml('ring') : '✓'}</span>
      ${providerIconHtml(status.id, 18)}
      <span class="cli-maint-name">${escapeHtml(status.displayName)}</span>
      <span class="cli-maint-version-cell"><span class="cli-maint-version">${escapeHtml(versionText)}</span></span>
      <span class="cli-maint-status"><span class="cli-maint-tag ${stateTagClass(st.state)}">${escapeHtml(tx(`cli_maintenance_state_${st.state}`, STATE_FALLBACK[st.state] || st.state))}</span></span>
      <span class="cli-maint-actions">${logBtn}</span>
    </div>${detailRow}`;
  }

  function currentFailingProviderIds(): string[] {
    const ids: string[] = [];
    for (const s of statuses) {
      const r = rows.get(s.id);
      if (r?.jobStatus && FAILING_STATES.has(r.jobStatus.state)) ids.push(s.id);
    }
    return ids;
  }

  function render(): void {
    const eligibleList = statuses
      .map((s) => rows.get(s.id)?.eligibility)
      .filter((e): e is CliUpdateEligibilityEntry => !!e);
    const allCount = cliUpdateEligibleCount(eligibleList);
    const busy = !!activeJob || checkingAll;

    const checkedAtLabel = checkedAt
      ? tx('cli_maintenance_checked_at', '最終確認: {when}', { when: formatCliDateTime(checkedAt, dow()) })
      : tx('cli_maintenance_checked_at_none', 'まだ確認していません');

    const toolbarHtml = activeJob
      ? `<span class="cli-maint-btn is-disabled" aria-disabled="true">${escapeHtml(tx('cli_maintenance_running_progress', '更新中… {done} / {total} 完了', progressVars()))}</span>`
      : `<button type="button" class="ui-button ui-button--secondary ui-button--regular cli-maint-btn" data-action="check-all"${busy ? ' disabled' : ''}>${escapeHtml(tx('cli_maintenance_check_versions_btn', 'バージョン確認'))}</button>` +
        `<button type="button" class="ui-button ui-button--primary ui-button--regular cli-maint-btn is-primary" data-action="update-all"${(busy || allCount === 0) ? ' disabled' : ''}>${escapeHtml(tx('cli_maintenance_update_all_btn', '全部更新（{count} 件）', { count: allCount }))}</button>`;

    let summaryHtml = '';
    if (!activeJob && justSettledSummary) {
      const parts = cliUpdateSummaryParts(justSettledSummary);
      const separator = tx('cli_maintenance_summary_separator', '／');
      const line = tx('cli_maintenance_summary_done', '更新が終わりました — {parts}', { parts: parts.map((p) => txm(p)).join(separator) });
      const retryBtn = justSettledSummary.failed > 0
        ? `<button type="button" class="ui-button ui-button--primary ui-button--regular cli-maint-btn is-primary" data-action="retry-failed">${escapeHtml(tx('cli_maintenance_retry_failed_btn', '失敗した分を 1 本ずつやり直す'))}</button>`
        : '';
      summaryHtml = `<div class="cli-maint-summary">${parts.length ? `<span>${escapeHtml(line)}</span>` : ''}${retryBtn}</div>`;
    }

    const rowsHtml = statuses.map((s) => installedRowHtml(s)).join('');

    container.innerHTML = `
      <p class="cli-maint-heading">${escapeHtml(tx('zero_session_install_status_heading', 'このPCでの導入状況'))}</p>
      <div class="cli-maint-toolbar">${toolbarHtml}</div>
      <p class="cli-maint-note">${escapeHtml(checkedAtLabel)}${statuses.length ? ` ・ ${escapeHtml(tx('cli_maintenance_hidden_button_note', '更新ボタンが出ない AI は、「更新の対象」が OFF です。各行のスイッチで切り替えられます'))}` : ''}</p>
      ${summaryHtml}
      <div class="cli-maint-list">${rowsHtml}</div>
    `;
  }

  // --- 操作 ------------------------------------------------------------------

  async function checkAll(): Promise<void> {
    if (activeJob || checkingAll) return;
    checkingAll = true;
    justSettledSummary = null;
    for (const s of statuses) {
      const r = rows.get(s.id) || {};
      r.checking = true;
      r.jobStatus = undefined;
      r.jobId = undefined;
      rows.set(s.id, r);
    }
    render();
    const result = await fetchCliVersions('POST');
    checkingAll = false;
    if (result) {
      checkedAt = result.checked_at;
      for (const s of statuses) {
        const r = rows.get(s.id);
        if (r) r.checking = false;
      }
      for (const item of result.results) {
        const r = rows.get(item.provider) || {};
        r.version = item;
        r.checking = false;
        rows.set(item.provider, r);
      }
      const compat = await fetchCliCompatibility();
      if (compat && !destroyed) {
        for (const rec of compat) {
          const r = rows.get(rec.provider) || {};
          r.compatibility = rec;
          rows.set(rec.provider, r);
        }
      }
    } else {
      for (const s of statuses) {
        const r = rows.get(s.id);
        if (r) r.checking = false;
      }
    }
    render();
  }

  function showConfirmDialog(mode: 'all' | 'one', entries: CliUpdateEligibilityEntry[]): void {
    const labels = confirmationLabels('update');
    const groups = cliUpdatePlanGroups(entries);
    const dialog = document.createElement('dialog');
    // aac-wheel-overlay: 全画面オーバーレイの wheel 除外クラス。無いと document レベルの
    // wheel ハンドラが背後のターミナルへホイールを転送する（scripts/check-wheel-overlays.mjs）。
    dialog.className = 'ui-modal ui-modal--md cli-maint-confirm-dialog aac-wheel-overlay';
    const soleProvider = groups.toUpdate[0]?.provider || entries[0]?.provider || '';
    const title = mode === 'all'
      ? tx('cli_maintenance_confirm_title_all', '{count} 件の AI を更新します', { count: groups.toUpdate.length })
      : tx('cli_maintenance_confirm_title_one', '{name} を更新します', { name: displayNameFor(soleProvider) });
    const toUpdateHtml = groups.toUpdate.length
      ? groups.toUpdate.map((item) => `<div class="cli-maint-confirm-item">${escapeHtml(displayNameFor(item.provider))} — <code>${escapeHtml(item.argv.join(' '))}</code></div>`).join('')
      : `<div class="cli-maint-confirm-item cli-maint-confirm-empty">${escapeHtml(tx('cli_maintenance_confirm_none_to_update', '更新できる AI がありません'))}</div>`;
    const excludedHtml = groups.excluded
      .map((item) => `<div class="cli-maint-confirm-item">${escapeHtml(displayNameFor(item.provider))} — ${escapeHtml(txm(item.note))}</div>`)
      .join('');
    const noteText = mode === 'all'
      ? tx('cli_maintenance_confirm_note', '同時に実行します。1 本が失敗しても残りは続けます。更新中はこれらの AI で新しいセッションを起動できません。出力は ~/.many-ai-cli/logs/cli-updates/ に残ります。')
      : tx('cli_maintenance_confirm_note_one', '更新中はこの AI で新しいセッションを起動できません。出力は ~/.many-ai-cli/logs/cli-updates/ に残ります。');
    dialog.innerHTML = `<div class="ui-modal__header cli-maint-confirm-header">
        <h2 class="ui-modal__title cli-maint-confirm-title">${escapeHtml(title)}</h2>
        <button type="button" class="ui-button ui-button--quiet ui-button--compact cli-maint-btn" data-action="cancel" aria-label="${escapeHtml(tx('settings_close', 'Close'))}">${escapeHtml(tx('settings_close', 'Close'))}</button>
      </div>
      <div class="ui-modal__body cli-maint-confirm-body">
        <p class="cli-maint-confirm-question">${escapeHtml(labels.question)}</p>
        <div class="cli-maint-confirm-group"><strong>${escapeHtml(tx('cli_maintenance_confirm_to_update', '更新する'))}</strong>${toUpdateHtml}</div>
        ${excludedHtml ? `<div class="cli-maint-confirm-group"><strong>${escapeHtml(tx('cli_maintenance_confirm_to_skip', '今回は更新しない'))}</strong>${excludedHtml}</div>` : ''}
        <p class="cli-maint-confirm-note">${escapeHtml(noteText)}</p>
      </div>
      <div class="ui-modal__actions cli-maint-confirm-actions">
        <button type="button" class="ui-button ui-button--secondary ui-button--regular cli-maint-btn" data-action="cancel">${escapeHtml(labels.decline)}</button>
        <button type="button" class="ui-button ui-button--primary ui-button--regular cli-maint-btn is-primary" data-action="run"${groups.toUpdate.length === 0 ? ' disabled' : ''}>${escapeHtml(labels.accept)}</button>
      </div>`;
    const close = (): void => {
      try { dialog.close(); } catch (_) { /* already closed */ }
      dialog.remove();
    };
    dialog.addEventListener('click', (e) => {
      const target = (e.target as HTMLElement)?.closest('[data-action]') as HTMLElement | null;
      if (!target) return;
      const action = target.dataset.action;
      if (action === 'cancel') close();
      else if (action === 'run') {
        close();
        void runUpdate(entries);
      }
    });
    dialog.addEventListener('close', () => dialog.remove(), { once: true });
    document.body.appendChild(dialog);
    dialog.showModal();
  }

  async function openConfirm(mode: 'all' | 'one', providerId?: string): Promise<void> {
    const fresh = await fetchCliUpdateEligibility();
    if (fresh) {
      for (const entry of fresh) {
        const r = rows.get(entry.provider) || {};
        r.eligibility = entry;
        rows.set(entry.provider, r);
      }
      render();
    }
    const entries = mode === 'all'
      ? statuses.map((s) => rows.get(s.id)?.eligibility).filter((e): e is CliUpdateEligibilityEntry => !!e)
      : (() => {
          const entry = providerId ? rows.get(providerId)?.eligibility : undefined;
          return entry ? [entry] : [];
        })();
    showConfirmDialog(mode, entries);
  }

  // runUpdate は実行の直前にもう一度 eligibility を引き直す（画面案 S-02「開いている間に
  // セッションが始まった」: 実行直前に対象を数え直し、外れた AI は今回は更新しないへ移す）。
  async function runUpdate(plannedEntries: CliUpdateEligibilityEntry[]): Promise<void> {
    const plannedIds = new Set(plannedEntries.map((e) => e.provider));
    const fresh = await fetchCliUpdateEligibility();
    const relevant = fresh ? fresh.filter((e) => plannedIds.has(e.provider)) : plannedEntries;
    if (fresh) {
      for (const entry of fresh) {
        const r = rows.get(entry.provider) || {};
        r.eligibility = entry;
        rows.set(entry.provider, r);
      }
    }
    const ids = relevant.filter((e) => e.eligible).map((e) => e.provider);
    if (ids.length === 0) {
      render();
      return;
    }
    const result = await postCliUpdates(ids, false);
    if (!result) {
      render();
      return;
    }
    startJob(result.job_id, false, result.accepted, result.excluded);
  }

  function startJob(jobId: string, serial: boolean, acceptedIds: string[], excluded: CliUpdateExcludedEntry[]): void {
    justSettledSummary = null;
    activeJob = { id: jobId, serial, pending: new Set(acceptedIds), total: acceptedIds.length };
    for (const id of acceptedIds) {
      const r = rows.get(id) || {};
      r.jobStatus = { provider: id, state: 'queued' };
      r.jobId = jobId;
      rows.set(id, r);
    }
    for (const ex of excluded) {
      const r = rows.get(ex.provider) || {};
      r.eligibility = { provider: ex.provider, eligible: false, reason: ex.reason, running_sessions: ex.running_sessions };
      rows.set(ex.provider, r);
    }
    render();
    if (pollTimer) clearInterval(pollTimer);
    pollTimer = setInterval(() => { void pollJob(); }, 1000);
    void pollJob();
  }

  async function pollJob(): Promise<void> {
    if (!activeJob || destroyed) return;
    const jobId = activeJob.id;
    const job = await fetchCliUpdateJob(jobId);
    if (!activeJob || activeJob.id !== jobId || destroyed) return;
    if (!job) return;
    let allDone = true;
    for (const status of job.providers) {
      const r = rows.get(status.provider) || {};
      r.jobStatus = status;
      r.jobId = jobId;
      rows.set(status.provider, r);
      if (IN_FLIGHT_STATES.has(status.state)) {
        allDone = false;
      } else {
        activeJob.pending.delete(status.provider);
      }
    }
    if (allDone) {
      if (pollTimer) { clearInterval(pollTimer); pollTimer = null; }
      const finished = job.providers;
      activeJob = null;
      await settleJob(finished);
      return;
    }
    render();
  }

  // settleJob は「更新が終わったら、既存の導入状況（loadProviderSummaries）も読み直す」
  // （親 plan 決まったこと表）の実装本体。バージョン確認・更新可否はここで引き直す。結果
  // タグ（r.jobStatus / r.jobId）は loadVersionsAndEligibility が触らないフィールドなので、
  // 直後に描き直しても消えない — 「終わりました」の行を出したまま最新の状態に更新できる。
  // provider 一覧そのもの（導入状況）は、更新で入れ替わることがあり得る想定を満たすため
  // 読み直すだけ読み直し、結果表示に割り込ませない（await せず投げっぱなし）。
  async function settleJob(finalStatuses: CliUpdateProviderStatus[]): Promise<void> {
    justSettledSummary = cliUpdateSummaryCounts(finalStatuses);
    void loadProviderSummaries({ includeDisabled: true });
    await loadVersionsAndEligibility();
  }

  async function toggleUpdate(providerId: string, enabled: boolean): Promise<void> {
    if (!providerId || togglePending.has(providerId)) return;
    togglePending.add(providerId);
    render();
    const result = await setProviderUpdateEnabled(providerId, enabled);
    togglePending.delete(providerId);
    if (destroyed) return;
    if (result.ok === false) {
      // 保存できなかったときはスイッチを元に戻す（描き直せば eligibility の通りに戻る）。
      render();
      return;
    }
    // 定義が変わったので、更新できるかを引き直す。一覧そのものも読み直す。
    void loadProviderSummaries({ includeDisabled: true });
    await loadVersionsAndEligibility();
  }

  async function retryFailed(): Promise<void> {
    const ids = currentFailingProviderIds();
    if (!ids.length) return;
    const result = await postCliUpdates(ids, true);
    if (!result) return;
    startJob(result.job_id, true, result.accepted, result.excluded);
  }

  async function showLog(jobId: string, providerId: string): Promise<void> {
    if (!jobId || !providerId) return;
    const dialog = document.createElement('dialog');
    dialog.className = 'ui-modal ui-modal--md cli-maint-log-dialog aac-wheel-overlay';
    const name = displayNameFor(providerId);
    dialog.innerHTML = `<div class="ui-modal__header cli-maint-confirm-header">
        <h2 class="ui-modal__title cli-maint-confirm-title">${escapeHtml(tx('cli_maintenance_log_title', '{name} の更新ログ', { name }))}</h2>
        <button type="button" class="ui-button ui-button--quiet ui-button--compact cli-maint-btn" data-action="close">${escapeHtml(tx('cli_maintenance_log_close', '閉じる'))}</button>
      </div>
      <div class="cli-maint-log-body"><pre class="cli-maint-log-pre"></pre></div>`;
    const pre = dialog.querySelector('.cli-maint-log-pre') as HTMLElement | null;
    if (pre) pre.textContent = tx('cli_maintenance_version_checking', '確認中…');
    const close = (): void => {
      try { dialog.close(); } catch (_) { /* already closed */ }
      dialog.remove();
    };
    dialog.addEventListener('click', (e) => {
      if ((e.target as HTMLElement)?.closest('[data-action="close"]')) close();
    });
    dialog.addEventListener('close', () => dialog.remove(), { once: true });
    document.body.appendChild(dialog);
    dialog.showModal();
    const log = await fetchCliUpdateLog(jobId, providerId);
    if (!pre) return;
    if (!log) {
      pre.textContent = tx('cli_maintenance_log_unavailable', 'ログがありません');
      return;
    }
    pre.textContent = log.truncated
      ? `${log.content}\n\n[${tx('cli_maintenance_log_truncated', 'ログが大きいため一部だけ表示しています。')}]`
      : log.content;
  }

  container.addEventListener('change', (e) => {
    const input = (e.target as HTMLElement)?.closest('input[data-action="toggle-update"]') as HTMLInputElement | null;
    if (!input) return;
    void toggleUpdate(input.dataset.provider || '', input.checked);
  });

  container.addEventListener('click', (e) => {
    const target = (e.target as HTMLElement)?.closest('[data-action]') as HTMLElement | null;
    if (!target) return;
    const action = target.dataset.action;
    if (action === 'check-all') void checkAll();
    else if (action === 'update-all') void openConfirm('all');
    else if (action === 'update-one') void openConfirm('one', target.dataset.provider || '');
    else if (action === 'show-log') void showLog(target.dataset.job || '', target.dataset.provider || '');
    else if (action === 'retry-failed') void retryFailed();
  });

  // 並べ替え（options.onReorder があるときだけ行が draggable になる）。書き方は spawn-panel.ts の
  // provider 一覧のドラッグに揃えた: 縦並びなので行の上下半分で挿入位置を決める。
  let dragSrc: HTMLElement | null = null;

  function reorderRows(): HTMLElement[] {
    return Array.from(container.querySelectorAll<HTMLElement>('.cli-maint-row.is-reorderable'));
  }

  function clearDropMarks(): void {
    reorderRows().forEach((row) => row.classList.remove('drop-before', 'drop-after'));
  }

  container.addEventListener('dragstart', (e: DragEvent) => {
    const row = (e.target as Element | null)?.closest<HTMLElement>('.cli-maint-row.is-reorderable');
    if (!row || !canReorder()) return;
    dragSrc = row;
    row.classList.add('dragging');
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = 'move';
      // Firefox はデータを載せないと dragstart 自体が成立しない。
      try { e.dataTransfer.setData('text/plain', row.dataset.provider || ''); } catch (_) { /* noop */ }
    }
  });

  container.addEventListener('dragend', () => {
    dragSrc?.classList.remove('dragging');
    dragSrc = null;
    clearDropMarks();
  });

  container.addEventListener('dragover', (e: DragEvent) => {
    if (!dragSrc) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
    const row = (e.target as Element | null)?.closest<HTMLElement>('.cli-maint-row.is-reorderable');
    clearDropMarks();
    if (!row || row === dragSrc) return;
    const rect = row.getBoundingClientRect();
    row.classList.add(e.clientY >= rect.top + rect.height / 2 ? 'drop-after' : 'drop-before');
  });

  container.addEventListener('drop', (e: DragEvent) => {
    if (!dragSrc) return;
    e.preventDefault();
    const source = dragSrc;
    const row = (e.target as Element | null)?.closest<HTMLElement>('.cli-maint-row.is-reorderable');
    clearDropMarks();
    const ids = reorderRows().map((r) => r.dataset.provider || '').filter((id) => id && id !== source.dataset.provider);
    if (row && row !== source) {
      const rect = row.getBoundingClientRect();
      const after = e.clientY >= rect.top + rect.height / 2;
      const at = ids.indexOf(row.dataset.provider || '');
      ids.splice(after ? at + 1 : at, 0, source.dataset.provider || '');
    } else if (!row) {
      ids.push(source.dataset.provider || '');
    } else {
      return;
    }
    const byId = new Map(statuses.map((s) => [s.id, s]));
    statuses = ids.map((id) => byId.get(id)).filter((s): s is CliInstallStatus => !!s);
    render();
    options.onReorder?.(statuses.map((s) => s.id));
  });

  render();
  void loadVersionsAndEligibility();

  return {
    refresh,
    reorder,
    destroy: () => {
      destroyed = true;
      if (pollTimer) { clearInterval(pollTimer); pollTimer = null; }
    },
  };
}
