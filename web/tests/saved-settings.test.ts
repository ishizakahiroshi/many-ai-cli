import { afterEach, describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import {
  LAUNCH_PRESETS_KEY,
  cwdBasename,
  launchPresetSubtitle,
  makeLaunchPresetId,
  parseLaunchPresets,
  removeLaunchPreset,
  sameLaunchSettings,
  serializeLaunchPresets,
  suggestLaunchPresetName,
  upsertLaunchPreset,
  type LaunchPreset,
} from '../src/app/spawn-prompt-memory';
import { SPAWN_PROVIDER_TERMINAL_ITEM_SELECTOR, spawnProviderEntries, spawnProviderListHtml } from '../src/app/spawn-provider-entries';
import { uiButtonClass, uiIconHtml } from '../src/app/ui-components';
import { domWindow, readSource, runModule, settle } from './dom-harness';

// 「保存した設定」（A4）。index.html の起動の画面と、spawn-panel.ts の一覧・保存の部分をそのまま取り出して
// happy-dom の中で動かす。Hub への問い合わせと、AI を切り替えたときの欄の組み直しは代役。値はすべて合成。
const source = readSource('../src/app/spawn-panel.ts');
const html = readSource('../src/index.html');

function between(text: string, start: string, end: string): string {
  const a = text.indexOf(start);
  const b = text.indexOf(end, a);
  if (a < 0 || b < 0) throw new Error(`section not found: ${start}`);
  return text.slice(a, b);
}
const code = new Bun.Transpiler({ loader: 'ts' }).transformSync(
  between(source, '  // 並び順として保存するのは端末の AI の項目だけ', '  // 許可モードの欄は、provider が選択肢を宣言している')
  + between(source, '  // ---- A4: 保存した設定', '  // Web folder browser'),
);
const comboHtml = between(html, '<div id="spawn-provider-combobox"', '<button id="spawn-provider-note-help"');
const actionsHtml = between(html, '<div class="new-session-actions">', '</div>\n        </div>\n');

const DEV: LaunchPreset = {
  id: 'dev', name: '開発用', provider: 'alpha', cwd: '/work/project-a', model: 'model-v2',
  subscription_profile_id: 'plan-a', permission_mode: 'acceptEdits', isolate_worktree: true, delegation: false,
};
const DOCS: LaunchPreset = {
  id: 'docs', name: '記事を書く', provider: 'beta', cwd: '/work/articles', permission_mode: 'default',
  isolate_worktree: false, delegation: false, initial_prompt: '続きを書いて',
};

const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => { for (const w of windows.splice(0)) await w.happyDOM.close(); });

const escapeHtml = (s: unknown) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

