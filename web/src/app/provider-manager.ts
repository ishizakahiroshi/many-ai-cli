import { t } from '../i18n.js';
import {
  cliInstallStatuses,
  commandMissingIds,
  type CliInstallStatus,
} from './cli-availability.js';
import { fetchInstallLinkDefaults, missingCliRowsHtml, mountCliMaintenance, type CliMaintenanceHandle } from './cli-maintenance.js';
import {
  capabilityLabelKey,
  capabilityStateKey,
  capabilityUnsupportedReasonKey,
  capabilityView,
  checkIconImageFile,
  createRequestGuard,
  cycleDialogFocus,
  duplicateProviderDraft,
  formatDiagnosticMessages,
  isBuiltinProviderID,
  mergeIconPresentation,
  originLabelKey,
  presentationWithoutIconFields,
  providerErrorMessage,
  providerStatusKind,
  providerUpdateFormValuesFromUpdate,
  providerUpdateFromFormValues,
  providerUpdateIsDefault,
  providerUpdateLoginMayBeRequired,
  statusLabelKey,
  suggestProviderId,
  type ProviderRequestFailureLike,
  type ProviderUpdateFormValues,
} from './provider-manager-view.js';
import { providerDeclaration } from './provider-declarations.js';
import { PROVIDERS_UPDATED_EVENT } from './providers-updated.js';
import {
  createProvider,
  loadProviderBackups,
  loadProviderDetail,
  loadProviderHistory,
  expectedProviderRevision,
  loadProviderRecovery,
  loadProviderRevisionDiff,
  loadProviderSummaries,
  recoverProvider,
  removeProvider as requestRemoveProvider,
  removeProviderIconImage,
  resetProviderOverride,
  restoreProviderBackup,
  restoreProviderRevision,
  saveProviderDefinition,
  withoutServerComputedFields,
  uploadProviderIconImage,
  validateProviderDefinition,
  verifyProviderBackup,
  type ProviderEffectiveDefinition,
  type ProviderMutationResult,
  type ProviderRecoveryCandidate,
  type ProviderRevisionRecord,
  type ProviderSummary,
} from './provider-store.js';
import {
  isValidIconColor,
  isValidIconText,
  providerDefaultIconColor,
  providerIconLoadedImageHref,
  providerIconPreviewHtml,
} from './provider-icon.js';
import { appConfirm } from './settings.js';
import { initProviderAddedNotice } from './provider-added-notice.js';
import { markProviderCreating } from './provider-added-notice-model.js';

type ProviderFormState = { id: string; revision: string; isBuiltin: boolean; pending: boolean } | null;

// The icon image is not part of the definition: it is chosen in the form but only sent (or removed) after
// the definition itself has been saved, so cancelling the dialog changes nothing.
//   keep   - leave whatever the Hub has
//   set    - upload `file` after saving; `previewUrl` is a blob: URL for the form's preview only
//   remove - delete the Hub's image after saving
type IconImageDraft =
  | { kind: 'keep' }
  | { kind: 'set'; file: File; previewUrl: string }
  | { kind: 'remove' };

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

// The advanced JSON editor prefill drops the server-computed fields and the
// identity fields that already have dedicated required inputs above it.
function definitionForAdvancedPreview(definition: ProviderEffectiveDefinition): string {
  const rest = withoutServerComputedFields(definition);
  delete rest.schema_version;
  delete rest.id;
  delete rest.display_name;
  // The icon letters and color have their own form fields, so they are not repeated here.
  const presentation = presentationWithoutIconFields(rest.presentation);
  if (presentation) rest.presentation = presentation;
  else delete rest.presentation;
  if (Object.keys(rest).length === 0) return '';
  return JSON.stringify(rest, null, 2);
}

