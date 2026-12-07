import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { createContext, runInContext } from 'node:vm';

// 監査 K18: launcher の設定画面（rust/assets/launcher/ui/index.html）の「開く」と、接続した直後の
// 移動は、前に読んだ一覧の URL（遠隔の Hub の token と PIN 用の proof を含みうる）へは移らず、
// 開くそのときに launcher（POST /api/open）から受け取った URL へ移る。launcher はポートの持ち主を
// 確かめ直し、token を 1 回限りの番号に替えて返す（rust/src/launcher/ui.rs の試験）。
// 動かすのはこの repository の index.html の script そのもの。DOM と fetch は偽物、値は合成。

const html = readFileSync(new URL('../../rust/assets/launcher/ui/index.html', import.meta.url), 'utf8');
const script = html.slice(html.indexOf('<script>') + '<script>'.length, html.lastIndexOf('</script>'));

// 前の版の launcher が一覧に入れていた形（token と proof 入り）。一覧を読んだ後に転送が切れれば古くなる。
const LISTED = 'http://127.0.0.1:47777/?token=synthetic-remote-token&via=ssh&host_label=box&env_kind=remote-tunnel#local=ab12';
const LAUNCH = 'http://127.0.0.1:47777/?launch=abcd1234&via=ssh&host_label=box&env_kind=remote-tunnel';

type Server = {
  active: unknown[];
  open: (name: string) => unknown;
  status: () => unknown;
};

function element(id: string) {
  const handlers: Record<string, Array<(event: any) => void>> = {};
  const classes = new Set<string>();
  return {
    id, handlers, children: [] as any[], style: {}, dataset: {}, value: '', disabled: false,
    textContent: '', innerHTML: '', className: '', title: '', placeholder: '',
    classList: { add: (c: string) => classes.add(c), remove: (c: string) => classes.delete(c), contains: (c: string) => classes.has(c) },
    addEventListener(type: string, fn: (event: any) => void) { (handlers[type] ||= []).push(fn); },
    setAttribute() {},
    appendChild(child: any) { this.children.push(child); return child; },
    querySelector() { return null; },
    fire(type: string) { for (const fn of handlers[type] || []) fn({ stopPropagation() {}, target: this }); },
  };
}

async function launcherPage(server: Server) {
  const requests: Array<{ method: string; path: string; body: string }> = [];
  const navigations: Array<{ url: string; requestsBefore: number }> = [];
  const byId = new Map<string, ReturnType<typeof element>>();
  const timers: Array<{ fn: () => void; repeat: boolean; cleared: boolean }> = [];
  const document = {
    cookie: '', title: '', documentElement: {}, body: {}, activeElement: null,
    getElementById(id: string) { if (!byId.has(id)) byId.set(id, element(id)); return byId.get(id)!; },
    createElement: (tag: string) => element(tag),
    querySelectorAll: () => [],
    addEventListener() {},
  };
  const store = new Map<string, string>();
  const context = createContext({
    document,
    location: {
      search: '?token=synthetic-ui-token',
      get href() { return 'http://127.0.0.1:49001/?token=synthetic-ui-token'; },
      set href(url: string) { navigations.push({ url, requestsBefore: requests.length }); },
    },
    fetch: async (url: string, opts: any = {}) => {
      const method = opts.method || 'GET';
      const path = String(url).split('?')[0];
      requests.push({ method, path, body: opts.body || '' });
      let body: unknown = { ok: true };
      if (path === '/api/profiles' && method === 'GET') {
        body = {
          ok: true,
          profiles: [
            { name: 'p1', type: 'ssh', mode: 'tunnel', host: 'box', hub_port: 47777, token_command: 'synthetic' },
          ],
          active: server.active,
        };
      } else if (path === '/api/open') {
        body = server.open(JSON.parse(opts.body).name);
      } else if (path === '/api/connect') {
        body = { ok: true, status: 'connecting' };
      } else if (path === '/api/connect/status') {
        body = server.status();
      }
      return { json: async () => body };
    },
    localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => { store.set(k, String(v)); } },
    URLSearchParams, JSON, console, Promise,
    setTimeout: (fn: () => void) => { timers.push({ fn, repeat: false, cleared: false }); return timers.length; },
    setInterval: (fn: () => void) => { timers.push({ fn, repeat: true, cleared: false }); return timers.length; },
    clearInterval: (id: number) => { if (timers[id - 1]) timers[id - 1].cleared = true; },
    clearTimeout: (id: number) => { if (timers[id - 1]) timers[id - 1].cleared = true; },
    alert: () => {}, confirm: () => true,
  });
  const flush = async () => { for (let i = 0; i < 50; i++) await Promise.resolve(); };
  runInContext(script, context);
  await flush();
  const tbody = document.getElementById('profile-tbody');
  return {
    requests, navigations, flush,
    status: () => document.getElementById('status-bar').textContent,
    select: () => tbody.children[0].fire('click'),
    press: async () => { document.getElementById('btn-connect').fire('click'); await flush(); },
    buttonLabel: () => document.getElementById('btn-connect').textContent,
    runTimers: async () => {
      for (const timer of timers.filter((t) => !t.cleared)) {
        if (!timer.repeat) timer.cleared = true;
        timer.fn();
        await flush();
      }
    },
  };
}