async function fixture(saved: LaunchPreset[] = [], options: { confirm?: boolean; plans?: string[] } = {}) {
  const window = domWindow();
  windows.push(window);
  const doc = window.document;
  const plans = options.plans ?? ['plan-a', 'plan-b'];
  doc.body.innerHTML = `<div id="new-session-panel">
    <select id="spawn-provider"><option value="alpha">Alpha AI</option><option value="beta">Beta AI</option><option value="gone" disabled>Gone AI</option></select>
    ${comboHtml}</div>
    <input id="spawn-cwd" value="/work/start"><input id="spawn-label"><input id="spawn-model">
    <div id="sub-row"><select id="spawn-subscription"><option value="">default</option>${plans.map((id) => `<option value="${id}">${id}</option>`).join('')}</select></div>
    <div id="perm-row"><select id="spawn-permission-mode"><option value="default">d</option><option value="acceptEdits">e</option></select></div>
    <input id="spawn-isolate-worktree" type="checkbox"><input id="spawn-delegation" type="checkbox">
    <textarea id="spawn-initial-prompt"></textarea>
    ${actionsHtml}</div>`;
  // 上の断片を 1 つの画面の中へ入れ直す（切り出した断片の閉じ方に左右されないように）。
  const panel = doc.getElementById('new-session-panel') as any;
  for (const node of Array.from(doc.body.childNodes)) if (node !== panel) panel.appendChild(node);
  const el = (id: string) => doc.getElementById(id) as any;
  let defaults: Record<string, unknown> = saved.length ? { [LAUNCH_PRESETS_KEY]: serializeLaunchPresets(saved) } : {};
  const toasts: string[] = [];
  const spawns: string[] = [];
  const agentSessions: unknown[] = [];
  const names: Record<string, any> = {
    newSessionPanel: panel,
    spawnProviderEl: el('spawn-provider'), spawnProviderCombobox: el('spawn-provider-combobox'),
    spawnProviderTrigger: el('spawn-provider-trigger'), spawnProviderTriggerLabel: el('spawn-provider-trigger-label'),
    spawnProviderTriggerIcon: el('spawn-provider-trigger-icon'), spawnProviderList: el('spawn-provider-list'),
    spawnProviderOpen: false, spawnProviderActiveIndex: -1, spawnProviderDragSrc: null, suppressSpawnProviderClickUntil: 0,
    commandMissingProviderIds: new Set(), isAiLaunchProvider: () => true, updateCliMissingNote: () => {},
    spawnSavedSaveBtn: el('spawn-saved-save-btn'), spawnSavedSaveRow: el('spawn-saved-save-row'),
    spawnSavedNameInput: el('spawn-saved-name-input'), spawnSavedSaveConfirm: el('spawn-saved-save-confirm'),
    spawnCwdInput: el('spawn-cwd'), spawnModelInput: el('spawn-model'), spawnInitialPrompt: el('spawn-initial-prompt'),
    spawnSubscriptionSelect: el('spawn-subscription'), spawnSubscriptionRow: el('sub-row'),
    spawnPermissionMode: el('spawn-permission-mode'), spawnPermissionOpts: el('perm-row'),
    spawnIsolateWorktree: el('spawn-isolate-worktree'), spawnDelegation: el('spawn-delegation'),
    spawnEffortSelect: null, spawnOpenCodeFullAllow: null, spawnOpenCodeOpts: null, spawnRemoteAttachSelect: null, spawnRemoteAttachRow: null,
    openedWithPrompt: false, promptFromCaller: false, promptFromSaved: false, promptField: null, EMPTY_PROMPT_FIELD: null, pickedSavedId: '',
    _savedModelValue: '', _modelInputDirty: false,
    clearModelSelectionState: () => {}, syncIsolateWorktreeNote: () => {}, syncPromptMemory: () => {}, syncSpawnProviderFields: () => {}, syncEffortField: () => {},
    setSpawnModelValue: (value: string) => { el('spawn-model').value = value; },
    selectedSubscriptionID: () => el('spawn-subscription').value, selectedEffort: () => '', normalizeLaunchChoice: (v: string) => v,
    refreshCwdInputStatus: async () => {}, updateSpawnLaunchButton: () => {},
    readSpawnDefaults: () => defaults,
    saveSpawnSettings: async (next: Record<string, unknown>) => { defaults = next; },
    apiFetch: async (path: string) => { if (path.includes('spawn')) spawns.push(path); return { ok: false }; },
    acpProviderIds: () => ['agent-x'], providerLongLabel: (id: string) => `Agent ${id}`,
    openAgentSessions: (preset: unknown) => agentSessions.push(preset),
    sortByProviderOrder: (list: unknown[]) => list, saveProviderOrder: () => {}, PROVIDER_ORDER_CHANGED_EVENT: 'provider-order-changed',
    appConfirm: async () => options.confirm ?? true,
    showToast: (message: string) => toasts.push(message),
    t: (key: string, vars?: Record<string, string>) => (vars ? `${key}:${vars.name}` : key),
    providerIconHtml: () => '<i></i>', escapeHtml, uiButtonClass, uiIconHtml,
    spawnProviderEntries, spawnProviderListHtml, SPAWN_PROVIDER_TERMINAL_ITEM_SELECTOR,
    LAUNCH_PRESETS_KEY, cwdBasename, launchPresetSubtitle, makeLaunchPresetId, parseLaunchPresets, removeLaunchPreset,
    sameLaunchSettings, serializeLaunchPresets, suggestLaunchPresetName, upsertLaunchPreset,
  };
  // AI を切り替えると、表示を直し、その AI の前回の値に戻る（本物の change の代役）。
  el('spawn-provider').addEventListener('change', () => {
    ui.updateSpawnProviderIcon();
    el('spawn-permission-mode').value = 'default';
    el('spawn-subscription').value = '';
    el('spawn-isolate-worktree').checked = false;
    el('spawn-delegation').checked = false;
  });
  const ui = runModule(code, window, names, [
    'updateSpawnProviderIcon', 'resetSavedSettings', 'handleSpawnProviderKeydown', 'setSpawnProviderActiveIndex',
    'open: () => openSpawnProviderList()', 'isOpen: () => spawnProviderOpen',
    'openWithPrompt: (text) => { resetSavedSettings(true); spawnInitialPrompt.value = text; promptFromCaller = true; }',
  ]);
  ui.updateSpawnProviderIcon();
  await settle();
  const list = () => el('spawn-provider-list');
  return {
    window, el, ui, toasts, spawns, agentSessions,
    stored: () => parseLaunchPresets(defaults[LAUNCH_PRESETS_KEY]),
    label: () => el('spawn-provider-trigger-label').textContent,
    list,
    saved: () => Array.from(list().querySelectorAll('[data-kind="saved"]')) as any[],
    pick: async (name: string) => {
      if (!ui.isOpen()) ui.open();
      const item = (Array.from(list().querySelectorAll('.spawn-provider-option')) as any[])
        .find((li) => li.querySelector('.spawn-provider-option-label').firstChild.textContent === name);
      item.click();
      await settle();
    },
    edit: (id: string, value: string) => { el(id).value = value; el(id).dispatchEvent(new window.Event('input', { bubbles: true })); },
    key: (id: string, init: Record<string, unknown>) => {
      const event = new window.Event('keydown', { bubbles: true, cancelable: true });
      Object.assign(event, init);
      el(id).dispatchEvent(event);
    },
    values: () => ({
      provider: el('spawn-provider').value, cwd: el('spawn-cwd').value, model: el('spawn-model').value, plan: el('spawn-subscription').value,
      mode: el('spawn-permission-mode').value, worktree: el('spawn-isolate-worktree').checked, prompt: el('spawn-initial-prompt').value,
    }),
  };
}

