import { afterEach, describe, expect, test } from 'bun:test';
import * as store from '../src/app/spawn-confirm-store';
import { hasInvisible, visibleHtml } from '../src/app/visible-text';
import { domWindow, fakeClock, moduleBody, readSource, runModule, settle } from './dom-harness';

// 子の起動と relay の確認（app/spawn-confirm.ts）を happy-dom の中で動かす。import の木が大きいので、
// 保留のストア（spawn-confirm-store.ts）は本物を使い、ほかの依存は代役にする。
const code = moduleBody(readSource('../src/app/spawn-confirm.ts'));
const escapeHtml = (s: unknown) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const ACK = 'a'.repeat(64);

const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => {
  for (const w of windows.splice(0)) await w.happyDOM.close();
});

let seq = 0;
function data(value: unknown): string {
  return Buffer.from(JSON.stringify(value), 'utf8').toString('base64');
}

function fixture() {
  const window = domWindow();
  windows.push(window);
  const clock = fakeClock();
  const parentId = 700 + (seq += 1);
  const sessions = new Map<number, unknown>([[parentId, { id: parentId, cwd: 'C:\\work\\sample', project_id: 'C:\\work\\sample', branch: 'main', label: 'parent' }]]);
  const calls: Array<{ path: string; body: any }> = [];
  const names: Record<string, unknown> = {
    ...clock.api,
    ...store,
    t: (key: string, vars?: Record<string, unknown>) => (vars ? `${key}:${JSON.stringify(vars)}` : key),
    confirmationLabels: () => ({ accept: 'accept', decline: 'decline' }),
    apiFetch: async (path: string, init?: { body?: string }) => {
      calls.push({ path, body: init?.body ? JSON.parse(init.body) : null });
      return { ok: true, status: 200, clone() { return this; }, json: async () => ({}) };
    },
    escapeHtml,
    token: '',
    hasInvisible,
    visibleHtml,
    fillModelDatalist: () => {},
    getCachedSpawnModelGroups: () => [],
    isModelCompatibleWithProvider: () => true,
    loadSpawnModelGroups: async () => {},
    activeSessionId: parentId,
    sessions,
    providerIconHtml: () => '',
    loadProviderSummaries: async () => null,
    loadSubscriptions: async () => {},
    selectableProfiles: () => [],
    orchestrationCliOptions: () => [{ value: 'codex', label: 'Codex' }],
    ORCHESTRATION_ROLE_DEFS: [],
  };
  const ui = runModule(code, window, names, ['openNextSpawnConfirmationFor']);
  const open = async (message: Record<string, unknown>) => {
    const id = `confirm-${parentId}-${seq}`;
    store.noteSpawnConfirmationRequested({ spawn_confirmation_id: id, session_id: parentId, provider: 'codex', ...message });
    ui.openNextSpawnConfirmationFor(parentId);
    await settle();
    const dialog = window.document.querySelector(`[data-spawn-confirmation-id="${id}"]`) as HTMLDialogElement | null;
    if (!dialog) throw new Error('dialog missing');
    return { id, dialog };
  };
  return { window, clock, calls, open };
}

function relayData(roles: unknown[], ack = ACK) {
  return data({ relay_roles: roles, relay_plan_ack: ack });
}

describe('relay の確認', () => {
  test('役の表を出し、全許可の行を目立たせ、見えない文字を U+ の形で見せる', async () => {
    const f = fixture();
    const { dialog } = await f.open({
      role: 'relay',
      data: relayData([
        { role: 'impl', provider: 'codex', tier: 'bounded', folder: 'C:\\work\\sample\\wt-impl', runs_in: 'new worktree' },
        { role: 'review', provider: 'claude', tier: 'full', folder: 'C:\\work\\evil\u202Etxt.exe', dangerous: true },
      ]),
    });
    expect(dialog.open).toBe(true);
    const rows = Array.from(dialog.querySelectorAll('.spawn-confirm-relay-roles tbody tr'));
    expect(rows).toHaveLength(2);
    expect(rows[1].classList.contains('spawn-confirm-relay-danger')).toBe(true);
    expect(rows[1].querySelector('.spawn-confirm-relay-danger-mark')?.textContent).toBe('spawn_confirm_relay_danger');
    expect(rows[1].textContent).toContain('C:\\work\\evil⟦U+202E⟧txt.exe');
    expect(dialog.innerHTML).not.toContain('\u202E');
    expect(rows[0].querySelector('.spawn-confirm-relay-runs-in')?.textContent).toBe('new worktree');
    // 子 1 つ分の欄（CLI・指示文）は relay では出さない。
    expect((dialog.querySelector('.spawn-confirm-fields') as HTMLElement).hidden).toBe(true);
    expect((dialog.querySelector('[data-action="approve"]') as HTMLButtonElement).disabled).toBe(false);
  });

  test('役の一覧か指紋を読めないときは、承認を押せず拒否だけができる', async () => {
    const f = fixture();
    const { dialog } = await f.open({ role: 'relay', data: relayData([{ role: 'impl', provider: 'codex', tier: 'full', folder: 'x' }], 'not-a-fingerprint') });
    expect((dialog.querySelector('[data-action="approve"]') as HTMLButtonElement).disabled).toBe(true);
    expect((dialog.querySelector('[data-action="refuse"]') as HTMLButtonElement).disabled).toBe(false);
    expect(dialog.querySelector('.spawn-confirm-status.is-error')?.textContent).toBe('spawn_confirm_relay_unreadable');
    expect(dialog.querySelector('.spawn-confirm-relay-roles')).toBeNull();
  });

  test('Hub が時間切れで引き下げたら、その旨を出して自分で閉じる', async () => {
    const f = fixture();
    const { id, dialog } = await f.open({ role: 'relay', data: relayData([{ role: 'impl', provider: 'codex', tier: 'bounded', folder: 'x' }]) });
    store.closeSpawnConfirmation({ spawn_confirmation_id: id, reason: 'timed_out' });
    await settle();
    expect(dialog.querySelector('[data-spawn-confirm-status]')?.textContent).toBe('spawn_confirm_result_timed_out');
    expect(dialog.isConnected).toBe(true);
    await f.clock.advance(1_600);
    expect(dialog.isConnected).toBe(false);
    expect(f.calls.filter((c) => c.path.includes('spawn-confirm'))).toEqual([]);
  });
});

