import { afterEach, describe, expect, test } from 'bun:test';
import { decisionResultKey, dueForDisplay, expiryDelayMs, nextDueConfirmation, parsePending, showInvisible } from '../src/app/provider-confirm-model';
import { uiButtonClass, uiModalClass } from '../src/app/ui-components';
import { visibleHtml } from '../src/app/visible-text';
import { domWindow, fakeClock, moduleBody, readSource, runModule, settle } from './dom-harness';

// provider の確認（app/provider-confirm.ts）を happy-dom の中で動かす。Hub の応答は代役。
const code = moduleBody(readSource('../src/app/provider-confirm.ts'));
const escapeHtml = (s: unknown) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');

function summary(id: string, extra: Record<string, unknown> = {}) {
  return {
    kind: 'add', id, display_name: `Name ${id}`, command: `${id}-bin`, human_only: false, dangerous: false,
    fields: [{ path: 'launch.args', group: 'args', items: [{ text: '--safe', dangerous: false }] }],
    ...extra,
  };
}

const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => {
  for (const w of windows.splice(0)) await w.happyDOM.close();
});

function fixture(pending: Array<{ id: string; expires_in_seconds?: number; summary: unknown }>) {
  const window = domWindow();
  windows.push(window);
  window.document.body.innerHTML = '<div id="model-picker-overlay" class="aac-wheel-overlay" hidden></div>';
  const clock = fakeClock();
  const list = pending.map((p) => ({ expires_in_seconds: 120, ...p, created: clock.now }));
  const calls: Array<{ path: string; method: string }> = [];
  const toasts: string[] = [];
  const answers = new Map<string, number>();
  const apiFetch = async (path: string, init?: { method?: string }) => {
    const method = init?.method || 'GET';
    calls.push({ path, method });
    if (method === 'GET') {
      // Hub と同じく、残りの秒数は時計から出し、時間切れの依頼は一覧から外す。
      const live = list
        .map((p) => ({ ...p, expires_in_seconds: Math.floor(p.expires_in_seconds - (clock.now - p.created) / 1000) }))
        .filter((p) => p.expires_in_seconds >= 0);
      return { ok: true, status: 200, json: async () => ({ pending: live }) };
    }
    const match = /\/api\/providers\/confirmations\/([^/]+)\/(approve|deny)$/.exec(path);
    const id = match ? decodeURIComponent(match[1]) : '';
    const index = list.findIndex((p) => p.id === id);
    if (index < 0) return { ok: false, status: 404, json: async () => ({ error: 'not_found' }) };
    list.splice(index, 1);
    const status = answers.get(id) ?? 201;
    return { ok: true, status: 200, json: async () => (match?.[2] === 'approve' ? { status } : {}) };
  };
  const ui = runModule(code, window, {
    ...clock.api,
    t: (key: string, vars?: Record<string, string>) => (vars ? `${key}:${JSON.stringify(vars)}` : key),
    apiFetch,
    escapeHtml,
    showToast: (text: string) => { toasts.push(text); },
    uiButtonClass,
    uiModalClass,
    decisionResultKey,
    dueForDisplay,
    showInvisible,
    expiryDelayMs,
    nextDueConfirmation,
    parsePending,
    visibleHtml,
  }, ['checkProviderConfirmations']);
  const document = window.document;
  const overlay = document.getElementById('model-picker-overlay')!;
  const posts = () => calls.filter((c) => c.method === 'POST').map((c) => c.path);
  const dialogId = () => overlay.querySelector('.provider-confirm-dialog code')?.textContent ?? null;
  const press = (key: string) => document.dispatchEvent(new window.KeyboardEvent('keydown', { key, bubbles: true }));
  const click = async (selector: string) => {
    (overlay.querySelector(selector) as HTMLElement).click();
    await settle();
  };
  return { window, document, overlay, clock, list, calls, posts, toasts, answers, dialogId, press, click, check: async () => { await ui.checkProviderConfirmations(); await settle(); } };
}