describe('保存した設定を AI の一覧から使う', () => {
  test('1 件も保存していない人の一覧は、保存を入れる前と同じ', async () => {
    const f = await fixture();
    f.ui.open();
    expect(f.saved()).toHaveLength(0);
    // 見出しは、もとからあるエージェントセッションの 1 つだけ。
    expect(Array.from(f.list().querySelectorAll('.spawn-provider-group')).map((g: any) => g.textContent)).toEqual(['spawn_provider_agent_session_group']);
    expect(f.label()).toBe('Alpha AI');
  });

  test('保存した物が先頭に見出し付きで並び、AI とエージェントセッションが続く', async () => {
    const f = await fixture([DEV, DOCS]);
    f.ui.open();
    const rows = Array.from(f.list().children).map((li: any) => li.classList.contains('spawn-provider-group')
      ? `# ${li.textContent}` : li.querySelector('.spawn-provider-option-label').firstChild.textContent);
    expect(rows).toEqual([
      '# spawn_saved_group', '開発用', '記事を書く',
      '# spawn_saved_ai_group', 'Alpha AI', 'Beta AI', 'Gone AI',
      '# spawn_provider_agent_session_group', 'Agent agent-x',
    ]);
    expect(f.saved()[0].querySelector('.spawn-provider-option-detail').textContent).toBe('Alpha AI · project-a · model-v2 · acceptEdits');
  });

  test('選ぶと欄に中身が入り、一覧が閉じて名前が出る。起動はしない', async () => {
    const f = await fixture([DEV, DOCS]);
    await f.pick('開発用');
    expect(f.values()).toEqual({ provider: 'alpha', cwd: '/work/project-a', model: 'model-v2', plan: 'plan-a', mode: 'acceptEdits', worktree: true, prompt: '' });
    expect(f.label()).toBe('開発用 (Alpha AI)');
    expect(f.ui.isOpen()).toBe(false);
    expect(f.el('spawn-saved-save-btn').hidden).toBe(true);
    expect(f.spawns).toEqual([]);
    expect(f.toasts).toEqual([]);
    f.ui.open();
    expect(f.list().querySelectorAll('.is-selected')).toHaveLength(1);
    expect(f.saved()[0].getAttribute('aria-selected')).toBe('true');
  });

  test('別の保存を選び直すと、前の中身は残らない', async () => {
    const f = await fixture([DEV, DOCS]);
    await f.pick('開発用');
    await f.pick('記事を書く');
    expect(f.values()).toEqual({ provider: 'beta', cwd: '/work/articles', model: '', plan: '', mode: 'default', worktree: false, prompt: '続きを書いて' });
    await f.pick('開発用');
    expect(f.values().prompt).toBe('');
  });

  test('保存した物の後に AI だけを選ぶと、名前が消え、保存から来た指示も残らない', async () => {
    const f = await fixture([DEV, DOCS]);
    await f.pick('記事を書く');
    await f.pick('Alpha AI');
    expect(f.label()).toBe('Alpha AI');
    expect(f.values().prompt).toBe('');
    expect(f.el('spawn-saved-save-btn').hidden).toBe(false);
  });

  test('欄を変えると名前の表示が AI に戻る。変えていない間は戻らない', async () => {
    const f = await fixture([DEV]);
    await f.pick('開発用');
    f.edit('spawn-model', 'model-v2');
    expect(f.label()).toBe('開発用 (Alpha AI)');
    f.edit('spawn-model', 'model-x');
    expect(f.label()).toBe('Alpha AI');
    expect(f.el('spawn-saved-save-btn').hidden).toBe(false);
  });

  test('保存した契約が今は無いとき、黙って別の契約で始めさせない', async () => {
    const f = await fixture([DEV], { plans: ['plan-b'] });
    await f.pick('開発用');
    expect(f.toasts).toEqual(['spawn_saved_partial:開発用']);
    expect(f.label()).toBe('Alpha AI');
    expect(f.values().plan).toBe('');
  });

  test('保存した AI が今は選べないときは、欄に触らず知らせる', async () => {
    const f = await fixture([{ ...DEV, id: 'g', name: '前の AI', provider: 'gone' }]);
    const before = f.values();
    await f.pick('前の AI');
    expect(f.toasts).toEqual(['spawn_saved_provider_unavailable:前の AI']);
    expect(f.values()).toEqual(before);
  });

  test('メモなどが入れた最初の指示は、保存した物を選んでも残す', async () => {
    const f = await fixture([DOCS]);
    f.ui.openWithPrompt('メモの指示');
    await f.pick('記事を書く');
    expect(f.values()).toMatchObject({ provider: 'beta', cwd: '/work/articles', prompt: 'メモの指示' });
    expect(f.label()).toBe('記事を書く (Beta AI)');
  });

  test('選んだだけで閉じて開き直すと、ラベルとモデルを持ち越さない', async () => {
    const f = await fixture([{ ...DEV, label: 'ラベル' }]);
    await f.pick('開発用');
    f.ui.resetSavedSettings(false);
    expect([f.el('spawn-label').value, f.el('spawn-model').value]).toEqual(['', '']);
  });

  test('キーボード: ↓ と Enter で選べ、Delete で消せる。AI の項目では Delete は何もしない', async () => {
    const f = await fixture([DEV, DOCS]);
    f.ui.open();
    f.ui.setSpawnProviderActiveIndex(0);
    f.key('spawn-provider-trigger', { key: 'ArrowDown' });
    f.key('spawn-provider-trigger', { key: 'Enter' });
    await settle();
    expect(f.label()).toBe('記事を書く (Beta AI)');
    f.ui.open();
    f.key('spawn-provider-trigger', { key: 'Delete' });
    await settle();
    expect(f.stored().map((p) => p.id)).toEqual(['dev']);
    f.ui.setSpawnProviderActiveIndex(1);
    f.key('spawn-provider-trigger', { key: 'Delete' });
    await settle();
    expect(f.stored().map((p) => p.id)).toEqual(['dev']);
  });

  test('× は確認してから消し、一覧へ戻る。欄の中身は選ばない。取りやめれば残る', async () => {
    const f = await fixture([DEV, DOCS]);
    const before = f.values();
    f.ui.open();
    f.saved()[0].querySelector('[data-remove-saved]').click();
    await settle();
    expect(f.stored().map((p) => p.id)).toEqual(['docs']);
    expect(f.ui.isOpen()).toBe(true);
    expect(f.saved()).toHaveLength(1);
    expect(f.values()).toEqual(before);
    const g = await fixture([DEV], { confirm: false });
    g.ui.open();
    g.saved()[0].querySelector('[data-remove-saved]').click();
    await settle();
    expect(g.stored()).toHaveLength(1);
  });

  test('エージェントセッションの AI は、今までどおり別の画面を開く', async () => {
    const f = await fixture([DEV]);
    await f.pick('Agent agent-x');
    expect(f.agentSessions).toEqual([{ provider: 'agent-x', cwd: '/work/start' }]);
  });
});