function initProviderManager(): void {
  initProviderAddedNotice();
  const list = document.getElementById('provider-manager-list');
  const cliMaintenancePanel = document.getElementById('cli-maintenance-panel');
  const cliMaintenanceMissing = document.getElementById('cli-maintenance-missing');
  let cliMaintenanceHandle: CliMaintenanceHandle | null = null;
  const addButton = document.getElementById('provider-add-btn') as HTMLButtonElement | null;
  const status = document.getElementById('provider-manager-status');
  const overlay = document.getElementById('provider-enrollment-overlay');
  const form = document.getElementById('provider-enrollment-form') as HTMLFormElement | null;
  const title = document.getElementById('provider-enrollment-title');
  const idInput = document.getElementById('provider-enrollment-id') as HTMLInputElement | null;
  const labelInput = document.getElementById('provider-enrollment-label') as HTMLInputElement | null;
  const executableInput = document.getElementById('provider-enrollment-executable') as HTMLInputElement | null;
  const configDirEnvInput = document.getElementById('provider-enrollment-config-dir-env') as HTMLInputElement | null;
  const iconPreview = document.getElementById('provider-enrollment-icon-preview') as HTMLElement | null;
  const iconTextInput = document.getElementById('provider-enrollment-icon-text') as HTMLInputElement | null;
  const iconColorInput = document.getElementById('provider-enrollment-icon-color') as HTMLInputElement | null;
  const iconResetButton = document.getElementById('provider-enrollment-icon-reset') as HTMLButtonElement | null;
  const iconImagePickButton = document.getElementById('provider-enrollment-icon-image-pick') as HTMLButtonElement | null;
  const iconImageRemoveButton = document.getElementById('provider-enrollment-icon-image-remove') as HTMLButtonElement | null;
  const iconImageFileInput = document.getElementById('provider-enrollment-icon-image-file') as HTMLInputElement | null;
  const iconImageNote = document.getElementById('provider-enrollment-icon-image-note') as HTMLElement | null;
  const updateEnabledInput = document.getElementById('provider-enrollment-update-enabled') as HTMLInputElement | null;
  const updateVersionArgsInput = document.getElementById('provider-enrollment-update-version-args') as HTMLInputElement | null;
  const updateExecutableInput = document.getElementById('provider-enrollment-update-executable') as HTMLInputElement | null;
  const updateArgsInput = document.getElementById('provider-enrollment-update-args') as HTMLInputElement | null;
  const updateTimeoutInput = document.getElementById('provider-enrollment-update-timeout') as HTMLInputElement | null;
  const updateLoginNote = document.getElementById('provider-enrollment-update-login-note') as HTMLElement | null;
  const updateArgsRequiredNote = document.getElementById('provider-enrollment-update-args-required-note') as HTMLElement | null;
  const updateStatusNote = document.getElementById('provider-enrollment-update-status') as HTMLElement | null;
  const advancedInput = document.getElementById('provider-enrollment-advanced') as HTMLTextAreaElement | null;
  const validateButton = document.getElementById('provider-enrollment-validate') as HTMLButtonElement | null;
  const saveButton = document.getElementById('provider-enrollment-save') as HTMLButtonElement | null;
  const cancelButton = document.getElementById('provider-enrollment-cancel');
  const closeButton = document.getElementById('provider-enrollment-close');
  const result = document.getElementById('provider-enrollment-result') as HTMLElement | null;
  const historyOverlay = document.getElementById('provider-history-overlay');
  const historyPanel = document.getElementById('provider-history-panel') as HTMLElement | null;
  const historyCloseButton = document.getElementById('provider-history-close');
  const historyStatus = document.getElementById('provider-history-status') as HTMLElement | null;
  const historyResetButton = document.getElementById('provider-history-reset') as HTMLButtonElement | null;
  const historyRevisionsList = document.getElementById('provider-history-revisions');
  const historyBackupsList = document.getElementById('provider-history-backups');
  if (!list || !addButton || !status || !overlay || !form || !title || !idInput || !labelInput || !executableInput || !configDirEnvInput
    || !iconPreview || !iconTextInput || !iconColorInput || !iconResetButton
    || !iconImagePickButton || !iconImageRemoveButton || !iconImageFileInput || !iconImageNote
    || !updateEnabledInput || !updateVersionArgsInput || !updateExecutableInput || !updateArgsInput || !updateTimeoutInput || !updateLoginNote || !updateArgsRequiredNote || !updateStatusNote
    || !advancedInput || !validateButton || !saveButton || !cancelButton || !closeButton || !result
    || !historyOverlay || !historyPanel || !historyCloseButton || !historyStatus || !historyResetButton || !historyRevisionsList || !historyBackupsList) return;

  // historyRecovery has no counterpart in index.html: it is created here and
  // inserted right above the revisions list so it only appears in the DOM
  // (and only leaves the "state === 'ok'" screen unchanged) when a provider
  // actually needs recovery.
  const historyRecovery = document.createElement('div');
  historyRecovery.className = 'provider-history-recovery';
  historyRecovery.hidden = true;
  const historyRevisionsSection = historyRevisionsList.parentElement;
  if (historyRevisionsSection) {
    historyRevisionsSection.before(historyRecovery);
  } else {
    historyPanel.insertBefore(historyRecovery, historyRevisionsList);
  }

  let editing: ProviderFormState = null;
  let currentRevision = '';
  let idTouched = false;
  let renderedIds = new Set<string>();
  let previousFocus: HTMLElement | null = null;
  let keyHandler: ((event: KeyboardEvent) => void) | null = null;
  let detailAbort: AbortController | null = null;
  let saving = false;
  const detailGuard = createRequestGuard();
  const listGuard = createRequestGuard();
  let historyPreviousFocus: HTMLElement | null = null;
  let historyKeyHandler: ((event: KeyboardEvent) => void) | null = null;
  let historyAbort: AbortController | null = null;
  let historyProvider: ProviderSummary | null = null;
  const historyGuard = createRequestGuard();

  // The icon color picker always holds some color, so "not chosen" has to be tracked separately:
  // an unchosen color is left out of the saved definition and the AI keeps its default color.
  let iconColorChosen = false;

  // The picture side of the icon (see IconImageDraft). `iconImageExisting` is whether the Hub holds a picture
  // for the AI being edited when the form opened.
  let iconImageDraft: IconImageDraft = { kind: 'keep' };
  let iconImageExisting = false;

  const iconImageWillShow = (): boolean =>
    iconImageDraft.kind === 'set' || (iconImageDraft.kind === 'keep' && iconImageExisting);

  const iconImagePreviewHref = (): string => {
    if (iconImageDraft.kind === 'set') return iconImageDraft.previewUrl;
    if (iconImageDraft.kind === 'keep' && iconImageExisting && editing) return providerIconLoadedImageHref(editing.id);
    return '';
  };

  const syncIconPreview = (): void => {
    const providerId = editing?.id || idInput.value.trim() || labelInput.value.trim();
    iconPreview.innerHTML = providerIconPreviewHtml(
      providerId,
      { icon_text: iconTextInput.value.trim(), color: iconColorChosen ? iconColorInput.value : undefined, image_href: iconImagePreviewHref() },
      32,
    );
    iconImageRemoveButton.disabled = !iconImageWillShow();
    iconResetButton.disabled = !iconColorChosen && iconTextInput.value.trim() === '' && !iconImageWillShow();
    if (iconImageDraft.kind === 'set') {
      iconImageNote.textContent = tx('settings_ai_providers_icon_image_chosen', 'Selected: {name}. It is saved when you save this AI.', { name: iconImageDraft.file.name });
      iconImageNote.hidden = false;
    } else {
      iconImageNote.textContent = '';
      iconImageNote.hidden = true;
    }
  };

  // Forgets any chosen picture and says whether the AI being opened already has one on the Hub.
  const setIconImageState = (existing: boolean): void => {
    if (iconImageDraft.kind === 'set') URL.revokeObjectURL(iconImageDraft.previewUrl);
    iconImageDraft = { kind: 'keep' };
    iconImageExisting = existing;
    iconImageFileInput.value = '';
  };

  // "Remove the image" and "Use the default icon": the Hub's picture (if any) is deleted when the AI is saved.
  const stageIconImageRemoval = (): void => {
    const existing = iconImageExisting;
    setIconImageState(existing);
    if (existing) iconImageDraft = { kind: 'remove' };
    syncIconPreview();
  };

  // Puts the icon fields into the state "use the default" (or into the given saved values) and
  // redraws the preview. Only values that pass the same check as the Hub are taken.
  const setIconFields = (presentation?: unknown): void => {
    const saved = (presentation && typeof presentation === 'object' ? presentation : {}) as { icon_text?: unknown; color?: unknown };
    iconTextInput.value = isValidIconText(saved.icon_text) ? saved.icon_text : '';
    iconColorChosen = isValidIconColor(saved.color);
    iconColorInput.value = iconColorChosen
      ? (saved.color as string).toLowerCase()
      : providerDefaultIconColor(editing?.id || idInput.value.trim());
    syncIconPreview();
  };

  const setStatus = (message: string, warning = false): void => {
    status.textContent = message;
    status.classList.toggle('settings-note-warn', warning);
    status.dataset.state = warning ? 'error' : (message ? 'ok' : '');
  };

  const setResult = (message: string, state: 'ok' | 'error' | ''): void => {
    result.textContent = message;
    result.classList.toggle('settings-note-warn', state === 'error');
    result.dataset.state = state;
    if (state === 'error' && message) result.focus();
  };

  // providerFailureText only formats the message; callers still branch on
  // `kind === 'aborted'` themselves before calling it. This project's
  // tsconfig runs with strictNullChecks off, under which TypeScript cannot
  // narrow a discriminated union through `!x.ok` or an else branch (only the
  // positive `x.ok === false` check narrows) — every call site below follows
  // that shape rather than routing through a shared branch-and-report helper.
  const providerFailureText = (failure: ProviderRequestFailureLike): string => {
    const message = providerErrorMessage(failure);
    return tx(message.key, message.fallback, message.vars);
  };

  const setFormBusy = (busy: boolean): void => {
    validateButton.disabled = busy;
    saveButton.disabled = busy;
    (cancelButton as HTMLButtonElement).disabled = busy;
    (closeButton as HTMLButtonElement).disabled = busy;
  };

  // syncUpdateAvailability keeps the "show the update button" toggle from
  // ever being ON while update.args is empty: the server rejects that
  // combination (update_enabled_without_args), so this stops the user from
  // reaching it in the first place instead of only catching it at save time.
  const syncUpdateAvailability = (): void => {
    const hasArgs = updateArgsInput.value.trim().length > 0;
    if (!hasArgs) updateEnabledInput.checked = false;
    updateEnabledInput.disabled = !hasArgs;
    updateArgsRequiredNote.hidden = hasArgs;
  };

  const readUpdateFormValues = (): ProviderUpdateFormValues => ({
    enabled: updateEnabledInput.checked,
    versionArgs: updateVersionArgsInput.value,
    executable: updateExecutableInput.value,
    args: updateArgsInput.value,
    timeoutSeconds: updateTimeoutInput.value,
  });

  const applyUpdateFormValues = (values: ProviderUpdateFormValues): void => {
    updateVersionArgsInput.value = values.versionArgs;
    updateExecutableInput.value = values.executable;
    updateArgsInput.value = values.args;
    updateTimeoutInput.value = values.timeoutSeconds;
    updateEnabledInput.checked = values.enabled;
    syncUpdateAvailability();
    // syncUpdateAvailability may have just forced checked back to false
    // (args empty but the loaded value claimed enabled) — that is the
    // correct display, not a bug, since the toggle cannot show ON without
    // an update command to run.
  };

  // renderUpdateStatus shows the section's login-required note (from the
  // loaded definition, not user-editable here) and, for built-in providers
  // only, whether this provider's `update` block is still the distributed
  // default. Custom providers have no distributed default to compare
  // against, so the note stays hidden for them.
  const renderUpdateStatus = (update: unknown, isBuiltin: boolean, fieldOrigins: unknown): void => {
    updateLoginNote.hidden = !providerUpdateLoginMayBeRequired(update);
    if (!isBuiltin) {
      updateStatusNote.hidden = true;
      updateStatusNote.textContent = '';
      return;
    }
    const stateText = providerUpdateIsDefault(fieldOrigins)
      ? tx('settings_ai_providers_update_state_default', 'Still the default value.')
      : tx('settings_ai_providers_update_state_changed', 'Changed from the default value.');
    const resetHint = tx(
      'settings_ai_providers_update_reset_hint',
      'There is no separate reset for just this section — use "Reset to distributed default" above to revert the whole AI CLI, including this section.',
    );
    updateStatusNote.textContent = `${stateText} ${resetHint}`;
    updateStatusNote.hidden = false;
  };

  // definitionFromForm merges the required basic fields with the optional
  // advanced JSON: the basic id/display_name/launch.executable always win
  // (they are the only fields a user can edit without opening the advanced
  // textarea, so nothing hidden there can silently change what those inputs
  // show), while every other field the JSON supplies (models, capabilities,
  // adapters, presentation, launch.args/model_args/effort_*/headless, ...)
  // passes through untouched.
  const definitionFromForm = (): { ok: true; definition: Record<string, unknown> } | { ok: false; message: string } => {
    const executable = executableInput.value.trim();
    const updateResult = providerUpdateFromFormValues(readUpdateFormValues());
    if (updateResult.ok === false) {
      return { ok: false, message: tx(updateResult.error.key, updateResult.error.fallback) };
    }
    // The icon fields win over presentation in the advanced JSON where they are filled in; an empty
    // field means "use the default" (see mergeIconPresentation).
    const iconText = iconTextInput.value.trim();
    if (iconText && !isValidIconText(iconText)) {
      return { ok: false, message: tx('settings_ai_providers_icon_text_invalid', 'Icon letters must be 1 or 2 characters.') };
    }
    const iconForm = { icon_text: iconText, color: iconColorChosen ? iconColorInput.value.toUpperCase() : '' };
    // The variable that moves this AI CLI's config folder: with it, the AI CLI
    // can have several accounts under Subscriptions. The field wins over the
    // advanced JSON, and an empty field removes it.
    const configDirEnv = configDirEnvInput.value.trim();
    const baseLaunch: Record<string, unknown> = executable ? { executable } : {};
    if (configDirEnv) baseLaunch.config_dir_env = configDirEnv;
    const base: Record<string, unknown> = {
      schema_version: 1,
      id: idInput.value.trim(),
      display_name: labelInput.value.trim(),
      launch: baseLaunch,
      update: updateResult.update,
    };
    const advancedRaw = advancedInput.value.trim();
    if (!advancedRaw) {
      const presentation = mergeIconPresentation(undefined, iconForm);
      if (presentation) base.presentation = presentation;
      return { ok: true, definition: base };
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(advancedRaw);
    } catch (_) {
      return { ok: false, message: tx('settings_ai_providers_advanced_invalid_json', 'Advanced definition is not valid JSON.') };
    }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return { ok: false, message: tx('settings_ai_providers_advanced_invalid_json', 'Advanced definition is not valid JSON.') };
    }
    const parsedObject = parsed as Record<string, unknown>;
    const parsedLaunch = (parsedObject.launch && typeof parsedObject.launch === 'object' && !Array.isArray(parsedObject.launch))
      ? parsedObject.launch as Record<string, unknown>
      : {};
    if (!configDirEnv) delete parsedLaunch.config_dir_env;
    const parsedUpdate = (parsedObject.update && typeof parsedObject.update === 'object' && !Array.isArray(parsedObject.update))
      ? parsedObject.update as Record<string, unknown>
      : {};
    const baseUpdate = base.update as Record<string, unknown>;
    const definition: Record<string, unknown> = {
      ...parsedObject,
      ...base,
      launch: { ...parsedLaunch, ...baseLaunch },
      update: { ...parsedUpdate, ...baseUpdate },
    };
    const presentation = mergeIconPresentation(parsedObject.presentation, iconForm);
    if (presentation) definition.presentation = presentation;
    else delete definition.presentation;
    return { ok: true, definition };
  };

  const currentDefinitionOrShowError = (): Record<string, unknown> | null => {
    const parsed = definitionFromForm();
    if (parsed.ok === false) {
      setResult(parsed.message, 'error');
      return null;
    }
    return parsed.definition;
  };

  const onKeyDown = (event: KeyboardEvent): void => {
    if (overlay.hidden) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      hideForm();
      return;
    }
    cycleDialogFocus(form, event);
  };

  const showForm = (value: ProviderSummary | null = null): void => {
    detailGuard.begin();
    detailAbort?.abort();
    detailAbort = null;
    const isBuiltin = value ? isBuiltinProviderID(value.id) : false;
    editing = value ? { id: value.id, revision: '', isBuiltin, pending: true } : null;
    idTouched = !!value;
    idInput.value = value?.id || '';
    idInput.disabled = !!value;
    labelInput.value = value?.display_name || '';
    executableInput.value = '';
    executableInput.required = true;
    // A built-in keeps the folder variable it ships with, so its field is read-only.
    configDirEnvInput.value = '';
    configDirEnvInput.disabled = isBuiltin;
    const lockedNote = form.querySelector<HTMLElement>('.provider-builtin-locked-note') || (() => {
      const p = document.createElement('p');
      p.className = 'settings-note provider-builtin-locked-note';
      advancedInput.insertAdjacentElement('beforebegin', p);
      return p;
    })();
    lockedNote.hidden = !isBuiltin;
    if (isBuiltin) {
      lockedNote.textContent = tx(
        'settings_ai_providers_builtin_locked_hint',
        'Built-in AI CLI fixed fields (connection, human_only, permissions, approval, instructions, version_variants, models, launch.config_dir_env, launch.headless) cannot be overridden.',
      );
    }
    setIconImageState(!!value?.icon_image_version);
    setIconFields();
    applyUpdateFormValues(providerUpdateFormValuesFromUpdate(undefined));
    updateStatusNote.hidden = true;
    updateStatusNote.textContent = '';
    advancedInput.value = '';
    setFormBusy(!!editing?.pending);
    setResult('', '');
    title.textContent = value
      ? tx('settings_ai_providers_title_edit', 'Edit AI CLI')
      : tx('settings_ai_providers_title_add', 'Add AI CLI');
    closeButton.setAttribute('aria-label', tx('settings_close', 'Close'));
    previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    overlay.hidden = false;
    (value ? labelInput : idInput).focus();
    if (!keyHandler) {
      keyHandler = onKeyDown;
      document.addEventListener('keydown', keyHandler, true);
    }
  };

  const hideForm = (): void => {
    if (saving) return;
    detailGuard.begin();
    detailAbort?.abort();
    detailAbort = null;
    editing = null;
    idTouched = false;
    setIconImageState(false);
    overlay.hidden = true;
    idInput.disabled = false;
    setFormBusy(false);
    setResult('', '');
    if (keyHandler) {
      document.removeEventListener('keydown', keyHandler, true);
      keyHandler = null;
    }
    previousFocus?.focus();
    previousFocus = null;
  };

  // 登録画面の「できること／できないこと」。宣言から Hub が計算した一覧（provider test と同じ値）。
  const renderCapabilities = (id: string): HTMLElement | null => {
    const view = capabilityView(providerDeclaration(id)?.capability_report);
    if (view.total === 0) return null;
    const box = document.createElement('details');
    box.className = 'provider-manager-capabilities';
    const summary = document.createElement('summary');
    summary.textContent = tx('settings_ai_providers_cap_summary', 'Features: {available} of {total} available', {
      available: view.available,
      total: view.total,
    });
    box.append(summary);
    const items = document.createElement('ul');
    for (const line of view.lines) {
      const item = document.createElement('li');
      item.dataset.state = line.state;
      const label = tx(capabilityLabelKey(line.key), line.key);
      const state = tx(capabilityStateKey(line.state), line.state);
      item.textContent = `${state}: ${label}`;
      if (line.state === 'unsupported') {
        const why = document.createElement('span');
        why.className = 'provider-manager-meta';
        why.textContent = ` - ${tx(capabilityUnsupportedReasonKey(line.key), line.detail)}`;
        item.append(why);
      } else if (line.detail) {
        item.title = line.detail;
      }
      items.append(item);
    }
    box.append(items);
    return box;
  };

  const render = (providers: ProviderSummary[], errorIds: Set<string>, missingIds: Set<string>): void => {
    list.innerHTML = '';
    renderedIds = new Set(providers.map((p) => p.id));
    if (providers.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'provider-manager-empty';
      empty.textContent = tx('settings_ai_providers_list_empty', 'No AI CLI is registered yet.');
      list.append(empty);
      return;
    }
    for (const provider of providers) {
      const row = document.createElement('div');
      row.className = 'provider-manager-row';
      const details = document.createElement('div');
      details.className = 'provider-manager-details';
      const name = document.createElement('strong');
      name.textContent = provider.display_name || provider.id;
      const meta = document.createElement('span');
      meta.className = 'provider-manager-meta';
      const kind = providerStatusKind({
        enabled: provider.enabled,
        hasError: errorIds.has(provider.id),
        commandMissing: missingIds.has(provider.id),
      });
      const statusBadge = document.createElement('span');
      statusBadge.className = 'provider-manager-status';
      statusBadge.dataset.kind = kind;
      statusBadge.textContent = tx(statusLabelKey(kind), kind);
      meta.textContent = `${provider.id} · ${tx(originLabelKey(provider.origin), provider.origin)}`;
      details.append(name, meta, statusBadge);
      const capabilities = renderCapabilities(provider.id);
      if (capabilities) details.append(capabilities);
      const actions = document.createElement('div');
      actions.className = 'provider-manager-actions';
      const history = document.createElement('button');
      history.className = 'ui-button ui-button--secondary ui-button--compact settings-inline-btn';
      history.type = 'button';
      history.textContent = tx('settings_ai_providers_history', 'History');
      history.setAttribute('aria-label', `${history.textContent}: ${name.textContent}`);
      history.addEventListener('click', () => void showHistory(provider));
      actions.append(history);
      const duplicate = document.createElement('button');
      duplicate.className = 'ui-button ui-button--secondary ui-button--compact settings-inline-btn';
      duplicate.type = 'button';
      duplicate.textContent = tx('settings_ai_providers_duplicate', 'Duplicate');
      duplicate.setAttribute('aria-label', `${duplicate.textContent}: ${name.textContent}`);
      duplicate.addEventListener('click', () => void duplicateProvider(provider));
      actions.append(duplicate);
      if (isBuiltinProviderID(provider.id)) {
        const edit = document.createElement('button');
        edit.className = 'ui-button ui-button--quiet ui-button--compact settings-inline-btn';
        edit.type = 'button';
        edit.textContent = tx('settings_ai_providers_edit', 'Edit');
        edit.setAttribute('aria-label', `${edit.textContent}: ${name.textContent}`);
        edit.addEventListener('click', () => void editProvider(provider));
        const toggle = document.createElement('button');
        toggle.className = provider.enabled ? 'ui-button ui-button--danger ui-button--compact settings-inline-btn danger' : 'ui-button ui-button--secondary ui-button--compact settings-inline-btn';
        toggle.type = 'button';
        toggle.textContent = provider.enabled
          ? tx('settings_ai_providers_disable', 'Disable')
          : tx('settings_ai_providers_enable', 'Enable');
        toggle.setAttribute('aria-label', `${toggle.textContent}: ${name.textContent}`);
        toggle.addEventListener('click', () => void toggleBuiltinEnabled(provider));
        actions.append(edit, toggle);
      } else {
        const edit = document.createElement('button');
        edit.className = 'ui-button ui-button--quiet ui-button--compact settings-inline-btn';
        edit.type = 'button';
        edit.textContent = tx('settings_ai_providers_edit', 'Edit');
        edit.setAttribute('aria-label', `${edit.textContent}: ${name.textContent}`);
        edit.addEventListener('click', () => void editProvider(provider));
        const remove = document.createElement('button');
        remove.className = 'ui-button ui-button--danger ui-button--compact settings-inline-btn danger';
        remove.type = 'button';
        remove.textContent = tx('settings_ai_providers_delete', 'Delete');
        remove.setAttribute('aria-label', `${remove.textContent}: ${name.textContent}`);
        remove.addEventListener('click', () => void removeProvider(provider));
        actions.append(edit, remove);
      }
      row.append(details, actions);
      list.append(row);
    }
  };

  const load = async (): Promise<void> => {
    const requestToken = listGuard.begin();
    const response = await loadProviderSummaries({ includeDisabled: true });
    if (!listGuard.isCurrent(requestToken)) return;
    if (!response) {
      setStatus(tx('settings_ai_providers_list_failed', 'Provider list could not be loaded.'), true);
      return;
    }
    currentRevision = response.revision;
    const errorIds = new Set<string>();
    const missingIds = new Set<string>();
    for (const diagnostic of response.diagnostics) {
      const field = String(diagnostic?.field || '');
      const owner = response.providers.find((entry) => field === entry.id || field.startsWith(`${entry.id}.`));
      if (!owner) continue;
      if (diagnostic.severity === 'error') errorIds.add(owner.id);
      if (diagnostic.code === 'command_missing') missingIds.add(owner.id);
    }
    render(response.providers, errorIds, missingIds);
    void refreshCliMaintenance(response.providers, response.diagnostics);
    const formatted = formatDiagnosticMessages(response.diagnostics);
    if (formatted.hasError) {
      setStatus(formatted.text, true);
      return;
    }
    setStatus(currentRevision
      ? tx('settings_ai_providers_revision', 'Revision {revision}', { revision: currentRevision })
      : '');
  };

  // refreshCliMaintenance places the same 導入状況一覧 part used on the zero-session
  // screen above #provider-manager-list (画面案 S-01 / plan_provider-cli-update_c4_list-ui.md
  // 「設定画面: #provider-manager-list の上に同じ部品を置く」). Independent of load()'s own
  // error/missing highlighting above — this only needs id/display_name/enabled and the
  // command_missing diagnostics, the same inputs cli-availability.ts's cliInstallStatuses
  // already expects.
  const refreshCliMaintenance = async (
    providers: ProviderSummary[],
    diagnostics: { code?: string; field?: string }[],
  ): Promise<void> => {
    if (!cliMaintenancePanel) return;
    const missingIds = commandMissingIds(diagnostics);
    const installLinks = await fetchInstallLinkDefaults();
    const statuses: CliInstallStatus[] = cliInstallStatuses(providers, missingIds, installLinks);
    const installed = statuses.filter((s) => s.installed);
    const missing = statuses.filter((s) => !s.installed);
    if (cliMaintenanceMissing) cliMaintenanceMissing.innerHTML = missingCliRowsHtml(missing);
    if (cliMaintenanceHandle) await cliMaintenanceHandle.refresh(installed);
    else cliMaintenanceHandle = mountCliMaintenance(cliMaintenancePanel, installed);
  };

  // editProvider pins the C2 fix: opening B's edit while A's detail fetch is
  // still in flight (or aborting it outright) must never let A's response
  // land in B's form. detailGuard.begin()/isCurrent() catches every ordering
  // even if the AbortController's cancellation itself doesn't stop a response
  // that already started downloading.
  const editProvider = async (provider: ProviderSummary): Promise<void> => {
    showForm(provider);
    const isBuiltin = isBuiltinProviderID(provider.id);
    const controller = new AbortController();
    detailAbort = controller;
    const requestToken = detailGuard.begin();
    const detail = await loadProviderDetail(provider.id, { signal: controller.signal });
    if (!detailGuard.isCurrent(requestToken)) return;
    if (detail.ok === false) {
      if (detail.kind !== 'aborted') setResult(providerFailureText(detail), 'error');
      return;
    }
    const definition = detail.provider;
    const launch = (definition.launch && typeof definition.launch === 'object') ? definition.launch as Record<string, unknown> : {};
    executableInput.value = typeof launch.executable === 'string' ? launch.executable : '';
    const candidates = Array.isArray(launch.executable_candidates) ? launch.executable_candidates : [];
    executableInput.required = !(isBuiltin && !executableInput.value && candidates.length > 0);
    configDirEnvInput.value = typeof launch.config_dir_env === 'string' ? launch.config_dir_env : '';
    setIconFields(definition.presentation);
    applyUpdateFormValues(providerUpdateFormValuesFromUpdate(definition.update));
    renderUpdateStatus(definition.update, isBuiltin, definition.field_origins);
    advancedInput.value = definitionForAdvancedPreview(definition);
    editing = {
      id: provider.id,
      revision: expectedProviderRevision(provider.id, detail),
      isBuiltin,
      pending: false,
    };
    setFormBusy(false);
  };

  // duplicateProvider seeds a fresh "add" form from an existing provider's
  // definition so a variant can be registered without hand-typing JSON.
  // showForm(null) leaves `editing` at null, so saving goes through the
  // normal createProvider path (this never mutates the source provider's
  // definition or history).
  const duplicateProvider = async (provider: ProviderSummary): Promise<void> => {
    showForm(null);
    const controller = new AbortController();
    detailAbort = controller;
    const requestToken = detailGuard.begin();
    const detail = await loadProviderDetail(provider.id, { signal: controller.signal });
    if (!detailGuard.isCurrent(requestToken)) return;
    if (detail.ok === false) {
      if (detail.kind !== 'aborted') setResult(providerFailureText(detail), 'error');
      return;
    }
    const definition = detail.provider;
    const draft = duplicateProviderDraft({ id: provider.id, display_name: provider.display_name }, renderedIds);
    const launch = (definition.launch && typeof definition.launch === 'object') ? definition.launch as Record<string, unknown> : {};
    idInput.value = draft.id;
    labelInput.value = `${draft.displayName}${tx('settings_ai_providers_copy_suffix', ' (copy)')}`;
    executableInput.value = typeof launch.executable === 'string' ? launch.executable : '';
    configDirEnvInput.value = typeof launch.config_dir_env === 'string' ? launch.config_dir_env : '';
    // A duplicate always starts as a custom (non-builtin) provider, so
    // renderUpdateStatus's default/changed note stays hidden here — only the
    // login-required note (read from the source's update block) applies.
    applyUpdateFormValues(providerUpdateFormValuesFromUpdate(definition.update));
    renderUpdateStatus(definition.update, false, undefined);
    advancedInput.value = definitionForAdvancedPreview(definition);
    idTouched = true;
    setFormBusy(false);
  };

  const hideHistoryOverlay = (): void => {
    historyAbort?.abort();
    historyAbort = null;
    historyOverlay.hidden = true;
    if (historyKeyHandler) {
      document.removeEventListener('keydown', historyKeyHandler, true);
      historyKeyHandler = null;
    }
    historyPreviousFocus?.focus();
    historyPreviousFocus = null;
  };

  const onHistoryKeyDown = (event: KeyboardEvent): void => {
    if (historyOverlay.hidden) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      hideHistoryOverlay();
      return;
    }
    cycleDialogFocus(historyPanel, event);
  };

  const setHistoryStatus = (message: string, state: 'ok' | 'error' | ''): void => {
    historyStatus.textContent = message;
    historyStatus.dataset.state = state;
  };

  const verifyBackupAction = async (providerId: string, backupId: string): Promise<void> => {
    const result = await verifyProviderBackup(providerId, backupId);
    if (result.ok === false) {
      if (result.kind !== 'aborted') setHistoryStatus(providerFailureText(result), 'error');
      return;
    }
    setHistoryStatus(tx('settings_ai_providers_history_verified', 'Verified.'), 'ok');
  };

  const showRevisionDiff = async (providerId: string, revision: string): Promise<void> => {
    const diff = await loadProviderRevisionDiff(providerId, revision);
    if (diff.ok === false) {
      if (diff.kind !== 'aborted') setHistoryStatus(providerFailureText(diff), 'error');
      return;
    }
    setHistoryStatus(JSON.stringify(diff.diff, null, 2), 'ok');
  };

  const resetHistoryProvider = async (): Promise<void> => {
    const provider = historyProvider;
    if (!provider || !isBuiltinProviderID(provider.id)) return;
    const detail = await loadProviderDetail(provider.id);
    if (detail.ok === false) {
      if (detail.kind !== 'aborted') setHistoryStatus(providerFailureText(detail), 'error');
      return;
    }
    const reset = await resetProviderOverride(provider.id, detail.provider.effective_source?.revision || '');
    if (reset.ok === false) {
      if (reset.kind !== 'aborted') setHistoryStatus(providerFailureText(reset), 'error');
      return;
    }
    setHistoryStatus(tx('settings_ai_providers_history_reset_done', 'Reset to distributed default.'), 'ok');
    await load();
    await loadHistoryContent(provider.id, provider.display_name || provider.id);
  };

  const restoreAction = async (
    kind: 'revision' | 'backup',
    providerId: string,
    providerName: string,
    targetRevision: string,
  ): Promise<void> => {
    const confirmed = await appConfirm({
      action: 'restore',
      message: tx('settings_ai_providers_history_restore_confirm', 'Restore {name} to this revision?', { name: providerName }),
      kind: 'danger',
    });
    if (!confirmed) return;
    // Restoring, like every other builtin write, needs the *current*
    // per-provider revision as expected_revision — never one captured
    // earlier, since anything else that touched this provider in the
    // meantime would make a stale value here a spurious 409.
    const detail = await loadProviderDetail(providerId);
    if (detail.ok === false) {
      if (detail.kind !== 'aborted') setHistoryStatus(providerFailureText(detail), 'error');
      return;
    }
    const expectedRevision = detail.provider.effective_source?.revision || '';
    const result = kind === 'revision'
      ? await restoreProviderRevision(providerId, targetRevision, expectedRevision)
      : await restoreProviderBackup(providerId, targetRevision, expectedRevision);
    if (result.ok === false) {
      if (result.kind !== 'aborted') setHistoryStatus(providerFailureText(result), 'error');
      return;
    }
    setHistoryStatus(tx('settings_ai_providers_history_restored', 'Restored.'), 'ok');
    await load();
    await loadHistoryContent(providerId, providerName);
  };

  const recoveryCandidateLabel = (candidate: ProviderRecoveryCandidate): string =>
    candidate.kind === 'user_revision'
      ? tx(
          'settings_ai_providers_recovery_user_revision',
          'Last readable version of your own config ({created_at})',
          { created_at: candidate.created_at },
        )
      : tx('settings_ai_providers_recovery_base', 'State with your changes removed');

  // recoverAction is deliberately not `kind: 'danger'` in its confirm dialog:
  // unlike restoreAction (which overwrites a normally-working config), this
  // runs only while the provider is already in the recovery_required state,
  // and the file it replaces stays safe in quarantine either way.
  const recoverAction = async (
    providerId: string,
    providerName: string,
    candidate: ProviderRecoveryCandidate,
  ): Promise<void> => {
    const confirmed = await appConfirm({
      action: 'restore',
      message: recoveryCandidateLabel(candidate),
    });
    if (!confirmed) return;
    const result = await recoverProvider(providerId, candidate.kind === 'user_revision' ? candidate.revision : '');
    if (result.ok === false) {
      if (result.kind !== 'aborted') setHistoryStatus(providerFailureText(result), 'error');
      return;
    }
    setHistoryStatus(tx('settings_ai_providers_history_restored', 'Restored.'), 'ok');
    await load();
    await loadHistoryContent(providerId, providerName);
  };

  const renderRecovery = (
    providerId: string,
    providerName: string,
    state: 'ok' | 'recovery_required',
    candidates: ProviderRecoveryCandidate[],
  ): void => {
    historyRecovery.innerHTML = '';
    if (state !== 'recovery_required') {
      historyRecovery.hidden = true;
      return;
    }
    historyRecovery.hidden = false;
    const notice = document.createElement('div');
    notice.className = 'provider-history-recovery-notice settings-note settings-note-warn';
    notice.textContent = tx(
      'settings_ai_providers_recovery_required',
      "This CLI's config file is broken. The broken file has been preserved. Choose what to restore to.",
    );
    historyRecovery.append(notice);
    for (const candidate of candidates) {
      const row = document.createElement('div');
      row.className = 'provider-history-row';
      const meta = document.createElement('div');
      meta.className = 'provider-history-row-meta';
      const label = document.createElement('strong');
      label.textContent = recoveryCandidateLabel(candidate);
      meta.append(label);
      const actions = document.createElement('div');
      actions.className = 'provider-history-row-actions';
      const applyButton = document.createElement('button');
      applyButton.className = 'ui-button ui-button--secondary ui-button--compact settings-inline-btn';
      applyButton.type = 'button';
      applyButton.textContent = tx('settings_ai_providers_recovery_apply', 'Restore to this state');
      applyButton.addEventListener('click', () => void recoverAction(providerId, providerName, candidate));
      actions.append(applyButton);
      row.append(meta, actions);
      historyRecovery.append(row);
    }
  };

  const renderHistoryList = (
    container: HTMLElement,
    records: ProviderRevisionRecord[],
    kind: 'revision' | 'backup',
    providerId: string,
    providerName: string,
    currentRevisionId: string,
  ): void => {
    container.innerHTML = '';
    if (records.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'provider-history-empty';
      empty.textContent = tx('settings_ai_providers_history_list_empty', 'None yet.');
      container.append(empty);
      return;
    }
    for (const record of records) {
      const row = document.createElement('div');
      row.className = 'provider-history-row';
      const meta = document.createElement('div');
      meta.className = 'provider-history-row-meta';
      const isCurrent = kind === 'revision' && record.revision === currentRevisionId;
      const label = document.createElement('strong');
      label.textContent = [record.reason, record.created_at].filter(Boolean).join(' ')
        + (isCurrent ? ` ${tx('settings_ai_providers_history_current', '(current)')}` : '');
      const digest = document.createElement('span');
      digest.textContent = record.revision;
      meta.append(label, digest);
      const actions = document.createElement('div');
      actions.className = 'provider-history-row-actions';
      if (kind === 'backup') {
        const verifyButton = document.createElement('button');
        verifyButton.className = 'ui-button ui-button--secondary ui-button--compact settings-inline-btn';
        verifyButton.type = 'button';
        verifyButton.textContent = tx('settings_ai_providers_history_verify', 'Verify');
        verifyButton.addEventListener('click', () => void verifyBackupAction(providerId, record.revision));
        actions.append(verifyButton);
      }
      if (kind === 'revision') {
        const diffButton = document.createElement('button');
        diffButton.className = 'ui-button ui-button--secondary ui-button--compact settings-inline-btn';
        diffButton.type = 'button';
        diffButton.textContent = tx('settings_ai_providers_history_diff', 'Diff');
        diffButton.addEventListener('click', () => void showRevisionDiff(providerId, record.revision));
        actions.append(diffButton);
      }
      if (!isCurrent) {
        const restoreButton = document.createElement('button');
        restoreButton.className = 'ui-button ui-button--secondary ui-button--compact settings-inline-btn';
        restoreButton.type = 'button';
        restoreButton.textContent = tx('settings_ai_providers_history_restore', 'Restore');
        restoreButton.addEventListener('click', () => void restoreAction(kind, providerId, providerName, record.revision));
        actions.append(restoreButton);
      }
      row.append(meta, actions);
      container.append(row);
    }
  };

  // loadHistoryContent guards its three parallel/sequential fetches with the
  // same request-generation pattern as editProvider: opening history for
  // provider A, then quickly reopening it for B, must not let A's late
  // responses render into B's (still-open, now-for-B) panel.
  const loadHistoryContent = async (providerId: string, providerName: string): Promise<void> => {
    const controller = new AbortController();
    historyAbort = controller;
    const requestToken = historyGuard.begin();
    const [historyResult, backupsResult, detail, recoveryResult] = await Promise.all([
      loadProviderHistory(providerId, { signal: controller.signal }),
      loadProviderBackups(providerId, { signal: controller.signal }),
      loadProviderDetail(providerId, { signal: controller.signal }),
      loadProviderRecovery(providerId, { signal: controller.signal }),
    ]);
    if (!historyGuard.isCurrent(requestToken)) return;
    const currentRevisionId = detail.ok ? (detail.provider.effective_source?.revision || '') : '';
    if (historyResult.ok === false) {
      if (historyResult.kind !== 'aborted') setHistoryStatus(providerFailureText(historyResult), 'error');
    } else {
      renderHistoryList(historyRevisionsList, historyResult.revisions, 'revision', providerId, providerName, currentRevisionId);
    }
    if (backupsResult.ok === false) {
      if (backupsResult.kind !== 'aborted') setHistoryStatus(providerFailureText(backupsResult), 'error');
    } else {
      renderHistoryList(historyBackupsList, backupsResult.backups, 'backup', providerId, providerName, currentRevisionId);
    }
    if (recoveryResult.ok === false) {
      // A failed recovery-status lookup must not be mistaken for "no recovery
      // needed": leave the panel hidden (its state === 'ok' default) rather
      // than claim ok, and only surface the error if it wasn't just this
      // request being superseded/aborted.
      renderRecovery(providerId, providerName, 'ok', []);
      if (recoveryResult.kind !== 'aborted') setHistoryStatus(providerFailureText(recoveryResult), 'error');
    } else {
      renderRecovery(providerId, providerName, recoveryResult.state, recoveryResult.candidates);
    }
  };

  const showHistory = async (provider: ProviderSummary): Promise<void> => {
    historyAbort?.abort();
    setHistoryStatus('', '');
    historyRecovery.innerHTML = '';
    historyRecovery.hidden = true;
    historyRevisionsList.innerHTML = '';
    historyBackupsList.innerHTML = '';
    historyPreviousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    historyProvider = provider;
    historyResetButton.hidden = !isBuiltinProviderID(provider.id);
    historyOverlay.hidden = false;
    if (!historyKeyHandler) {
      historyKeyHandler = onHistoryKeyDown;
      document.addEventListener('keydown', historyKeyHandler, true);
    }
    historyCloseButton.focus();
    await loadHistoryContent(provider.id, provider.display_name || provider.id);
  };

  const validate = async (capturedDefinition?: Record<string, unknown>): Promise<boolean> => {
    const definition = capturedDefinition || currentDefinitionOrShowError();
    if (!definition) return false;
    const response = await validateProviderDefinition(definition);
    if (!response) {
      setResult(tx('settings_ai_providers_validate_failed', 'Validation request failed.'), 'error');
      return false;
    }
    const formatted = formatDiagnosticMessages(response.diagnostics);
    setResult(
      response.valid
        ? (formatted.text
          ? `${tx('settings_ai_providers_valid', 'Definition is valid.')} (${formatted.text})`
          : tx('settings_ai_providers_valid', 'Definition is valid.'))
        : (formatted.text || tx('settings_ai_providers_invalid', 'Invalid definition')),
      response.valid ? 'ok' : 'error',
    );
    return response.valid;
  };

  const save = async (): Promise<void> => {
    const definition = currentDefinitionOrShowError();
    if (!definition) return;
    if (editing?.pending || saving) return;
    const submittedEditing = editing ? { ...editing } : null;
    // Captured now: hideForm() forgets the draft, and the form could be closed while the save is in flight.
    const submittedImage: IconImageDraft = iconImageDraft;
    const submittedImageExisting = iconImageExisting;
    const requestToken = detailGuard.begin();
    saving = true;
    setFormBusy(true);
    if (!(await validate(definition)) || !detailGuard.isCurrent(requestToken)) {
      saving = false;
      setFormBusy(false);
      return;
    }
    const savedId = String(definition.id || '');

    const mutation: ProviderMutationResult = submittedEditing
      ? await saveProviderDefinition(submittedEditing.id, submittedEditing.revision, definition)
      : await (async () => {
          // Hub の「足された」通知は保存の応答より先に届くことがある。この画面で足したものは
          // 知らせない（本人が押した操作）ので、送る前に印を付ける。
          markProviderCreating(savedId);
          return createProvider(definition);
        })();
    if (!detailGuard.isCurrent(requestToken)) {
      saving = false;
      setFormBusy(false);
      return;
    }
    saving = false;
    setFormBusy(false);
    if (mutation.ok === false) {
      if (mutation.kind === 'aborted') return;
      if (!submittedEditing && mutation.kind === 'http' && mutation.status === 409) {
        // Create-time 409 is "this id already exists", a different situation
        // from the revision-conflict 409 an edit gets, so it keeps its own
        // specific wording instead of the generic providerErrorMessage copy.
        setResult(tx('settings_ai_providers_conflict', 'This ID is already used. Your input was kept.'), 'error');
        return;
      }
      setResult(providerFailureText(mutation), 'error');
      return;
    }
    // The picture goes to the Hub only now that the AI itself is saved (a new AI does not exist before that).
    const imageFailure = await applyIconImageDraft(savedId, submittedImage, submittedImageExisting);
    // A newer form may have opened while the picture was uploading.
    if (detailGuard.isCurrent(requestToken)) hideForm();
    document.dispatchEvent(new CustomEvent('provider-enrollment-saved', { detail: { id: savedId } }));
    await load();
    // load() rewrites the status line, so the warning is set after it.
    if (imageFailure) setStatus(imageFailure, true);
  };

  // Sends or deletes the AI's icon picture. Returns a message when it failed (the AI itself is already saved).
  const applyIconImageDraft = async (id: string, draft: IconImageDraft, existing: boolean): Promise<string> => {
    let failure: ProviderRequestFailureLike | null = null;
    if (draft.kind === 'set') {
      const uploaded = await uploadProviderIconImage(id, draft.file);
      if (uploaded.ok === false && uploaded.kind !== 'aborted') failure = uploaded;
    } else if (draft.kind === 'remove' && existing) {
      const removed = await removeProviderIconImage(id);
      if (removed.ok === false && removed.kind !== 'aborted') failure = removed;
    }
    if (!failure) return '';
    return tx('settings_ai_providers_icon_image_save_failed', 'The AI was saved, but its icon image could not be saved. {reason}', { reason: providerFailureText(failure) });
  };

  const removeProvider = async (provider: ProviderSummary): Promise<void> => {
    const name = provider.display_name || provider.id;
    const confirmed = await appConfirm({
      action: 'delete',
      message: tx('settings_ai_providers_delete_confirm', 'Delete {name}? This does not uninstall the CLI.', { name }),
      kind: 'danger',
    });
    if (!confirmed) return;
    const result = await requestRemoveProvider(provider.id, currentRevision);
    if (result.ok === false) {
      if (result.kind !== 'aborted') setStatus(providerFailureText(result), true);
      return;
    }
    // Lets the spawn provider selector drop the option immediately instead of
    // leaving a stale entry until some unrelated refresh happens to run.
    document.dispatchEvent(new CustomEvent('provider-enrollment-deleted', { detail: { id: provider.id } }));
    await load();
  };

  // toggleBuiltinEnabled always re-fetches the provider's current per-provider
  // history revision immediately before acting (never reuses a revision
  // captured at the last list load), because unlike custom providers a
  // built-in's expected_revision is not registry.Revision() and can go stale
  // from any other override happening in between.
  const toggleBuiltinEnabled = async (provider: ProviderSummary): Promise<void> => {
    if (provider.enabled) {
      const name = provider.display_name || provider.id;
      const confirmed = await appConfirm({
        action: 'disable',
        message: tx('settings_ai_providers_disable_confirm', 'Disable {name}? You can turn it back on any time.', { name }),
        kind: 'danger',
      });
      if (!confirmed) return;
    }
    const detail = await loadProviderDetail(provider.id);
    if (detail.ok === false) {
      if (detail.kind !== 'aborted') setStatus(providerFailureText(detail), true);
      return;
    }
    const expectedRevision = detail.provider.effective_source?.revision || '';
    // Enable sends the whole definition just loaded, with enabled:true — the
    // same "PATCH is the whole definition" contract the edit dialog's save
    // uses. A built-in PATCH goes through SaveEffectiveOverride (since
    // 19b43f2): it validates the payload as a complete definition and stores
    // only its difference from the distributed one. The sparse
    // { id, enabled } this used to send failed that check with 422, and the
    // whole definition neither freezes untouched fields into the override nor
    // drops what the user had edited. Disable stays the sparse
    // { enabled: false } the Hub merges onto the current override (DELETE).
    const result = provider.enabled
      ? await requestRemoveProvider(provider.id, expectedRevision)
      : await saveProviderDefinition(provider.id, expectedRevision, { ...withoutServerComputedFields(detail.provider), enabled: true });
    if (result.ok === false) {
      if (result.kind !== 'aborted') setStatus(providerFailureText(result), true);
      return;
    }
    await load();
  };

  addButton.addEventListener('click', () => showForm());
  cancelButton.addEventListener('click', hideForm);
  closeButton.addEventListener('click', hideForm);
  overlay.addEventListener('click', (event) => {
    if (event.target === overlay) hideForm();
  });
  historyCloseButton.addEventListener('click', hideHistoryOverlay);
  historyResetButton.addEventListener('click', () => void resetHistoryProvider());
  historyOverlay.addEventListener('click', (event) => {
    if (event.target === historyOverlay) hideHistoryOverlay();
  });
  validateButton.addEventListener('click', () => void validate());
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    void save();
  });
  labelInput.addEventListener('input', () => {
    if (editing || idTouched) return;
    idInput.value = suggestProviderId(labelInput.value);
    syncIconPreview();
  });
  idInput.addEventListener('input', () => {
    idTouched = true;
    syncIconPreview();
  });
  iconTextInput.addEventListener('input', syncIconPreview);
  iconColorInput.addEventListener('input', () => {
    iconColorChosen = true;
    syncIconPreview();
  });
  iconResetButton.addEventListener('click', () => {
    setIconFields();
    stageIconImageRemoval();
    iconTextInput.focus();
  });
  iconImagePickButton.addEventListener('click', () => iconImageFileInput.click());
  iconImageRemoveButton.addEventListener('click', () => {
    stageIconImageRemoval();
    iconImagePickButton.focus();
  });
  iconImageFileInput.addEventListener('change', () => {
    const file = iconImageFileInput.files?.[0];
    if (!file) return;
    const check = checkIconImageFile(file);
    if (check.ok === false) {
      iconImageFileInput.value = '';
      setResult(
        check.reason === 'size'
          ? tx('settings_ai_providers_icon_image_too_large', 'The image is larger than 512 KB. Choose a smaller one.')
          : tx('settings_ai_providers_icon_image_bad_type', 'Choose a PNG, JPEG, GIF or WebP image. SVG cannot be used.'),
        'error',
      );
      return;
    }
    setResult('', '');
    if (iconImageDraft.kind === 'set') URL.revokeObjectURL(iconImageDraft.previewUrl);
    iconImageDraft = { kind: 'set', file, previewUrl: URL.createObjectURL(file) };
    syncIconPreview();
  });
  updateArgsInput.addEventListener('input', syncUpdateAvailability);
  document.addEventListener('provider-enrollment-open', () => showForm());
  document.addEventListener('i18n-ready', () => { void load(); });
  // Hub からの「登録が変わった」通知（別のタブ・API・CLI での変更）。一覧を読み直す。
  document.addEventListener(PROVIDERS_UPDATED_EVENT, () => { void load(); });
  void load();
}

if (typeof document !== 'undefined') {
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', initProviderManager, { once: true });
  else initProviderManager();
}