const opened = { ok: true, url: LAUNCH };

describe('launcher の設定画面の「開く」', () => {
  test('一覧の URL へは移らず、押したときに受け取った URL（token の代わりに 1 回限りの番号）へ移る', async () => {
    const server: Server = {
      active: [{ profile: 'p1', pid: 1, hub_url: LISTED, started_at: '', owned: true }],
      open: () => opened,
      status: () => ({ ok: true, status: 'idle' }),
    };
    const page = await launcherPage(server);
    page.select();
    expect(page.buttonLabel()).toBe('Open');
    const before = page.requests.length;
    await page.press();
    expect(page.requests.slice(before)).toEqual([{ method: 'POST', path: '/api/open', body: JSON.stringify({ name: 'p1' }) }]);
    expect(page.navigations.map((n) => n.url)).toEqual([LAUNCH]);
    expect(page.navigations[0].requestsBefore).toBe(before + 1);
    for (const { url } of page.navigations) {
      expect(url).not.toContain('token=');
      expect(url).not.toContain('#local=');
    }
  });

  test('一覧を読んだ後に転送が切れていたら、どこへも移らず、理由を出して一覧を読み直す', async () => {
    const server: Server = {
      active: [{ profile: 'p1', pid: 1, hub_url: LISTED, started_at: '', owned: true }],
      open: () => ({ ok: false, error: 'profile "p1" is not connected' }),
      status: () => ({ ok: true, status: 'idle' }),
    };
    const page = await launcherPage(server);
    page.select();
    // 転送が切れ、launcher の記録からも消えた。画面はまだ古い一覧のまま。
    server.active = [];
    await page.press();
    expect(page.navigations).toEqual([]);
    expect(page.status()).toContain('profile "p1" is not connected');
    expect(page.requests.filter((r) => r.path === '/api/profiles')).toHaveLength(2);
    expect(page.buttonLabel()).toBe('Connect');
  });

  test('接続した直後も、状態の hub_url へは移らず、受け取った URL へ移る', async () => {
    const server: Server = {
      active: [],
      open: () => opened,
      // 前の版の launcher は token 入りの URL をここに入れていた。
      status: () => ({ ok: true, status: 'connected', hub_url: LISTED }),
    };
    const page = await launcherPage(server);
    page.select();
    expect(page.buttonLabel()).toBe('Connect');
    await page.press();
    expect(page.requests.some((r) => r.path === '/api/connect')).toBe(true);
    await page.runTimers(); // 状態を問い合わせる
    await page.runTimers(); // 600 ms 後に開く
    expect(page.navigations.map((n) => n.url)).toEqual([LAUNCH]);
    expect(page.requests.some((r) => r.path === '/api/open')).toBe(true);
  });
});