describe('設定を保存する', () => {
  test('名前を付けて保存すると一覧に入り、名前が出る。起動はしない', async () => {
    const f = await fixture();
    f.el('spawn-saved-save-btn').click();
    expect(f.el('spawn-saved-save-row').hidden).toBe(false);
    expect(f.el('spawn-saved-name-input').value).toBe('Alpha AI · start');
    f.el('spawn-saved-name-input').value = '開発用';
    f.el('spawn-saved-save-confirm').click();
    await settle();
    expect(f.stored().map((p) => [p.name, p.provider, p.cwd])).toEqual([['開発用', 'alpha', '/work/start']]);
    expect(f.el('spawn-saved-save-row').hidden).toBe(true);
    expect(f.label()).toBe('開発用 (Alpha AI)');
    expect(f.spawns).toEqual([]);
    f.ui.open();
    expect(f.saved()).toHaveLength(1);
  });

  test('変換を確定する Enter では保存しない。ふつうの Enter で保存し、Esc・外側・もう一度押すで閉じる', async () => {
    const f = await fixture();
    const row = () => f.el('spawn-saved-save-row').hidden;
    f.el('spawn-saved-save-btn').click();
    f.key('spawn-saved-name-input', { key: 'Enter', isComposing: true });
    f.key('spawn-saved-name-input', { key: 'Enter', keyCode: 229 });
    await settle();
    expect(f.stored()).toEqual([]);
    f.key('spawn-saved-name-input', { key: 'Escape' });
    expect(row()).toBe(true);
    f.el('spawn-saved-save-btn').click();
    f.el('spawn-cwd').dispatchEvent(new f.window.Event('mousedown', { bubbles: true }));
    expect(row()).toBe(true);
    f.el('spawn-saved-save-btn').click();
    f.el('spawn-saved-save-btn').click();
    expect(row()).toBe(true);
    f.el('spawn-saved-save-btn').click();
    f.key('spawn-saved-name-input', { key: 'Enter' });
    await settle();
    expect(f.stored()).toHaveLength(1);
  });

  test('同じ AI・同じフォルダで続けて保存しても前の物は消えず、同じ名前のときだけ置き換える', async () => {
    const f = await fixture();
    const save = async (name?: string) => {
      f.el('spawn-saved-save-btn').click();
      if (name) f.el('spawn-saved-name-input').value = name;
      f.key('spawn-saved-name-input', { key: 'Enter' });
      await settle();
    };
    await save();
    f.edit('spawn-model', 'model-b');
    await save();
    expect(f.stored().map((p) => p.name).sort()).toEqual(['Alpha AI · start', 'Alpha AI · start 2']);
    f.edit('spawn-model', 'model-c');
    await save('alpha ai · START');
    expect(f.stored()).toHaveLength(2);
    expect(f.stored().find((p) => p.name === 'alpha ai · START')?.model).toBe('model-c');
    expect(f.toasts.at(-1)).toBe('spawn_saved_replaced:alpha ai · START');
  });
});

