import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createContext, runInContext } from 'node:vm';

// 監査 K18 と同じ作り（反証担当の記録）: Hub の「Server」画面（web/src/app/server-modal.ts）の
// 「開く」と、接続した直後に開くタブは、前に読んだ /api/servers の一覧の URL へは移らず、
// 開くそのときに Hub（POST /api/servers/open）から受け取った URL へ移る。Hub は転送のポートの
// 持ち主を確かめ直し、token を 1 回限りの番号に替えて返す（rust/src/hub/server_routes.rs の試験）。
// 値は合成。

const esbuild = createRequire(import.meta.url)('esbuild');
const source = readFileSync(new URL('../src/app/server-modal.ts', import.meta.url), 'utf8');
const code = esbuild.transformSync(
  source.replace(/^import[\s\S]*?;\r?$/gm, '').replace(/^export /gm, '') + '\nglobalThis.openModal = openServerModal;',
  { loader: 'ts', format: 'cjs', target: 'es2022' },
).code;

const LISTED = 'http://127.0.0.1:47777/?token=synthetic-remote-token&via=ssh#local=ab12';
const LAUNCH = 'http://127.0.0.1:47777/?launch=beef5678&via=ssh';

function element(tag: string) {
  const handlers: Record<string, Array<(event: any) => void>> = {};
  const node: any = {
    tag, children: [] as any[], hidden: false, disabled: false, textContent: '', className: '', type: '',
    classList: { toggle() {}, add() {}, remove() {} },
    get innerHTML() { return ''; },
    set innerHTML(_value: string) { node.children = []; },
    appendChild(child: any) { node.children.push(child); return child; },
    addEventListener(type: string, fn: (event: any) => void) { (handlers[type] ||= []).push(fn); },
    querySelector: () => null,
    contains: () => false,
    fire(type: string) { for (const fn of handlers[type] || []) fn({ stopPropagation() {}, currentTarget: node, target: node }); },
  };
  return node;
}

function find(node: any, text: string): any {
  if (node.textContent === text && node.tag === 'button') return node;
  for (const child of node.children || []) {
    const found = find(child, text);
    if (found) return found;
  }
  return null;
}

type Reply = { status: number; body: unknown };

async function serverModal(replies: { servers: () => Reply; open: () => Reply; status?: () => Reply }) {
  const requests: Array<{ method: string; path: string; body: string }> = [];
  const windows: Array<{ args: unknown[]; tab: any }> = [];
  const byId = new Map<string, any>();
  const document = {
    getElementById(id: string) { if (!byId.has(id)) byId.set(id, element('#' + id)); return byId.get(id); },
    createElement: (tag: string) => element(tag),
    querySelectorAll: () => [],
    addEventListener() {}, removeEventListener() {},
  };
  const apiFetch = async (path: string, init: any = {}) => {
    const method = init.method || 'GET';
    requests.push({ method, path, body: init.body || '' });
    const reply = path === '/api/servers' ? replies.servers()
      : path === '/api/servers/open' ? replies.open()
        : path === '/api/servers/connect/status' && replies.status ? replies.status()
          : { status: 200, body: { ok: true, status: 'connecting' } };
    return { ok: reply.status === 200, statusText: String(reply.status), json: async () => reply.body };
  };
  const context: any = createContext({
    document,
    window: {
      open: (...args: unknown[]) => {
        const tab = { closed: false, opener: {}, location: { href: String(args[0]) }, close() { tab.closed = true; } };
        windows.push({ args, tab });
        return tab;
      },
    },
    t: (key: string) => key,
    apiFetch,
    token: '',
    setSettingsPanelOpen: () => {},
    setTimeout, JSON, console,
  });
  runInContext(code, context);
  context.openModal();
  const flush = async () => { for (let i = 0; i < 50; i++) await Promise.resolve(); };
  await flush();
  return {
    requests, windows, flush,
    list: () => document.getElementById('server-profile-list'),
    status: () => document.getElementById('server-modal-status').textContent,
  };
}

const servers = (hubURL: string | null) => () => ({
  status: 200,
  body: {
    ok: true,
    profiles: [{ name: 'p1', type: 'ssh', mode: 'tunnel', host: 'box', hub_port: 47777 }],
    active: hubURL ? [{ profile: 'p1', pid: 1, hub_url: hubURL, owned: true }] : [],
  },
});

/** 開いたタブが最後にいる URL。 */
const landed = (windows: Array<{ args: unknown[]; tab: any }>) => windows.map((w) => w.tab.location.href);

describe('Hub の Server 画面の「開く」', () => {
  test('一覧の URL へは移らず、押したときに受け取った URL へ移る', async () => {
    const modal = await serverModal({ servers: servers(LISTED), open: () => ({ status: 200, body: { ok: true, url: LAUNCH } }) });
    find(modal.list(), 'server_open').fire('click');
    await modal.flush();
    expect(modal.requests.filter((r) => r.path === '/api/servers/open'))
      .toEqual([{ method: 'POST', path: '/api/servers/open', body: JSON.stringify({ name: 'p1' }) }]);
    expect(landed(modal.windows)).toEqual([LAUNCH]);
    for (const { args } of modal.windows) expect(String(args[0])).not.toContain('token=');
  });

  test('転送が切れていたら、タブを閉じて理由を出し、一覧を読み直す', async () => {
    let current = servers(LISTED);
    const modal = await serverModal({
      servers: () => current(),
      open: () => ({ status: 404, body: { ok: false, error: 'not_active', detail: 'profile "p1" is not connected' } }),
    });
    current = servers(null);
    find(modal.list(), 'server_open').fire('click');
    await modal.flush();
    expect(modal.windows.every((w) => w.tab.closed)).toBe(true);
    expect(landed(modal.windows).some((url) => url.includes('token='))).toBe(false);
    expect(modal.status()).toContain('server_open_failed');
    expect(modal.requests.filter((r) => r.path === '/api/servers')).toHaveLength(2);
  });

  test('接続した直後に開くタブも、状態の hub_url ではなく受け取った URL へ移る', async () => {
    const modal = await serverModal({
      servers: servers(null),
      open: () => ({ status: 200, body: { ok: true, url: LAUNCH } }),
      // 前の版の Hub は token 入りの URL をここに入れていた。
      status: () => ({ status: 200, body: { ok: true, status: 'connected', hub_url: LISTED } }),
    });
    find(modal.list(), 'server_connect').fire('click');
    await modal.flush();
    expect(landed(modal.windows)).toEqual([LAUNCH]);
    expect(modal.requests.some((r) => r.path === '/api/servers/open')).toBe(true);
  });
});