describe('provider の確認の画面', () => {
  test('見えない文字は U+ の形で見え、危険の帯が出て、最初のフォーカスは拒否', async () => {
    const f = fixture([{ id: 'p1', summary: summary('evil‮gnp.exe', { dangerous: true, command: 'run​me' }) }]);
    const pending = f.check();
    await settle();
    expect(f.overlay.hidden).toBe(false);
    const text = f.overlay.textContent ?? '';
    expect(text).toContain('evil⟦U+202E⟧gnp.exe');
    expect(text).not.toContain('‮');
    expect(f.overlay.innerHTML).not.toContain('​');
    expect(f.overlay.querySelector('.provider-confirm-banner')).not.toBeNull();
    expect(f.document.activeElement?.id).toBe('provider-confirm-deny');
    await f.click('#provider-confirm-later');
    await pending;
  });

  test('「あとで決める」と Esc は何も送らず、枠を片づける', async () => {
    const f = fixture([{ id: 'p1', summary: summary('one') }]);
    let pending = f.check();
    await settle();
    await f.click('#provider-confirm-later');
    await pending;
    expect(f.overlay.hidden).toBe(true);
    expect(f.overlay.innerHTML).toBe('');
    expect(f.posts()).toEqual([]);

    await f.clock.advance(60_000);
    pending = f.check();
    await settle();
    expect(f.dialogId()).toBe('one');
    f.press('Escape');
    await pending;
    expect(f.overlay.hidden).toBe(true);
    expect(f.posts()).toEqual([]);
  });

  test('Hub の時間切れで自分から閉じ、時間切れと知らせる（その後の答えは送らない）', async () => {
    const f = fixture([{ id: 'p1', expires_in_seconds: 120, summary: summary('one') }]);
    const pending = f.check();
    await settle();
    expect(f.overlay.querySelector('.provider-confirm-expires')?.textContent).toContain('"seconds":"120"');
    await f.clock.advance(30_000);
    expect(f.overlay.querySelector('.provider-confirm-expires')?.textContent).toContain('"seconds":"90"');
    await f.clock.advance(90_000);
    await pending;
    expect(f.overlay.hidden).toBe(true);
    expect(f.toasts).toEqual(['provider_confirm_expired']);
    expect(f.posts()).toEqual([]);
  });

  test('時間切れのあとに拒否が届いても「送れませんでした」ではなく「もう待っていない」と出す', () => {
    expect(decisionResultKey('deny', { ok: false, status: 404 }, null)).toBe('provider_confirm_gone');
    expect(decisionResultKey('deny', { ok: false, status: 500 }, null)).toBe('provider_confirm_failed');
  });

  test('2 件待っているとき、1 件目を「あとで」にすると 2 件目が続けて出る', async () => {
    const f = fixture([{ id: 'p1', summary: summary('first') }, { id: 'p2', summary: summary('second') }]);
    const pending = f.check();
    await settle();
    expect(f.dialogId()).toBe('first');
    await f.click('#provider-confirm-later');
    expect(f.dialogId()).toBe('second');
    await f.click('#provider-confirm-deny');
    await pending;
    expect(f.posts()).toEqual(['/api/providers/confirmations/p2/deny']);
    expect(f.toasts).toEqual(['provider_confirm_denied_done']);
    expect(f.overlay.hidden).toBe(true);

    // 「あとで」にした 1 件目は、60 秒たつまで開き直さない。
    await f.clock.advance(30_000);
    await f.check();
    expect(f.overlay.hidden).toBe(true);
    await f.clock.advance(30_000);
    const again = f.check();
    await settle();
    expect(f.dialogId()).toBe('first');
    await f.click('#provider-confirm-approve');
    await again;
    expect(f.posts()).toEqual(['/api/providers/confirmations/p2/deny', '/api/providers/confirmations/p1/approve']);
    expect(f.toasts.at(-1)).toBe('provider_confirm_applied');
  });

  test('ほかの確認（子の起動の <dialog>）が開いている間は出さず、閉じたあとに出す', async () => {
    const f = fixture([{ id: 'p1', summary: summary('one') }]);
    const other = f.document.createElement('dialog');
    other.className = 'spawn-confirm-dialog aac-wheel-overlay';
    f.document.body.appendChild(other);
    other.setAttribute('open', '');
    await f.check();
    expect(f.overlay.hidden).toBe(true);
    other.removeAttribute('open');
    const pending = f.check();
    await settle();
    expect(f.dialogId()).toBe('one');
    await f.click('#provider-confirm-later');
    await pending;
  });

  test('上に別の確認が開いたときの Esc はそちらのもので、この確認は閉じない', async () => {
    const f = fixture([{ id: 'p1', summary: summary('one') }]);
    const pending = f.check();
    await settle();
    const other = f.document.createElement('dialog');
    other.className = 'spawn-confirm-dialog aac-wheel-overlay';
    f.document.body.appendChild(other);
    other.setAttribute('open', '');
    f.press('Escape');
    await settle();
    expect(f.overlay.hidden).toBe(false);
    expect(f.dialogId()).toBe('one');
    other.removeAttribute('open');
    f.press('Escape');
    await pending;
    expect(f.overlay.hidden).toBe(true);
    expect(f.posts()).toEqual([]);
  });

  test('appConfirm に枠を取られたら後始末をし、その確認が済んだあとにもう一度出す', async () => {
    const f = fixture([{ id: 'p1', summary: summary('one') }]);
    const pending = f.check();
    await settle();
    // appConfirm と同じ形: 枠の中を空にして自分のダイアログを入れる。
    f.overlay.innerHTML = '';
    const confirm = f.document.createElement('div');
    confirm.className = 'confirm-dialog';
    f.overlay.appendChild(confirm);
    await pending;
    expect(f.overlay.hidden).toBe(false);
    expect(f.overlay.contains(confirm)).toBe(true);
    // 後始末が済んでいる: Esc を押しても、取られた枠には触らない。
    f.press('Escape');
    await settle();
    expect(f.overlay.contains(confirm)).toBe(true);
    expect(f.posts()).toEqual([]);
    // appConfirm が閉じたあと、読み直しの時計で同じ依頼がもう一度出る（60 秒待たない）。
    f.overlay.innerHTML = '';
    f.overlay.hidden = true;
    await f.clock.advance(2_000);
    expect(f.dialogId()).toBe('one');
    await f.click('#provider-confirm-later');
  });
});