describe('部品', () => {
  test('名前と中身は文字として出す（HTML にしない）', () => {
    const entries = spawnProviderEntries([{ value: 'alpha', label: 'Alpha' }], [], [{ value: 'x', label: '<img src=x onerror=alert(1)>', detail: '<b>' }]);
    const out = spawnProviderListHtml(entries, {
      selectedValue: 'alpha', activeIndex: -1, missing: () => false, iconHtml: () => '', escapeHtml, t: (k) => k,
      remove: { className: 'r', iconHtml: '', label: (name) => `remove "${name}"` },
    });
    expect(out).not.toContain('<img');
    expect(out).not.toContain('<b>');
    expect(out).toContain('aria-label="remove &quot;&lt;img');
  });

  test('保存した物は並べ替え（ドラッグ）の対象にしない', async () => {
    const f = await fixture([DEV]);
    f.ui.open();
    expect((Array.from(f.list().querySelectorAll(SPAWN_PROVIDER_TERMINAL_ITEM_SELECTOR)) as any[]).map((li) => li.dataset.value)).toEqual(['alpha', 'beta', 'gone']);
  });

  test('保存の id が AI の id と同じでも、取り違えない', () => {
    const entries = spawnProviderEntries([{ value: 'alpha', label: 'Alpha' }], [], [{ value: 'alpha', label: '保存', detail: '' }]);
    expect(entries.map((e) => [e.kind, e.label])).toEqual([['saved', '保存'], ['terminal', 'Alpha']]);
  });

  test('sameLaunchSettings は名前と id を見ず、中身だけを比べる', () => {
    expect(sameLaunchSettings(DEV, { ...DEV, id: 'other', name: '別の名前' })).toBe(true);
    expect(sameLaunchSettings(DEV, { ...DEV, model: 'x' })).toBe(false);
    expect(sameLaunchSettings(DOCS, { ...DOCS, initial_prompt: '別' })).toBe(false);
    expect(sameLaunchSettings(DOCS, { ...DOCS, initial_prompt: '別' }, true)).toBe(true);
  });

  test.each(['ja', 'en', 'vi'])('%s の文言がそろい、前の文言は残っていない', (lang) => {
    const dict = JSON.parse(readFileSync(new URL(`../src/i18n/${lang}.json`, import.meta.url), 'utf8')) as Record<string, string>;
    const entriesSource = readSource('../src/app/spawn-provider-entries.ts');
    const used = new Set(Array.from((source + entriesSource + html).matchAll(/['"](spawn_saved_[a-z_]+)['"]/g)).map((m) => m[1]));
    expect(used.size).toBe(15);
    for (const key of used) expect(dict[key], key).toBeTruthy();
    expect(Object.keys(dict).filter((k) => k.startsWith('spawn_saved_')).sort()).toEqual([...used].sort());
    expect(Object.keys(dict).filter((k) => /^spawn_presets_|^spawn_preset_(choose|empty|save|name|cwd|saved|replaced|remove|delete|provider)/.test(k))).toEqual([]);
  });
});
