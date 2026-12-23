import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import {
  acpProviderIds,
  cacheProviderDeclarations,
  clearProviderDeclarations,
  providerLongLabel,
} from '../src/app/provider-declarations';
import { BUILTIN_DECLARATIONS_SEED } from '../src/app/provider-declarations-seed';
import { liveOrder, waitingSessions } from '../src/app/agent-session-model';
import { orchestrationCliOptions } from '../src/app/orchestration-roles';
import { registeredChildProviderChoices } from '../src/app/spawn-confirm-store';
import {
  SPAWN_PROVIDER_AGENT_GROUP_ID,
  SPAWN_PROVIDER_TERMINAL_ITEM_SELECTOR,
  spawnProviderEntries,
  spawnProviderListHtml,
  type SpawnProviderListView,
} from '../src/app/spawn-provider-entries';
import { domWindow, moduleBody, readSource, runModule, settle } from './dom-harness';

// many-ai-cli#59: ACP の AI CLI を「＋新しいセッション」の一覧からも始められるようにする。
// 一覧に区切りと印を付けて並べ、選ぶと端末を起動せずに「エージェントセッション」の画面を、その AI を
// 選んだ状態で開く。ACP の AI が無い Hub の一覧は今と同じ。自動の経路（子・定期実行）は ACP を外したまま。
// 値はすべて合成（id・フォルダは例示用）。

const BUILTIN_IDS = ['claude', 'codex', 'copilot', 'cursor-agent', 'opencode', 'grok', 'command-code'];
const ACP = {
  id: 'synthetic-acp',
  display_name: 'Synthetic Agent (ACP)',
  enabled: true,
  builtin: false,
  connection: 'acp',
  presentation: { letter: 'S' },
};
const ACP_OFF = { ...ACP, id: 'synthetic-acp-off', display_name: 'Disabled Agent (ACP)', enabled: false };
const TERMINAL = { id: 'synthetic-cli', display_name: 'Synthetic CLI', enabled: true, builtin: false, connection: 'pty' };

const escapeHtml = (s: unknown) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const terminalChoices = [
  { value: 'claude', label: 'Claude Code' },
  { value: 'codex', label: 'Codex CLI' },
  { value: 'shell', label: 'Shell' },
  { value: '__add-ai-provider__', label: '+ Add AI CLI…' },
];

function view(over: Partial<SpawnProviderListView> = {}): SpawnProviderListView {
  return {
    selectedValue: 'claude',
    activeIndex: -1,
    missing: () => false,
    iconHtml: (value) => `<i data-icon="${value}"></i>`,
    escapeHtml,
    t: (key) => `[${key}]`,
    ...over,
  };
}

// 変更前の spawn-panel.ts の renderSpawnProviderOptions が作っていた HTML（写し）。ACP の AI が無いときに
// 一覧が今と同じであることを、この写しとの一致で確かめる。
function legacyHtml(options: { value: string; label: string }[], v: SpawnProviderListView): string {
  return options.map((opt, index) => ({ ...opt, id: `spawn-provider-option-${index}` })).map((opt, index) => {
    const selected = opt.value === v.selectedValue;
    const active = index === v.activeIndex;
    const missing = v.missing(opt.value);
    const missingBadge = missing
      ? `<span class="spawn-provider-option-missing">${escapeHtml(v.t('spawn_cli_missing_badge'))}</span>`
      : '';
    return (
      `<li id="${opt.id}" class="spawn-provider-option${selected ? ' is-selected' : ''}${active ? ' is-active' : ''}${missing ? ' is-missing' : ''}" ` +
      `role="option" aria-selected="${selected ? 'true' : 'false'}" data-value="${escapeHtml(opt.value)}" draggable="true" tabindex="-1">` +
      `<span class="spawn-provider-option-icon" aria-hidden="true">${v.iconHtml(opt.value)}</span>` +
      `<span class="spawn-provider-option-label">${escapeHtml(opt.label)}</span>` +
      missingBadge +
      `<span class="spawn-provider-option-check" aria-hidden="true">${selected ? '✓' : ''}</span>` +
      `</li>`
    );
  }).join('');
}

const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => {
  clearProviderDeclarations();
  for (const w of windows.splice(0)) await w.happyDOM.close();
});

function parseList(html: string) {
  const window = domWindow();
  windows.push(window);
  window.document.body.innerHTML = `<ul id="spawn-provider-list" role="listbox">${html}</ul>`;
  return window.document.getElementById('spawn-provider-list')!;
}

