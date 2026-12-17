// 子セッション起動の承認ダイアログ。
// 元は ws-client.ts に直書きされていた showSpawnConfirmation を、
// plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md C3/C4 で
// 独立モジュールへ切り出した。session-list.ts の activateSession からも参照できる
// 必要があるため（ws-client.ts は session-list.ts を import しており、その逆向きの
// import は既存の循環 import と同じ形なので許容する）。
//
// 保留の純粋なストア（DOM に触れない部分）は spawn-confirm-store.ts に分離している
// （そちらのファイル冒頭コメントに理由がある）。このファイルは DOM 組み立てと
// イベント配線だけを持つ。
//
// 見た目の正本は web/src/styles/spawn-confirm.css。
import { t } from '../i18n.js';
import { confirmationLabels } from './confirmation-labels.js';
import { apiFetch, escapeHtml, token } from './util.js';
import { hasInvisible, visibleHtml } from './visible-text.js';
import {
  fillModelDatalist,
  getCachedSpawnModelGroups,
  isModelCompatibleWithProvider,
  loadSpawnModelGroups,
} from './spawn-model-groups.js';
import { activeSessionId, sessions } from './state.js';
import { providerIconHtml } from './session-list.js';
import { loadProviderSummaries } from './provider-store.js';
import { loadSubscriptions, selectableProfiles } from './subscriptions.js';
import { orchestrationCliOptions, ORCHESTRATION_ROLE_DEFS } from './orchestration-roles.js';
import {
  clearAllSpawnConfirmationsForHubRestart,
  closeSpawnConfirmation,
  isDialogControllerOpen,
  noteSpawnConfirmationRequested,
  pendingSpawnConfirmationCount,
  registerDialogController,
  selectOldestPendingConfirmationFor,
  spawnConfirmDecisionFromHttp,
  unregisterDialogController,
  effortLevelsFor,
  isExecutionModeAvailable,
  isPermissionPresetAvailable,
  EXECUTION_MODE_SCHEMA,
  PERMISSION_PRESET_SCHEMA,
  INTERNAL_BOUNDED_PERMISSION_MODE,
  approvalForSelection,
  headlessUnsupportedForSelection,
  folderTrustOffered,
  folderTrustDecision,
  subscriptionDecision,
  billingDecision,
  billingFieldShown,
  billingProfilesFor,
  billingRefusalDetail,
  refreshSpawnConfirmationDisclosure,
  BILLING_API_KEY,
  isRegisteredChildProvider,
  permissionModesFor,
  registeredChildProviderChoices,
  type RegisteredChildProviderChoice,
  type ChildApproval,
  type ChildRunsIn,
  relayConfirmationUnreadable,
  type SpawnConfirmationRecord,
} from './spawn-confirm-store.js';

export { clearAllSpawnConfirmationsForHubRestart, closeSpawnConfirmation, noteSpawnConfirmationRequested, pendingSpawnConfirmationCount };

// 子に選べる、利用者が登録した AI（組み込みの 7 種以外）。ダイアログを開くたびに
// Hub の登録から読み直す。読めるまでは前回の値で、選択中の AI は id のまま出す。
let registeredChildProviders: RegisteredChildProviderChoice[] = [];

function registeredProviderLabel(id: string): string {
  return registeredChildProviders.find((choice) => choice.value === id)?.label || id;
}

const SPAWN_CONFIRM_PROMPT_LIMIT = 4000;
// 経過時間表示の更新間隔。秒単位で動かしても読む側には分単位でしか見えないので、
// タイマーの発火回数を抑えるためこの粒度にしている。
const SPAWN_CONFIRM_ELAPSED_TICK_MS = 30_000;
// 決定が付いた（approved/refused/superseded/parent_gone）後、ダイアログを
// 自動で閉じるまでの表示時間。ユーザーが結果を読める程度の長さにする。
// spawn_failed だけはここを使わず、ユーザーの操作でしか閉じない。
const SPAWN_CONFIRM_AUTO_CLOSE_MS = 1600;

function spawnConfirmRoleLabel(role: string): string {
  const raw = String(role || '').trim();
  if (!raw) return t('spawn_confirm_role_unset');
  const def = ORCHESTRATION_ROLE_DEFS.find((d) => d.key === raw);
  return def ? `${t(def.labelKey)}（${raw}）` : raw;
}

// その親がアクティブになった（session-list.ts の activateSession から呼ばれる）
// タイミングで、保留のうち最も古い 1 件だけを開く。決定して閉じたら、残りがあれば
// 続けて次を開く（showSpawnConfirmationDialog 内の cleanup() から再帰的に呼ばれる）。
export function openNextSpawnConfirmationFor(parentId: number): void {
  if (!parentId) return;
  const next = selectOldestPendingConfirmationFor(parentId);
  if (next) showSpawnConfirmationDialog(next);
}

function formatElapsed(requestedAtMs: number): string {
  if (!requestedAtMs) return t('spawn_confirm_elapsed_just_now');
  const minutes = Math.floor(Math.max(0, Date.now() - requestedAtMs) / 60000);
  if (minutes <= 0) return t('spawn_confirm_elapsed_just_now');
  return t('spawn_confirm_elapsed_minutes', { minutes });
}

