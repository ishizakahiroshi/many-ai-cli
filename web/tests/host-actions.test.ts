import { afterEach, describe, expect, test } from 'bun:test';
import { runInNewContext } from 'node:vm';
import { domWindow, readSource } from './dom-harness';
import { HOST_ACTIONS_UNAVAILABLE_CLASS, HOST_ONLY_ATTR, HOST_ONLY_REASON_KEY, hostActionsAvailableFor } from '../src/app/host-actions';

// 離れた画面で、この PC のデスクトップで何かを開くボタンを出さない（監査 R2）。
const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => {
  for (const w of windows.splice(0)) await w.happyDOM.close();
});

describe('この PC の画面かどうか', () => {
  test('Hub が許す名前（127.0.0.1・localhost・::1）だけを、この PC の画面とみなす', () => {
    for (const host of ['127.0.0.1', 'localhost', 'LOCALHOST', 'localhost.', '::1', '[::1]']) expect(hostActionsAvailableFor(host)).toBe(true);
    for (const host of ['192.0.2.10', 'hub.example.com', 'pc.tail0000.ts.net', '127.0.0.2', '', '0.0.0.0']) expect(hostActionsAvailableFor(host)).toBe(false);
  });

  test('Hub の側の判定（auth.rs の default_host）と同じ名前の表を持つ', () => {
    const rust = readSource('../../rust/src/hub/auth.rs');
    expect(rust).toContain('matches!(host, "127.0.0.1" | "localhost" | "::1")');
  });
});

describe('画面への反映', () => {
  const code = new Bun.Transpiler({ loader: 'ts' }).transformSync(readSource('../src/app/host-actions.ts').replace(/^export\s+/gm, ''));

  function page(url: string) {
    const window = domWindow(url);
    windows.push(window);
    const ctx: any = { document: window.document, location: window.location };
    runInNewContext(`${code}\nglobalThis.api = { applyHostActionVisibility, markHostOnly, hostActionsAvailable };`, ctx);
    return { window, api: ctx.api };
  }

  test('離れた画面では印を付けた部品を隠す', () => {
    const { window, api } = page('http://192.0.2.10:47777/');
    api.applyHostActionVisibility();
    expect(window.document.documentElement.classList.contains(HOST_ACTIONS_UNAVAILABLE_CLASS)).toBe(true);
    expect(api.hostActionsAvailable()).toBe(false);
    const btn = api.markHostOnly(window.document.createElement('button'));
    expect(btn.hasAttribute(HOST_ONLY_ATTR)).toBe(true);
  });

  test('この PC の画面では隠さない', () => {
    const { window, api } = page('http://127.0.0.1:47777/');
    api.applyHostActionVisibility();
    expect(window.document.documentElement.classList.contains(HOST_ACTIONS_UNAVAILABLE_CLASS)).toBe(false);
    expect(api.hostActionsAvailable()).toBe(true);
  });

  test('隠す CSS と、印を付けた部品', () => {
    const css = readSource('../src/styles.css');
    expect(css).toContain(`html.${HOST_ACTIONS_UNAVAILABLE_CLASS} [${HOST_ONLY_ATTR}] { display: none !important; }`);
    expect(readSource('../src/index.html')).toContain('data-section="file-open" data-group="input" data-host-only>');
    expect(readSource('../src/app/attachments.ts')).toContain("const openBtn = markHostOnly(document.createElement('button'));");
    const files = readSource('../src/app/files-view.ts');
    expect(files).toContain("const openExternalBtn = markHostOnly(document.createElement('button'));");
    expect(files.match(/const openFolderBtn = markHostOnly\(document\.createElement\('button'\)\);/g)).toHaveLength(2);
    expect(readSource('../src/app/chat-history.ts')).toContain('if ((def as { hostOnly?: boolean }).hostOnly) markHostOnly(ib);');
    expect(readSource('../src/app-entry.ts')).toContain('applyHostActionVisibility();');
  });

  test('callOpenApi は、離れた画面では Hub へ送らずに理由を出し、この PC の画面では送る', async () => {
    const links = readSource('../src/app/path-links.ts');
    const start = links.indexOf('export async function callOpenApi(');
    const end = links.indexOf('export function dirnameForPath(');
    const fn = new Bun.Transpiler({ loader: 'ts' }).transformSync(links.slice(start, end).replace(/^export\s+/gm, ''));
    for (const [available, sent] of [[false, 0], [true, 1]] as const) {
      const calls: string[] = [];
      const toasts: string[] = [];
      const ctx: any = {
        hostActionsAvailable: () => available,
        HOST_ONLY_REASON_KEY,
        t: (key: string) => key,
        showToast: (text: string) => { toasts.push(text); },
        apiFetch: async (path: string) => { calls.push(path); return { ok: true, json: async () => ({ ok: true }) }; },
        encodeURIComponent, JSON,
      };
      runInNewContext(`${fn}\nglobalThis.callOpenApi = callOpenApi;`, ctx);
      await ctx.callOpenApi('/api/open-folder', 'C:\\work\\sample', 'link_open_error', 3);
      expect(calls).toHaveLength(sent);
      expect(toasts).toEqual(available ? [] : [HOST_ONLY_REASON_KEY]);
    }
  });

  test('開く操作は、離れた画面では送らずに理由を出す（押せる場所が残っていても）', () => {
    const links = readSource('../src/app/path-links.ts');
    expect(links).toContain(`if (!hostActionsAvailable()) {\n    showToast(t(HOST_ONLY_REASON_KEY));\n    return;\n  }`);
    expect(links).toContain('if (hostActions) items.push(');
    expect(readSource('../src/app/spawn-panel.ts')).toContain('if (!hostActionsAvailable()) return true;');
    expect(readSource('../src/app/settings.ts')).toContain('if (!hostActionsAvailable()) return;');
    for (const lang of ['ja', 'en', 'vi']) {
      expect(JSON.parse(readSource(`../src/i18n/${lang}.json`))[HOST_ONLY_REASON_KEY]).toBeTruthy();
    }
  });
});