describe('子の起動の確認', () => {
  test('指示文・作業フォルダの見えない文字を U+ の形で見せ、送るモデル名は変えない', async () => {
    const f = fixture();
    const { dialog } = await f.open({
      role: 'impl',
      cwd: 'C:\\work\\a\u2066b',
      model: 'gpt\u200B-5',
      initial_prompt: 'delete \u202Eexe.txt',
    });
    expect(dialog.querySelector('.spawn-confirm-prompt')?.textContent).toBe('delete ⟦U+202E⟧exe.txt');
    expect(dialog.querySelector('dd.spawn-confirm-path')?.textContent).toBe('C:\\work\\a⟦U+2066⟧b');
    expect(dialog.querySelector('.spawn-confirm-invisible-note code')?.textContent).toBe('gpt⟦U+200B⟧-5');
    expect((dialog.querySelector('[name=model]') as HTMLInputElement).value).toBe('gpt\u200B-5');
    expect(dialog.innerHTML).not.toMatch(/[\u202E\u2066]/);
  });

  test('見えない文字の無いモデル名には注記を出さない', async () => {
    const f = fixture();
    const { dialog } = await f.open({ role: 'impl', model: 'gpt-5', initial_prompt: 'hello' });
    expect(dialog.querySelector('.spawn-confirm-invisible-note')).toBeNull();
    expect(dialog.querySelector('.spawn-confirm-prompt')?.textContent).toBe('hello');
  });
});

describe('子の起動の確認: 動く場所（F3 の 5）', () => {
  test('新しい worktree を作るなら、どのリポジトリのものかを出す', async () => {
    const f = fixture();
    const { dialog } = await f.open({
      role: 'impl',
      initial_prompt: 'x',
      data: data({ runs_in: { kind: 'worktree', folder: 'C:\\work\\sample\\sub', repository: 'C:\\work\\sample', reason: '' } }),
    });
    const runsIn = dialog.querySelector('[data-spawn-confirm-runs-in]');
    expect(runsIn?.textContent).toContain('spawn_confirm_runs_in_worktree');
    expect(runsIn?.querySelector('code')?.textContent).toBe('C:\\work\\sample');
  });

  test('フォルダのまま動くときは、その理由を出す。古い Hub（欄なし）では行を出さない', async () => {
    for (const [reason, key] of [['same_tree', 'spawn_confirm_runs_in_same_tree'], ['disabled', 'spawn_confirm_runs_in_disabled'], ['not_git', 'spawn_confirm_runs_in_not_git']]) {
      const f = fixture();
      const { dialog } = await f.open({ role: 'impl', initial_prompt: 'x', data: data({ runs_in: { kind: 'folder', folder: 'x', repository: '', reason } }) });
      expect(dialog.querySelector('[data-spawn-confirm-runs-in]')?.textContent).toBe(key);
    }
    const f = fixture();
    const { dialog } = await f.open({ role: 'impl', initial_prompt: 'x' });
    expect(dialog.querySelector('[data-spawn-confirm-runs-in]')).toBeNull();
  });

  test('読めない欄は無視する', () => {
    expect(store.runsInFromMessageData(data({ runs_in: { kind: 'elsewhere' } }))).toBeNull();
    expect(store.runsInFromMessageData('not base64 json')).toBeNull();
    expect(store.runsInFromMessageData(data({ runs_in: { kind: 'folder', reason: 'made-up', folder: 'x' } }))?.reason).toBe('');
  });
});