function agentSessionChoices() {
  return acpProviderIds().map((id) => ({ value: id, label: providerLongLabel(id) }));
}

describe('the + New Session list with an ACP provider', () => {
  beforeEach(() => cacheProviderDeclarations([...BUILTIN_DECLARATIONS_SEED, TERMINAL, ACP, ACP_OFF]));

  test('only enabled ACP providers are offered, with the same names as the Agent sessions screen', () => {
    expect(acpProviderIds()).toEqual(['synthetic-acp']);
    expect(agentSessionChoices()).toEqual([{ value: 'synthetic-acp', label: 'Synthetic Agent (ACP)' }]);
  });

  test('ACP entries come after the terminal AIs, behind a labelled separator, and are marked', () => {
    const entries = spawnProviderEntries(terminalChoices, agentSessionChoices());
    expect(entries.map((entry) => [entry.value, entry.kind])).toEqual([
      ['claude', 'terminal'], ['codex', 'terminal'], ['shell', 'terminal'], ['__add-ai-provider__', 'terminal'],
      ['synthetic-acp', 'agent-session'],
    ]);
    const list = parseList(spawnProviderListHtml(entries, view({ activeIndex: 4, missing: (value) => value === 'synthetic-acp' })));
    const children = Array.from(list.children);
    // 端末の AI 4 件 → 区切り → ACP の AI 1 件。
    expect(children.map((child) => child.className.split(' ')[0])).toEqual([
      'spawn-provider-option', 'spawn-provider-option', 'spawn-provider-option', 'spawn-provider-option',
      'spawn-provider-group', 'spawn-provider-option',
    ]);
    const group = children[4];
    expect(group.id).toBe(SPAWN_PROVIDER_AGENT_GROUP_ID);
    expect(group.getAttribute('role')).toBe('presentation');
    expect(group.textContent).toBe('[spawn_provider_agent_session_group]');
    const acp = children[5] as HTMLElement;
    expect(acp.dataset.kind).toBe('agent-session');
    expect(acp.dataset.value).toBe('synthetic-acp');
    expect(acp.getAttribute('role')).toBe('option');
    expect(acp.getAttribute('aria-describedby')).toBe(SPAWN_PROVIDER_AGENT_GROUP_ID);
    expect(acp.getAttribute('aria-selected')).toBe('false');
    expect(acp.getAttribute('draggable')).toBe('false');
    expect(acp.classList.contains('spawn-provider-option--agent-session')).toBe(true);
    expect(acp.classList.contains('is-active')).toBe(true);
    expect(acp.querySelector('.spawn-provider-option-label')?.textContent).toBe('Synthetic Agent (ACP)');
    expect(acp.querySelector('.spawn-provider-option-opens')?.textContent).toBe('↗');
    // PATH に無ければ、端末の AI と同じ「未検出」の印。起動できる・ログイン済みとは言わない。
    expect(acp.querySelector('.spawn-provider-option-missing')?.textContent).toBe('[spawn_cli_missing_badge]');
    // keyboard: the active descendant ids stay contiguous over all options (the separator has none in the list).
    expect(entries.map((entry) => entry.id)).toEqual([0, 1, 2, 3, 4].map((i) => `spawn-provider-option-${i}`));
  });

  test('ACP entries are never selected and are not reordered or saved with the terminal order', () => {
    const entries = spawnProviderEntries(terminalChoices, agentSessionChoices());
    const list = parseList(spawnProviderListHtml(entries, view({ selectedValue: 'synthetic-acp' })));
    expect(list.querySelectorAll('.is-selected')).toHaveLength(0);
    const draggable = Array.from(list.querySelectorAll<HTMLElement>(SPAWN_PROVIDER_TERMINAL_ITEM_SELECTOR)).map((item) => item.dataset.value);
    expect(draggable).toEqual(['claude', 'codex', 'shell', '__add-ai-provider__']);
  });

  test('an ACP id that is also a terminal option, an empty id and a repeat are dropped', () => {
    const entries = spawnProviderEntries(terminalChoices, [
      { value: 'codex', label: 'Codex over ACP' },
      { value: '', label: 'empty' },
      { value: 'synthetic-acp', label: 'A' },
      { value: 'synthetic-acp', label: 'A again' },
    ]);
    expect(entries.filter((entry) => entry.kind === 'agent-session').map((entry) => entry.value)).toEqual(['synthetic-acp']);
    expect(entries.filter((entry) => entry.value === 'codex')).toHaveLength(1);
  });
});