function repoNameFromParent(parent: any): string {
  const projectId = String(parent?.project_id || parent?.cwd || '').trim();
  if (!projectId) return '';
  const parts = projectId.split(/[\\/]+/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : projectId;
}

// 作業ディレクトリ表示。record.cwd が指定されていればそれを、空なら親セッションの
// 実 cwd を解決して出す（「親と同じ」とだけ言われても実体が分からない、という
// 元の不満への対応）。親も見つからない最終フォールバックだけ旧来の汎用文言に戻す。
function cwdDisplayHtml(record: SpawnConfirmationRecord, parent: any): string {
  const explicit = String(record.cwd || '').trim();
  if (explicit) return visibleHtml(explicit);
  const parentCwd = String(parent?.cwd || '').trim();
  if (parentCwd) {
    return `${visibleHtml(parentCwd)} <span class="spawn-confirm-inherit-note">(${escapeHtml(t('spawn_confirm_cwd_inherited_note'))})</span>`;
  }
  return escapeHtml(t('spawn_confirm_cwd_inherit'));
}

// 承認したら子がどこで動くか（F3-5）。新しい worktree を作るなら、どのリポジトリのものかを出す。
// Hub は作る前に判断しているので、Git が作れなければフォルダのまま動く（看板に書かれる）。
function runsInHtml(runsIn: ChildRunsIn): string {
  if (runsIn.kind === 'worktree') {
    return escapeHtml(t('spawn_confirm_runs_in_worktree')) + ` <code class="spawn-confirm-path">${visibleHtml(runsIn.repository)}</code>`;
  }
  const key = runsIn.reason === 'same_tree' ? 'spawn_confirm_runs_in_same_tree'
    : runsIn.reason === 'disabled' ? 'spawn_confirm_runs_in_disabled'
    : 'spawn_confirm_runs_in_not_git';
  return escapeHtml(t(key));
}

// 起動要求の共通 3 項目の select。
//
// effort は provider ごとに写像がある場合だけ欄を出す（候補が無い select を
// 見せない）。実行モードと権限段はスキーマ全体を出し、この build で選べない値は
// disabled にする: 欄ごと消すより「まだ選べない」と分かる方がよい。受理の判断は
// 常に Hub 側（internal/config/effort.go）が行い、ここは表示だけを決める。
function effortFieldHidden(provider: string): boolean {
  return effortLevelsFor(provider).length === 0;
}

function choiceOptionsHtml(
  values: readonly string[],
  selected: string,
  isAvailable: (v: string) => boolean,
  label: (v: string) => string = (v) => v,
): string {
  const unset = `<option value=""${selected ? '' : ' selected'}>${escapeHtml(t('spawn_confirm_option_unset'))}</option>`;
  const opts = values.map((value) => {
    const disabled = isAvailable(value) ? '' : ' disabled';
    const sel = value === selected ? ' selected' : '';
    return `<option value="${escapeHtml(value)}"${sel}${disabled}>${escapeHtml(label(value))}</option>`;
  });
  return [unset, ...opts].join('');
}

// 段の名前は訳す。value は raw のまま（Hub が受け取るのは attended / bounded / full）。
// 「full」とだけ書かれていても何が起きるかは伝わらないので、選ぶ側には
// 「全許可」と読ませ、実効フラグは下の権限欄で見せる。
export function permissionPresetLabel(preset: string): string {
  switch (preset) {
    case 'attended':
      return t('spawn_confirm_tier_attended');
    case 'bounded':
      return t('spawn_confirm_tier_bounded');
    case 'full':
      return t('spawn_confirm_tier_full');
    default:
      return preset;
  }
}

// 契約の欄。有効な profile が 2 件以上ある CLI のときだけ出す（派生ダイアログ・
// 新規起動画面と同じ規則。1 件以下なら選ぶ意味が無く、既定のログインで起動する）。
// 先頭の「既定」は値を持たず、承認時に何も送らない＝契約を指定しない起動と同じ。
function subscriptionOptionsHtml(provider: string, selected: string): string {
  const profiles = selectableProfiles(provider);
  const keep = profiles.some((p) => p.id === selected) ? selected : '';
  const option = (value: string, label: string) =>
    `<option value="${escapeHtml(value)}"${value === keep ? ' selected' : ''}>${escapeHtml(label)}</option>`;
  return [
    option('', t('spawn_subscription_default')),
    ...profiles.map((p) => option(p.id, p.name ? `${p.name} (${p.id})` : p.id)),
  ].join('');
}

function subscriptionFieldHidden(provider: string): boolean {
  return selectableProfiles(provider).length < 2;
}

function effortOptionsHtml(provider: string, selected: string): string {
  return choiceOptionsHtml(effortLevelsFor(provider), selected, () => true);
}

function executionModeOptionsHtml(selected: string): string {
  return choiceOptionsHtml(EXECUTION_MODE_SCHEMA, selected, isExecutionModeAvailable);
}

function permissionPresetOptionsHtml(selected: string): string {
  return choiceOptionsHtml(PERMISSION_PRESET_SCHEMA, selected, isPermissionPresetAvailable, permissionPresetLabel);
}

// 承認する人に「この子に何を渡すのか」を見せる欄。これが無いと、role / provider /
// model / cwd / 指示文しか出ないまま codex の子が --sandbox danger-full-access で
// 起動する（docs/local/bugfix_spawn-confirm-permission-disclosure_2026-09-08.md）。
// 値は Hub が権限の段の表を通して作ったものをそのまま出す。ここで provider から
// 権限を組み立て直すと、Hub 側の既定を変えたときに表示だけ古くなる。
// export しているのは派生ダイアログ（derive-dialog.ts）が同じ開示を出すため。
// DOM を組まず文字列を返すだけなので、呼ぶ側は innerHTML へ差すだけでよい。
// 開示を 2 通り書くと片方だけ古くなるので、増やさずここを共有する。
export function approvalDisplayHtml(approval: ChildApproval | undefined, headlessUnsupported = false): string {
  const flags: string[] = [];
  if (approval?.sandbox) flags.push(`--sandbox ${approval.sandbox}`);
  if (approval?.askForApproval) flags.push(`--ask-for-approval ${approval.askForApproval}`);
  // 内部マーカーはフラグ名として出さない（実在しない起動コマンドになる）。
  // その段が何をするかは段の名前と許可 tool の一覧の側で伝わる。
  if (approval?.permissionMode && approval.permissionMode !== INTERNAL_BOUNDED_PERMISSION_MODE) {
    flags.push(`--permission-mode ${approval.permissionMode}`);
  }
  const tools = approval?.allowedTools ?? [];
  const parts: string[] = [];
  if (approval?.tier) {
    parts.push(`<span class="spawn-confirm-approval-tier">${escapeHtml(permissionPresetLabel(approval.tier))}</span>`);
  }
  if (flags.length) {
    parts.push(`<code class="spawn-confirm-approval-flags">${visibleHtml(flags.join(' '))}</code>`);
  }
  if (tools.length) {
    parts.push(
      `<span class="spawn-confirm-approval-tools">${escapeHtml(t('spawn_confirm_approval_allowed_tools'))}: <code class="spawn-confirm-approval-flags">${visibleHtml(tools.join(' '))}</code></span>`,
    );
  }
  if (!flags.length && !tools.length) {
    parts.push(`<span class="spawn-confirm-approval-none">${escapeHtml(t('spawn_confirm_approval_none'))}</span>`);
  }
  if (approval?.riskConfirmed) {
    parts.push(`<span class="spawn-confirm-approval-risk">${escapeHtml(t('spawn_confirm_approval_risk'))}</span>`);
  }
  // 段 2 を選んだのに、その CLI には範囲を限る設定が無くて全許可へ落ちた場合。
  // 黙って落とさないのが親 plan の不変条件 5。
  if (approval?.fallbackFrom) {
    parts.push(`<span class="spawn-confirm-approval-fallback">${escapeHtml(t('spawn_confirm_tier_fallback'))}</span>`);
  }
  if (headlessUnsupported) {
    parts.push(headlessUnsupportedNoticeHtml());
  }
  return parts.join(' ');
}

// headless を選んだが、この CLI には非対話モードの定義が無い、の 1 行。Hub は起動を
// 400 で断る（黙って対話へ倒さない・親 plan D2）ので、押してから知るのではなく、
// 権限と同じ欄で先に言う（子 plan 内部 C6）。
//
// 単体で export しているのは、権限の表をまだ受け取っていない（古い Hub）ときでも
// この 1 行だけは出せるから。そこで approvalDisplayHtml を呼ぶと「何も足さない」と
// 併記され、知らないことを断定してしまう。
export function headlessUnsupportedNoticeHtml(): string {
  return `<span class="spawn-confirm-approval-fallback">${escapeHtml(t('spawn_confirm_headless_unsupported'))}</span>`;
}

// 「このフォルダを信頼済みとして登録する」の文言に入れる CLI 名。provider の select と
// 同じ表示名を使う（名前を 2 か所に書かない）。
function folderTrustCliName(provider: string): string {
  const option = orchestrationCliOptions().find((o) => o.value === provider);
  return option?.label || provider;
}

function folderTrustTextHtml(provider: string): string {
  const cli = folderTrustCliName(provider);
  return `<span>${escapeHtml(t('spawn_confirm_grant_folder_trust', { cli }))}</span>
          <span class="spawn-confirm-trust-note">${escapeHtml(t('spawn_confirm_grant_folder_trust_note', { cli }))}</span>`;
}

function outcomeMessage(reason: string, m: any): string {
  switch (reason) {
    case 'approved':
      return t('spawn_confirm_result_approved', { id: Number(m?.spawn_child_session_id || 0) });
    case 'refused':
      return t('spawn_confirm_result_refused');
    case 'superseded':
      return t('spawn_confirm_result_superseded');
    case 'parent_gone':
      return t('spawn_confirm_result_parent_gone');
    case 'timed_out':
      return t('spawn_confirm_result_timed_out');
    case 'spawn_failed':
      return t('spawn_confirm_result_spawn_failed', { detail: String(m?.text || '') });
    default:
      return t('spawn_confirm_result_refused');
  }
}

function showSpawnConfirmationDialog(record: SpawnConfirmationRecord): void {
  if (!record.id) return;
  if (isDialogControllerOpen(record.id)) return;
  if (document.querySelector(`[data-spawn-confirmation-id="${CSS.escape(record.id)}"]`)) return;

  const parent = sessions.get(record.parentId) as any;
  const parentGone = !parent;

  const dialog = document.createElement('dialog');
  // aac-wheel-overlay: これが無いと document レベルの wheel ハンドラが背後の
  // ターミナルへホイールを転送し、指示文をスクロールできなくなる
  // （scripts/check-wheel-overlays.mjs が付け忘れを止める）。
  dialog.className = 'ui-modal ui-modal--md spawn-confirm-dialog aac-wheel-overlay';
  dialog.dataset.spawnConfirmationId = record.id;

  const prompt = record.initialPrompt.trim();
  const shownPrompt = prompt.slice(0, SPAWN_CONFIRM_PROMPT_LIMIT);
  const truncated = prompt.length > shownPrompt.length;
  const provider = record.provider;
  const providerOptions = orchestrationCliOptions().filter((o) => o.value);
  const knownProvider = providerOptions.some((o) => o.value === provider);
  const optionHtml = (value: string, label: string) =>
    `<option value="${escapeHtml(value)}"${value === provider ? ' selected' : ''}>${visibleHtml(label)}</option>`;
  const providerOptionsHtml = (): string => {
    const registered = [...registeredChildProviders];
    if (provider && !knownProvider && !registered.some((choice) => choice.value === provider)) {
      registered.unshift({ value: provider, label: provider });
    }
    return [
      ...providerOptions.map((o) => optionHtml(o.value, o.label || t(o.labelKey || ''))),
      ...registered.map((choice) => optionHtml(choice.value, choice.label)),
    ].join('');
  };
  const optionsHtml = providerOptionsHtml();

  const repoLabel = repoNameFromParent(parent) || '—';
  const branchStr = String(parent?.branch || '').trim();
  const parentTitle = String(parent?.label || parent?.display_name || '').trim();

  const relayRoles = record.relayRoles ?? [];
  const isRelay = record.role === 'relay';
  // 役の一覧か指紋を読めないリレーの確認は、通常の確認として描かず、拒否だけを許す。
  const relayBroken = relayConfirmationUnreadable(record);
  // リレーの確認は役の一覧だけを見せる。子 1 つ分の欄（CLI・権限・指示文）は出さない。
  const relayRolesHtml = (): string => `<div class="spawn-confirm-relay">
      <p class="spawn-confirm-relay-intro">${escapeHtml(t('spawn_confirm_relay_intro'))}</p>
      <table class="spawn-confirm-relay-roles"><thead><tr>
        <th>${escapeHtml(t('spawn_role_table_role'))}</th>
        <th>${escapeHtml(t('spawn_role_table_cli'))}</th>
        <th>${escapeHtml(t('spawn_confirm_permission_preset'))}</th>
        <th>${escapeHtml(t('spawn_confirm_cwd'))}</th>
      </tr></thead><tbody>${relayRoles.map((r) => `<tr${r.dangerous ? ' class="spawn-confirm-relay-danger"' : ''}>
        <td>${visibleHtml(spawnConfirmRoleLabel(r.role))}</td>
        <td>${visibleHtml(r.provider)}</td>
        <td>${visibleHtml(r.tier)}${r.dangerous ? ` <strong class="spawn-confirm-relay-danger-mark">${escapeHtml(t('spawn_confirm_relay_danger'))}</strong>` : ''}</td>
        <td class="spawn-confirm-path">${visibleHtml(r.folder)}${r.runsIn ? `<div class="spawn-confirm-relay-runs-in">${visibleHtml(r.runsIn)}</div>` : ''}${r.ownArgs ? `<div class="spawn-confirm-relay-own-args">${escapeHtml(t('spawn_confirm_relay_own_args'))}</div>` : ''}</td>
      </tr>`).join('')}</tbody></table>
    </div>`;

  dialog.innerHTML = `<form class="spawn-confirm-form">
  <div class="ui-modal__header spawn-confirm-header">
    <h2 class="ui-modal__title spawn-confirm-title">${escapeHtml(t(isRelay ? 'spawn_confirm_relay_title' : 'spawn_confirm_title'))}</h2>
    ${record.parentId ? `<span class="spawn-confirm-parent">${escapeHtml(t('spawn_confirm_parent', { id: record.parentId }))}${parentTitle ? ' · ' + visibleHtml(parentTitle) : ''}</span>` : ''}
  </div>
  <div class="ui-modal__body spawn-confirm-body">
    <dl class="spawn-confirm-meta">
      <dt>${escapeHtml(t('spawn_confirm_repo'))}</dt>
      <dd>${visibleHtml(repoLabel)}</dd>
      ${branchStr ? `<dt>${escapeHtml(t('spawn_confirm_branch'))}</dt><dd>${visibleHtml(branchStr)}</dd>` : ''}
      <dt>${escapeHtml(t('spawn_role_table_role'))}</dt>
      <dd>${visibleHtml(spawnConfirmRoleLabel(record.role))}</dd>
      <dt>${escapeHtml(t('spawn_confirm_cwd'))}</dt>
      <dd class="spawn-confirm-path">${cwdDisplayHtml(record, parent)}</dd>
      ${!isRelay && record.runsIn ? `<dt>${escapeHtml(t('spawn_confirm_runs_in'))}</dt><dd class="spawn-confirm-runs-in" data-spawn-confirm-runs-in>${runsInHtml(record.runsIn)}</dd>` : ''}
      <dt data-spawn-confirm-approval-row>${escapeHtml(t('spawn_confirm_approval'))}</dt>
      <dd class="spawn-confirm-approval" data-spawn-confirm-approval data-spawn-confirm-approval-row>${approvalDisplayHtml(approvalForSelection(record.approval, provider, record.permissionPreset))}</dd>
      <dt>${escapeHtml(t('spawn_confirm_elapsed_label'))}</dt>
      <dd data-spawn-confirm-elapsed>${escapeHtml(formatElapsed(record.requestedAtMs))}</dd>
    </dl>
    ${parentGone ? `<p class="spawn-confirm-parent-gone">${escapeHtml(t('spawn_confirm_parent_gone'))}</p>` : ''}
    ${relayBroken ? `<p class="spawn-confirm-status is-error">${escapeHtml(t('spawn_confirm_relay_unreadable'))}</p>` : (relayRoles.length ? relayRolesHtml() : '')}
    <div class="spawn-confirm-fields"${isRelay ? ' hidden' : ''}>
      <label class="spawn-confirm-field">
        <span class="spawn-confirm-field-label">${escapeHtml(t('spawn_role_table_cli'))}</span>
        <span class="spawn-confirm-provider-row">
          <span class="spawn-confirm-provider-icon" data-spawn-confirm-icon>${providerIconHtml(provider)}</span>
          <select name="provider" class="ui-input spawn-select">${optionsHtml}</select>
        </span>
      </label>
      <label class="spawn-confirm-field" data-spawn-confirm-subscription-field${subscriptionFieldHidden(provider) ? ' hidden' : ''}>
        <span class="spawn-confirm-field-label">${escapeHtml(t('spawn_role_table_subscription'))}</span>
        <select name="subscription" class="ui-input spawn-select" data-spawn-confirm-subscription>${subscriptionOptionsHtml(provider, '')}</select>
      </label>
      <label class="spawn-confirm-field" data-spawn-confirm-model-field>
        <span class="spawn-confirm-field-label">${escapeHtml(t('spawn_role_table_model'))}</span>
        <input name="model" class="ui-input spawn-input" list="spawn-confirm-model-datalist-${escapeHtml(record.id)}" value="${escapeHtml(record.model)}" placeholder="${escapeHtml(t('spawn_confirm_model_placeholder'))}" spellcheck="false" autocomplete="off">
        <datalist id="spawn-confirm-model-datalist-${escapeHtml(record.id)}"></datalist>
        ${hasInvisible(record.model) ? `<small class="spawn-confirm-invisible-note">${escapeHtml(t('spawn_confirm_invisible_value'))} <code>${visibleHtml(record.model)}</code></small>` : ''}
      </label>
      <label class="spawn-confirm-field" data-spawn-confirm-effort-field${effortFieldHidden(provider) ? ' hidden' : ''}>
        <span class="spawn-confirm-field-label">${escapeHtml(t('spawn_confirm_effort'))}</span>
        <select name="effort" class="ui-input spawn-select" data-spawn-confirm-effort>${effortOptionsHtml(provider, record.effort)}</select>
      </label>
      <label class="spawn-confirm-field">
        <span class="spawn-confirm-field-label">${escapeHtml(t('spawn_confirm_execution_mode'))}</span>
        <select name="execution_mode" class="ui-input spawn-select">${executionModeOptionsHtml(record.executionMode)}</select>
      </label>
      <label class="spawn-confirm-field" data-spawn-confirm-permission-field>
        <span class="spawn-confirm-field-label">${escapeHtml(t('spawn_confirm_permission_preset'))}</span>
        <select name="permission_preset" class="ui-input spawn-select">${permissionPresetOptionsHtml(record.permissionPreset)}</select>
      </label>
      <label class="spawn-confirm-field" data-spawn-confirm-regmode-field hidden>
        <span class="spawn-confirm-field-label">${escapeHtml(t('spawn_confirm_permission_preset'))}</span>
        <select name="permission_mode" class="ui-input spawn-select"></select>
      </label>
      <label class="spawn-confirm-field" data-spawn-confirm-billing-field${billingFieldShown(record.billing, provider) ? '' : ' hidden'}>
        <span class="spawn-confirm-field-label">${escapeHtml(t('headless_billing_label'))}</span>
        <select name="billing_mode" class="ui-input spawn-select">
          <option value="plan-login"${record.billing.mode !== BILLING_API_KEY ? ' selected' : ''}>${escapeHtml(t('headless_billing_plan'))}</option>
          <option value="api-key"${record.billing.mode === BILLING_API_KEY ? ' selected' : ''}>${escapeHtml(t('headless_billing_api'))}</option>
        </select>
      </label>
      <label class="spawn-confirm-field" data-billing-api hidden>
        <span class="spawn-confirm-field-label">${escapeHtml(t('headless_billing_profile_label'))}</span>
        <select name="billing_profile" class="ui-input spawn-select"></select>
      </label>
      <label class="spawn-confirm-field" data-billing-api hidden>
        <span class="spawn-confirm-field-label">${escapeHtml(t('headless_billing_budget_label'))}</span>
        <input name="max_budget_usd" class="ui-input spawn-input" type="number" min="0.01" step="0.01" inputmode="decimal" autocomplete="off" value="${record.billing.maxBudgetUsd ?? ''}">
        <small class="spawn-confirm-billing-note" data-billing-budget-max hidden></small>
      </label>
      <p class="spawn-confirm-billing-note" data-billing-api hidden>${escapeHtml(t('headless_billing_api_notice'))}${record.billing.unavailable ? ' ' + escapeHtml(t('headless_billing_unavailable')) : ''}</p>
      <label class="spawn-confirm-remember" data-spawn-confirm-remember>
        <input type="checkbox" name="remember_permission"${record.rememberPermission ? ' checked' : ''}>
        <span>${escapeHtml(t('spawn_confirm_remember_permission'))}</span>
      </label>
      <label class="spawn-confirm-remember spawn-confirm-trust" data-spawn-confirm-trust${folderTrustOffered(record, provider) ? '' : ' hidden'}>
        <input type="checkbox" name="grant_folder_trust" checked>
        <span class="spawn-confirm-trust-text" data-spawn-confirm-trust-text>${folderTrustTextHtml(provider)}</span>
      </label>
    </div>
    <div class="spawn-confirm-prompt-block"${isRelay ? ' hidden' : ''}>
      <div class="spawn-confirm-prompt-head">
        <span>${escapeHtml(t('spawn_confirm_prompt'))}</span>
        ${truncated ? `<span class="spawn-confirm-prompt-note">${escapeHtml(t('spawn_confirm_prompt_truncated', { shown: shownPrompt.length, total: prompt.length }))}</span>` : ''}
      </div>
      <pre class="spawn-confirm-prompt${prompt ? '' : ' is-empty'}">${prompt ? visibleHtml(shownPrompt) : escapeHtml(t('spawn_confirm_prompt_empty'))}</pre>
    </div>
  </div>
  <p class="spawn-confirm-status" data-spawn-confirm-status hidden></p>
  <div class="ui-modal__actions spawn-confirm-actions" data-spawn-confirm-actions>
    <button type="button" class="ui-button ui-button--secondary ui-button--regular spawn-confirm-btn" data-action="refuse">${escapeHtml(confirmationLabels('launch').decline)}</button>
    <button type="button" class="ui-button ui-button--primary ui-button--regular spawn-confirm-btn is-primary" data-action="approve"${parentGone || relayBroken ? ' disabled' : ''}>${escapeHtml(confirmationLabels('launch').accept)}</button>
  </div>
</form>`;

  const providerSelect = dialog.querySelector('[name=provider]') as HTMLSelectElement | null;
  const modelInput = dialog.querySelector('[name=model]') as HTMLInputElement | null;
  const modelDatalist = dialog.querySelector('datalist') as HTMLDataListElement | null;
  const providerIcon = dialog.querySelector('[data-spawn-confirm-icon]');
  const statusEl = dialog.querySelector('[data-spawn-confirm-status]') as HTMLElement | null;
  const actionsEl = dialog.querySelector('[data-spawn-confirm-actions]') as HTMLElement | null;

  const approvalEl = dialog.querySelector('[data-spawn-confirm-approval]');
  const effortField = dialog.querySelector('[data-spawn-confirm-effort-field]') as HTMLElement | null;
  const effortSelect = dialog.querySelector('[data-spawn-confirm-effort]') as HTMLSelectElement | null;
  const presetSelect = dialog.querySelector('[name=permission_preset]') as HTMLSelectElement | null;
  const executionSelect = dialog.querySelector('[name=execution_mode]') as HTMLSelectElement | null;
  const rememberInput = dialog.querySelector('[name=remember_permission]') as HTMLInputElement | null;
  const trustField = dialog.querySelector('[data-spawn-confirm-trust]') as HTMLElement | null;
  const trustText = dialog.querySelector('[data-spawn-confirm-trust-text]') as HTMLElement | null;
  const trustInput = dialog.querySelector('[name=grant_folder_trust]') as HTMLInputElement | null;
  const subscriptionField = dialog.querySelector('[data-spawn-confirm-subscription-field]') as HTMLElement | null;
  const subscriptionSelect = dialog.querySelector('[data-spawn-confirm-subscription]') as HTMLSelectElement | null;
  const billingField = dialog.querySelector('[data-spawn-confirm-billing-field]') as HTMLElement | null;
  const billingSelect = dialog.querySelector('[name=billing_mode]') as HTMLSelectElement | null;
  const billingProfileSelect = dialog.querySelector('[name=billing_profile]') as HTMLSelectElement | null;
  const billingBudget = dialog.querySelector('[name=max_budget_usd]') as HTMLInputElement | null;
  const billingBudgetMax = dialog.querySelector('[data-billing-budget-max]') as HTMLElement | null;

  // 選んでいる取り出し方に本人が書いた上限。予算の欄の max と、欄の下の一言に出す。
  function selectedProfileMax(): number | undefined {
    const provider = providerSelect?.value || record.provider;
    const id = billingProfileSelect?.value || '';
    return billingProfilesFor(record.billing, provider).find((p) => p.id === id)?.maxBudgetUsd;
  }
  function refreshBudgetLimit(): void {
    const max = selectedProfileMax();
    if (billingBudget) {
      if (max === undefined) billingBudget.removeAttribute('max');
      else billingBudget.max = String(max);
    }
    if (billingBudgetMax) {
      billingBudgetMax.hidden = max === undefined;
      billingBudgetMax.textContent = max === undefined ? '' : t('headless_billing_budget_max', { max: String(max) });
    }
  }

  // 払い方の欄（Issue #14）。選んでいる CLI に取り出し方の設定があるか、AI がキー課金を
  // 求めたときだけ出す。キー課金を選んだときだけ、取り出し方・予算・注意を出す。
  function refreshBilling(): void {
    const provider = providerSelect?.value || record.provider;
    const shown = billingFieldShown(record.billing, provider);
    if (billingField) billingField.hidden = !shown;
    const api = shown && billingSelect?.value === BILLING_API_KEY;
    dialog.querySelectorAll<HTMLElement>('[data-billing-api]').forEach((el) => { el.hidden = !api; });
    if (billingProfileSelect) {
      const keep = billingProfileSelect.value || record.billing.profile;
      const profiles = billingProfilesFor(record.billing, provider);
      billingProfileSelect.innerHTML = [
        `<option value="">${escapeHtml(t('headless_billing_profile_choose'))}</option>`,
        ...profiles.map((p) => `<option value="${escapeHtml(p.id)}">${escapeHtml(p.displayName)}</option>`),
      ].join('');
      billingProfileSelect.value = profiles.some((p) => p.id === keep) ? keep : '';
    }
    refreshBudgetLimit();
  }
  billingSelect?.addEventListener('change', refreshBilling);
  billingProfileSelect?.addEventListener('change', refreshBudgetLimit);
  refreshBilling();

  // CLI を差し替えたら、その CLI の契約一覧に引き直す。別 CLI の契約は残さない
  // （残すと Hub が「その CLI の契約ではない」として承認を断る）。
  function refreshSubscriptionChoices(): void {
    if (!subscriptionSelect) return;
    const provider = providerSelect?.value || record.provider;
    subscriptionSelect.innerHTML = subscriptionOptionsHtml(provider, subscriptionSelect.value);
    if (subscriptionField) subscriptionField.hidden = subscriptionFieldHidden(provider);
  }
  async function loadSubscriptionChoices(): Promise<void> {
    try {
      await loadSubscriptions();
    } catch (_) {
      // 読めなければ欄は出ないまま。今までどおり既定のログインで承認できる。
    }
    if (!dialog.isConnected || state !== 'open') return;
    refreshSubscriptionChoices();
  }

  // 信頼の登録は、選んでいる provider が Hub の一覧にあるときだけ出す。provider を
  // 差し替えたら、出すかどうかと文言の CLI 名を引き直す。チェックの状態は保つ。
  function refreshFolderTrust(): void {
    const provider = providerSelect?.value || record.provider;
    if (trustField) trustField.hidden = !folderTrustOffered(record, provider);
    if (trustText) trustText.innerHTML = folderTrustTextHtml(provider);
  }

  // 権限欄は provider と段の 2 つで決まる。どちらを差し替えても同じ 1 本を通して
  // 引き直す（片方だけ追従する経路を作らない）。値は起動時に受け取った表から引くので
  // Hub への往復は無い。実行モードも同じ 1 本に乗せる: headless を選んだ provider に
  // 定義が無ければ、承認しても Hub が 400 で断るので、その 1 行をここへ出す。
  function refreshApprovalDisplay(): void {
    if (!approvalEl) return;
    const provider = providerSelect?.value || record.provider;
    const tier = presetSelect ? presetSelect.value : record.permissionPreset;
    const mode = executionSelect ? executionSelect.value : record.executionMode;
    approvalEl.innerHTML = approvalDisplayHtml(
      approvalForSelection(record.approval, provider, tier),
      headlessUnsupportedForSelection(provider, mode),
    );
  }

  // 登録した AI（組み込みでない）を選んでいる間は、権限の欄・モデルの欄・「次回もこの段」
  // を出さない。Hub はその AI に組み込みの権限・モデルの引数を渡さないので、見せると
  // 効かない設定を選ばせることになる（新しいセッションの画面と同じ扱い）。
  function registeredSelected(): boolean {
    return isRegisteredChildProvider(providerSelect?.value || record.provider);
  }
  function refreshRegisteredFields(): void {
    const hide = registeredSelected();
    for (const selector of [
      '[data-spawn-confirm-model-field]',
      '[data-spawn-confirm-permission-field]',
      '[data-spawn-confirm-remember]',
      '[data-spawn-confirm-approval-row]',
    ]) {
      dialog.querySelectorAll<HTMLElement>(selector).forEach((el) => { el.hidden = hide; });
    }
    refreshRegisteredPermissionModes();
  }
  // 登録した AI は、定義が起動引数へ写像している承認モードだけを選べる。写像が無ければ欄ごと出さない。
  // 先頭の「default」は「権限フラグを付けない」明示の選択肢で、AI が要求したモードを
  // 下げる道を残す。初期値は要求のモード（写像があれば）にして、AI の要求を見せる。
  function refreshRegisteredPermissionModes(): void {
    const field = dialog.querySelector('[data-spawn-confirm-regmode-field]') as HTMLElement | null;
    const select = field?.querySelector('select') as HTMLSelectElement | null;
    if (!field || !select) return;
    const provider = providerSelect?.value || record.provider;
    const modes = registeredSelected() ? permissionModesFor(provider) : [];
    const labels: Record<string, string> = {
      plan: t('spawn_permission_plan'),
      acceptEdits: t('spawn_permission_accept_edits'),
      auto: t('spawn_permission_auto'),
      bypassPermissions: t('spawn_permission_bypass'),
    };
    const choices = ['default', ...modes];
    const keep = choices.includes(select.value) ? select.value
      : modes.includes(record.permissionMode) ? record.permissionMode
      : 'default';
    select.innerHTML = [`<option value="default">${escapeHtml(t('spawn_permission_default'))}</option>`,
      ...modes.map((m) => `<option value="${escapeHtml(m)}">${escapeHtml(labels[m] || m)}</option>`)].join('');
    select.value = keep;
    field.hidden = modes.length === 0;
  }
  // Hub の登録から、子に選べる登録済みの AI を読み直して選択肢へ反映する。
  // 選んでいる値は動かさない。
  async function refreshRegisteredProviders(): Promise<void> {
    const response = await loadProviderSummaries();
    if (!response || !providerSelect) return;
    registeredChildProviders = registeredChildProviderChoices(response.providers);
    const selected = providerSelect.value;
    providerSelect.innerHTML = providerOptionsHtml();
    providerSelect.value = selected;
    if (providerIcon) providerIcon.innerHTML = providerIconHtml(providerSelect.value);
    refreshRegisteredFields();
  }

  async function refreshModelChoices(): Promise<void> {
    const provider = providerSelect?.value || record.provider;
    try {
      await loadSpawnModelGroups(token);
    } catch (_) {
      // 候補が空でも手入力で承認できる。
    }
    const groups = getCachedSpawnModelGroups();
    fillModelDatalist(modelDatalist, groups, provider);
    if (modelInput && !isModelCompatibleWithProvider(groups, provider, modelInput.value)) {
      modelInput.value = '';
    }
  }

  if (providerSelect) {
    providerSelect.addEventListener('change', () => {
      if (providerIcon) providerIcon.innerHTML = providerIconHtml(providerSelect.value);
      // provider を差し替えたら渡る権限も変わる。アイコンだけ追従して権限欄が
      // 前の provider のまま残ると、承認する人が見ている情報が実物と食い違う。
      refreshApprovalDisplay();
      refreshFolderTrust();
      refreshRegisteredFields();
      refreshSubscriptionChoices();
      refreshBilling();
      // effort の候補も provider ごとに違う。写像が無い provider を選んだら欄を隠し、
      // 前の provider の値を送ってしまわないよう選択も空へ戻す（Hub はその値を
      // 400 で弾くので、残ったままだと承認できなくなる）。
      if (effortSelect) {
        const levels = effortLevelsFor(providerSelect.value);
        effortSelect.innerHTML = effortOptionsHtml(providerSelect.value, levels.includes(effortSelect.value) ? effortSelect.value : '');
        if (effortField) effortField.hidden = levels.length === 0;
      }
      void refreshModelChoices();
    });
  }
  if (presetSelect) {
    presetSelect.addEventListener('change', refreshApprovalDisplay);
  }
  if (executionSelect) {
    executionSelect.addEventListener('change', refreshApprovalDisplay);
  }

  // 'open': まだ何も決めていない（Escape で閉じてよい・拒否は送らない）。
  // 'deciding': approve/refuse を押して POST 送信済み。結果（spawn_confirmation_closed か
  //             POST 自体のエラー応答）を待っている。この間は Escape を無効化する。
  // 'terminal': 結果が出た。approved/refused/superseded/parent_gone は自動で閉じる。
  //             spawn_failed / expired / decided_elsewhere / submit_failed はユーザーが
  //             閉じるまで残す。
  let state: 'open' | 'deciding' | 'terminal' = 'open';
  let closing = false;
  // Set after HTTP 200 if spawn_confirmation_closed never arrives, so Escape
  // and Close can dismiss the overlay without a second POST.
  let dismissibleWhileDeciding = false;
  let elapsedTimer: ReturnType<typeof setInterval> | null = setInterval(() => {
    const el = dialog.querySelector('[data-spawn-confirm-elapsed]');
    if (el) el.textContent = formatElapsed(record.requestedAtMs);
  }, SPAWN_CONFIRM_ELAPSED_TICK_MS);
  let autoCloseTimer: ReturnType<typeof setTimeout> | null = null;
  let closedFallbackTimer: ReturnType<typeof setTimeout> | null = null;

  function stopTimers(): void {
    if (elapsedTimer) { clearInterval(elapsedTimer); elapsedTimer = null; }
    if (autoCloseTimer) { clearTimeout(autoCloseTimer); autoCloseTimer = null; }
    if (closedFallbackTimer) { clearTimeout(closedFallbackTimer); closedFallbackTimer = null; }
  }

  // 決定済み（state !== 'open'）のときだけ「次の保留があれば続けて開く」。
  // 素の Escape（state === 'open' のまま閉じた）は何も決まっていないので連鎖させない
  // — 保留は Hub 側に残っており、もう一度この親を選べば同じ確認がまた開く。
  function cleanup(): void {
    if (closing) return;
    closing = true;
    stopTimers();
    unregisterDialogController(record.id);
    const shouldChain = state !== 'open';
    try { dialog.close(); } catch (_) {}
    dialog.remove();
    if (shouldChain && activeSessionId === record.parentId) {
      openNextSpawnConfirmationFor(record.parentId);
    }
  }

  function showStatus(text: string): void {
    if (!statusEl) return;
    statusEl.textContent = text;
    statusEl.hidden = false;
  }

  function setActionsToProcessing(): void {
    if (!actionsEl) return;
    actionsEl.innerHTML = `<span class="spawn-confirm-processing">${escapeHtml(t('spawn_confirm_processing'))}</span>`;
  }

  function setActionsToClose(): void {
    if (!actionsEl) return;
    actionsEl.innerHTML = `<button type="button" class="ui-button ui-button--primary ui-button--compact spawn-confirm-btn is-primary" data-action="close">${escapeHtml(t('spawn_confirm_close'))}</button>`;
  }

  function scheduleAutoClose(): void {
    if (autoCloseTimer) { clearTimeout(autoCloseTimer); autoCloseTimer = null; }
    autoCloseTimer = setTimeout(cleanup, SPAWN_CONFIRM_AUTO_CLOSE_MS);
  }

  function armClosedFallback(fallbackMs: number): void {
    if (closedFallbackTimer) { clearTimeout(closedFallbackTimer); closedFallbackTimer = null; }
    closedFallbackTimer = setTimeout(() => {
      closedFallbackTimer = null;
      if (state !== 'deciding') return;
      dismissibleWhileDeciding = true;
      showStatus(t('spawn_confirm_result_accepted'));
      setActionsToClose();
    }, fallbackMs);
  }

  async function decide(approved: boolean): Promise<void> {
    if (state !== 'open') return;
    const providerVal = providerSelect?.value || '';
    const registered = registeredSelected();
    const rawModel = registered ? '' : (modelInput?.value || '').trim();
    const groups = getCachedSpawnModelGroups();
    if (approved && rawModel && !isModelCompatibleWithProvider(groups, providerVal, rawModel)) {
      if (modelInput) modelInput.value = '';
      showStatus(t('spawn_model_provider_mismatch'));
      return;
    }
    // 払い方はこの 1 回の決定にだけ載せる（役割や次回の既定へ覚えない）。
    const billing = billingDecision({
      shown: !!billingField && !billingField.hidden,
      approved,
      mode: billingSelect?.value || '',
      executionMode: (dialog.querySelector('[name=execution_mode]') as HTMLSelectElement | null)?.value || '',
      profile: billingProfileSelect?.value || '',
      budgetText: billingBudget?.value || '',
      revision: record.billing.revision,
      profileMaxUsd: selectedProfileMax(),
    });
    if (billing && 'error' in billing) {
      showStatus(t(billing.error));
      return;
    }
    state = 'deciding';
    if (providerSelect) providerSelect.disabled = true;
    if (modelInput) modelInput.disabled = true;
    if (billingBudget) billingBudget.disabled = true;
    for (const name of ['effort', 'execution_mode', 'permission_preset', 'permission_mode', 'subscription', 'billing_mode', 'billing_profile']) {
      const el = dialog.querySelector(`[name=${name}]`) as HTMLSelectElement | null;
      if (el) el.disabled = true;
    }
    if (rememberInput) rememberInput.disabled = true;
    if (trustInput) trustInput.disabled = true;
    setActionsToProcessing();
    showStatus(t('spawn_confirm_processing'));
    const modelVal = rawModel;
    // 3 項目は select が見せている実効値をそのまま送る。Hub は送られた値をそのまま
    // 使うので、欄を触らなければ要求どおり、「指定なし」を選べば空になる。effort 欄が
    // 隠れている provider（写像なし）では空を送り、要求時の effort を引きずらない。
    const selectValue = (name: string): string => {
      const el = dialog.querySelector(`[name=${name}]`) as HTMLSelectElement | null;
      return el?.value || '';
    };
    const effortVal = effortField?.hidden ? '' : selectValue('effort');
    const executionModeVal = selectValue('execution_mode');
    const permissionPresetVal = registered ? '' : selectValue('permission_preset');
    // 「次回もこの段」は承認したときだけ送る。拒否は何も起きなかったのと同じなので、
    // 記憶を消す（false を送る）指示にしない — 欄ごと送らなければ Hub は記憶を触らない。
    const payload: Record<string, unknown> = {
      confirmation_id: record.id,
      approved,
      provider: providerVal,
      model: modelVal,
      effort: effortVal,
      execution_mode: executionModeVal,
      permission_preset: permissionPresetVal,
    };
    if (approved && registered) {
      const modeEl = dialog.querySelector('[name=permission_mode]') as HTMLSelectElement | null;
      const modeField = dialog.querySelector('[data-spawn-confirm-regmode-field]') as HTMLElement | null;
      // 欄が出ているときは見えている値を必ず送る（default も含む）。Hub は「人が選んだ
      // 値」として要求のモードを上書きし、default は権限フラグ無しで起こす。
      if (modeEl && modeField && !modeField.hidden) payload.permission_mode = modeEl.value || 'default';
    }
    if (approved && isRelay) payload.relay_plan_ack = record.relayPlanAck || '';
    if (approved && !registered) payload.remember_permission = !!rememberInput?.checked;
    // 契約は欄を出しているときは見えている値を必ず送る。「既定」は空文字で、Hub は
    // 既定のログインを選んだ決定として AI の要求を取り消す（見えない要求が残らない）。
    const subscriptionId = subscriptionDecision(!!subscriptionField && !subscriptionField.hidden, subscriptionSelect?.value || '', approved);
    if (subscriptionId !== undefined) payload.subscription_profile_id = subscriptionId;
    // 信頼の登録は、チェックボックスを出しているときに承認した場合だけ送る。
    const grantFolderTrust = folderTrustDecision(!!trustField && !trustField.hidden, !!trustInput?.checked, approved);
    if (grantFolderTrust !== undefined) payload.grant_folder_trust = grantFolderTrust;
    if (billing && 'fields' in billing) Object.assign(payload, billing.fields);
    try {
      const res = await apiFetch(`/api/sessions/${record.parentId}/spawn-confirm`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      if (state !== 'deciding') return; // 既に broadcast 経由で terminal 済み。
      if (res.status === 409 || res.status === 400 || res.status === 403) {
        const body = await res.clone().json().catch(() => ({}));
        if (state !== 'deciding') return;
        // 取り出し方の設定が変わった: まだ何も起動していない。今の内容で開き直してもらう。
        if (body?.error === 'billing_profile_changed') {
          state = 'terminal';
          const refreshed = refreshSpawnConfirmationDisclosure(record.id, record.parentId, body.confirmation);
          showStatus(t(refreshed ? 'headless_billing_profile_changed' : 'spawn_confirm_submit_failed'));
          setActionsToClose();
          return;
        }
        // 払い方を理由に断られたときだけ、その固定文を見せる。払い方と関係ない
        // 拒否（モデルの不一致など）は下の今までの扱いに任せる。
        const refusal = billingRefusalDetail(res.status, body);
        if (refusal !== undefined) {
          state = 'terminal';
          showStatus(t('headless_billing_refused', { detail: refusal }));
          setActionsToClose();
          return;
        }
      }
      const decision = spawnConfirmDecisionFromHttp(res.ok, res.status);
      if (decision.waitForCloseBroadcast) {
        // Hub accepted the decision. Wait briefly for spawn_confirmation_closed,
        // then offer Close so a down/stale WS cannot wedge the overlay.
        armClosedFallback(decision.fallbackMs);
        return;
      }
      state = 'terminal';
      if (decision.terminalReason === 'expired') showStatus(t('spawn_confirm_result_expired'));
      else if (decision.terminalReason === 'decided_elsewhere') showStatus(t('spawn_confirm_result_decided_elsewhere'));
      else showStatus(t('spawn_confirm_submit_failed'));
      setActionsToClose();
    } catch (_) {
      if (state !== 'deciding') return;
      state = 'terminal';
      showStatus(t('spawn_confirm_submit_failed'));
      setActionsToClose();
    }
  }

  if (actionsEl) {
    actionsEl.addEventListener('click', (e) => {
      const target = (e.target as HTMLElement)?.closest('[data-action]') as HTMLElement | null;
      if (!target) return;
      const action = target.dataset.action;
      if (action === 'approve') decide(true);
      else if (action === 'refuse') decide(false);
      else if (action === 'close') cleanup();
    });
  }

  // 'deciding' の間は Escape を無効化する。HTTP 200 後に WS close が来なければ
  // fallback が Close を出し、その時点から Escape も許可する。
  dialog.addEventListener('cancel', (e) => {
    if (state === 'deciding' && !dismissibleWhileDeciding) e.preventDefault();
  });

  // ここが「Escape で拒否を送らない」の実装本体
  // (bugfix_spawn-confirm-modal-blocks-other-sessions_2026-09-02.md)。
  // ボタンはすべて type="button" なので、フォームの暗黙送信（旧: <form method="dialog">
  // が最初の submit ボタン＝拒否側を暗黙に踏んでいた）はそもそも起こらない。
  // close イベントは Escape（cleanup() 未実行のまま state が 'open' で届く）と、
  // cleanup() 自身が呼ぶ dialog.close() の両方から届くが、closing フラグで後者は無視する。
  dialog.addEventListener('close', () => {
    if (closing) return;
    cleanup();
  }, { once: true });

  registerDialogController(record.id, {
    applyClosed(m: any) {
      if (state === 'terminal') return; // 既にローカルの失敗表示で terminal 済み。
      if (closedFallbackTimer) { clearTimeout(closedFallbackTimer); closedFallbackTimer = null; }
      state = 'terminal';
      dismissibleWhileDeciding = false;
      const reason = String(m?.reason || '');
      showStatus(outcomeMessage(reason, m));
      if (reason === 'spawn_failed') {
        setActionsToClose();
        return;
      }
      if (actionsEl) actionsEl.innerHTML = '';
      scheduleAutoClose();
    },
  });

  document.body.appendChild(dialog);
  refreshRegisteredFields();
  void refreshRegisteredProviders();
  void refreshModelChoices();
  void loadSubscriptionChoices();
  dialog.showModal();
}