describe('the + New Session list without an ACP provider', () => {
  beforeEach(() => cacheProviderDeclarations([...BUILTIN_DECLARATIONS_SEED, TERMINAL, ACP_OFF]));

  test('is the same HTML as before the change (no separator, no extra item)', () => {
    expect(acpProviderIds()).toEqual([]);
    const entries = spawnProviderEntries(terminalChoices, agentSessionChoices());
    expect(entries.every((entry) => entry.kind === 'terminal')).toBe(true);
    for (const v of [
      view(),
      view({ selectedValue: 'codex', activeIndex: 2 }),
      view({ missing: (value) => value === 'claude' }),
    ]) {
      const html = spawnProviderListHtml(entries, v);
      expect(html).toBe(legacyHtml(terminalChoices, v));
      expect(html).not.toContain('spawn-provider-group');
      expect(html).not.toContain('data-kind');
    }
  });
});

// spawn-panel.ts の「項目を選んだとき」をそのまま取り出して動かす（DOM と他の関数は代役）。
describe('choosing an entry in the spawn panel', () => {
  const source = readFileSync(new URL('../src/app/spawn-panel.ts', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const start = source.indexOf('  function chooseSpawnProviderEntry(');
  const end = source.indexOf('\n  }\n', start) + 4;
  const compiled = new Bun.Transpiler({ loader: 'ts' }).transformSync(source.slice(start, end));

  function run(entry: { value?: string; kind?: string }, cwd = '  /repos/example  ') {
    const calls: string[] = [];
    let opened: unknown = null;
    let selectValue = 'claude';
    const ctx: Record<string, any> = {
      spawnCwdInput: { value: cwd },
      spawnProviderEl: { get value() { return selectValue; }, set value(next: string) { selectValue = next; calls.push(`select=${next}`); } },
      closeSpawnProviderList: (focus: boolean) => calls.push(`close:${focus}`),
      openAgentSessions: (preset: unknown) => { opened = preset; calls.push('openAgentSessions'); },
      selectSpawnProviderValue: (value: string) => calls.push(`selectSpawnProviderValue:${value}`),
      spawnSession: () => calls.push('spawnSession'),
      apiFetch: (path: string) => calls.push(`apiFetch:${path}`),
    };
    runInNewContext(`${compiled}\nglobalThis.choose = chooseSpawnProviderEntry;`, ctx);
    ctx.choose(entry);
    return { calls, opened, selectValue };
  }

  test('an ACP entry opens Agent sessions with it preselected and starts no terminal', () => {
    expect(start).toBeGreaterThan(0);
    const result = run({ value: 'synthetic-acp', kind: 'agent-session' });
    expect(result.opened).toEqual({ provider: 'synthetic-acp', cwd: '/repos/example' });
    expect(result.calls).toEqual(['close:true', 'openAgentSessions']);
    // 起動の対象（<select>）は変わらず、起動の要求も出ていない。
    expect(result.selectValue).toBe('claude');
  });

  test('a terminal entry is selected as before', () => {
    const result = run({ value: 'codex', kind: undefined });
    expect(result.calls).toEqual(['selectSpawnProviderValue:codex']);
    expect(result.opened).toBeNull();
  });

  test('the click and the Enter key both go through it', () => {
    const clickStart = source.indexOf("spawnProviderList.addEventListener('click'");
    expect(source.slice(clickStart, source.indexOf('\n    });', clickStart))).toContain('chooseSpawnProviderEntry({ value: item.dataset.value, kind: item.dataset.kind })');
    const keyStart = source.indexOf('  function handleSpawnProviderKeydown(');
    expect(source.slice(keyStart, source.indexOf("if (e.key === 'ArrowDown')", keyStart))).toContain('if (opt) chooseSpawnProviderEntry(opt);');
  });
});

// 「エージェントセッション」の画面（agent-session.ts）を happy-dom の中で動かす。
describe('the Agent sessions screen opened from the list', () => {
  const code = moduleBody(readSource('../src/app/agent-session.ts'));

  function fixture(ids = ['synthetic-acp-a', 'synthetic-acp-b']) {
    const window = domWindow();
    windows.push(window);
    const requests: Array<{ path: string; method: string }> = [];
    const listeners: Array<() => void> = [];
    const names: Record<string, unknown> = {
      t: (key: string) => key,
      uiButtonClass: () => 'ui-button',
      apiFetch: async (path: string, init?: { method?: string }) => {
        requests.push({ path, method: init?.method || 'GET' });
        return { ok: true, status: 200, json: async () => ({ sessions: [], saved: [] }) };
      },
      activeSessionId: 7,
      sessions: new Map([[7, { id: 7, cwd: '/repos/active' }]]),
      acpProviderIds: () => ids,
      onProviderDeclarationsChanged: (listener: () => void) => { listeners.push(listener); return () => {}; },
      providerLongLabel: (id: string) => `Label ${id}`,
      applyEventsResponse: () => ({}),
      diffLines: () => [],
      emptyState: () => ({ items: [], pending: [], phase: 'idle', lastSeq: 0 }),
      permissionAnswer: () => ({}),
      liveOrder,
      waitingSessions,
      // 許可を待つ会話の数の数え直し（30 秒ごと）は、この試験では進めない。
      setInterval: () => 0,
      queueMicrotask,
    };
    const ui = runModule(code, window, names, ['openAgentSessions']);
    const form = () => window.document.querySelector('#agent-session-dialog form.agent-session-start') as HTMLFormElement;
    return { window, ui, requests, listeners, form };
  }

  test('the chosen AI and the folder from the spawn form are filled in; nothing is started', async () => {
    const f = fixture();
    f.ui.openAgentSessions({ provider: 'synthetic-acp-b', cwd: '/repos/example' });
    await settle();
    const dialog = f.window.document.getElementById('agent-session-dialog') as HTMLDialogElement;
    expect(dialog.open).toBe(true);
    const select = f.form().querySelector('select[name="provider"]') as HTMLSelectElement;
    expect(Array.from(select.options).map((option) => option.value)).toEqual(['synthetic-acp-a', 'synthetic-acp-b']);
    expect(select.value).toBe('synthetic-acp-b');
    expect((f.form().querySelector('input[name="cwd"]') as HTMLInputElement).value).toBe('/repos/example');
    // 一覧の読み込みと、許可を待つ会話の数の読み込みだけ。開始（POST）も、端末の起動も無い。
    expect(f.requests).toEqual([
      { path: '/api/acp/sessions', method: 'GET' },
      { path: '/api/acp/sessions?saved=0', method: 'GET' },
    ]);
    // 宣言が届き直して欄を作り直しても、選んだ AI のまま。
    f.listeners.forEach((listener) => listener());
    expect(select.value).toBe('synthetic-acp-b');
  });

  test('a person changing the AI wins over the preset when the list is rebuilt', async () => {
    const f = fixture();
    f.ui.openAgentSessions({ provider: 'synthetic-acp-b' });
    await settle();
    const select = f.form().querySelector('select[name="provider"]') as HTMLSelectElement;
    select.value = 'synthetic-acp-a';
    select.dispatchEvent(new f.window.Event('change'));
    f.listeners.forEach((listener) => listener());
    expect(select.value).toBe('synthetic-acp-a');
  });

  test('opened without a preset (the sidebar button) it behaves as before', async () => {
    const f = fixture();
    f.ui.openAgentSessions();
    await settle();
    const select = f.form().querySelector('select[name="provider"]') as HTMLSelectElement;
    expect(select.value).toBe('synthetic-acp-a');
    expect((f.form().querySelector('input[name="cwd"]') as HTMLInputElement).value).toBe('/repos/active');
  });
});

describe('automatic paths still leave ACP out', () => {
  beforeEach(() => cacheProviderDeclarations([...BUILTIN_DECLARATIONS_SEED, TERMINAL, ACP]));

  test('the orchestration role list and the child picker never offer an ACP provider', () => {
    expect(orchestrationCliOptions().map((option) => option.value)).toEqual(['', ...BUILTIN_IDS]);
    const children = registeredChildProviderChoices([
      { id: 'synthetic-cli', display_name: 'Synthetic CLI' },
      { id: 'synthetic-acp', display_name: 'Synthetic Agent (ACP)' },
    ]).map((choice) => choice.value);
    expect(children).toEqual(['synthetic-cli']);
  });
});

describe('the separator text ships in every UI language', () => {
  test.each(['ja', 'en', 'vi'])('%s', (lang) => {
    const dict = JSON.parse(readFileSync(new URL(`../src/i18n/${lang}.json`, import.meta.url), 'utf8')) as Record<string, string>;
    expect(typeof dict.spawn_provider_agent_session_group).toBe('string');
    expect(dict.spawn_provider_agent_session_group.length).toBeGreaterThan(0);
  });
});
