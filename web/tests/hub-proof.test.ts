import { afterEach, describe, expect, test } from 'bun:test';
import { createHash, createHmac, randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createContext, runInContext } from 'node:vm';
import * as tokenStore from '../src/app/token-store.ts';

// 監査 K06: 画面は、ポートの相手が本物の Hub（同じ token を持つ相手）と確かめてから、token・PIN・
// 読み取り専用の券を送る。Hub の役は node:crypto の HMAC で答える偽の Hub（画面の計算とは別の実装）、
// 偽物は token を知らない待ち受け・確かめの窓口を持たない相手・別のポートの本物へ中継する相手。
// 値はどれも合成。

const HUB_TOKEN = 'synthetic-hub-token';
const NONCE = '00112233445566778899aabbccddeeff';
const DOMAIN = 'many-ai-cli/hub-proof/v1';

const esbuild = createRequire(import.meta.url)('esbuild');
const flush = async () => {
  for (let round = 0; round < 6; round++) {
    for (let i = 0; i < 20; i++) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
};

type Seen = { url: string; authorization: string; credentials: string; body: string };
type Handler = (url: string, init?: RequestInit) => Promise<Response>;

function json(status: number, value: unknown): Response {
  return new Response(JSON.stringify(value), { status, headers: { 'Content-Type': 'application/json' } });
}

function record(seen: Seen[], url: string, init: RequestInit = {}) {
  seen.push({
    url,
    authorization: new Headers(init.headers).get('Authorization') || '',
    credentials: String(init.credentials || ''),
    body: typeof init.body === 'string' ? init.body : '',
  });
}

/** Hub のように答える。確かめの答えは node:crypto で作る（画面の実装とは別）。 */
function hub(seen: Seen[], opts: { token?: string; port?: number; status?: unknown } = {}): Handler {
  const key = opts.token ?? HUB_TOKEN;
  const port = opts.port ?? 47777;
  return async (url, init = {}) => {
    record(seen, url, init);
    if (url.startsWith('/api/hub-proof?')) {
      const query = new URLSearchParams(url.slice(url.indexOf('?') + 1));
      const mac = createHmac('sha256', key)
        .update(`${DOMAIN}\n${query.get('nonce')}\n${port}\n${query.get('origin_port')}`)
        .digest('hex');
      return json(200, { ok: true, v: 1, hub_port: port, mac });
    }
    if (url === '/api/asset-ticket') return json(200, { ticket: '9999999999.synthetic-ticket' });
    if (url === '/api/auth/status') return json(200, opts.status ?? { pin_enabled: false, remote: false, authed: true });
    return json(200, { ok: true });
  };
}

/** token を知らずに同じポートで待ち受ける相手。何を聞かれても「PIN が要る」と答える。 */
function impostor(seen: Seen[]): Handler {
  return hub(seen, {
    token: 'synthetic-guess',
    status: { pin_enabled: true, remote: true, authed: false },
  });
}

/** 確かめの窓口を持たない相手（古い Hub は token の無い要求に 401 を返す）。 */
function noProofEndpoint(seen: Seen[]): Handler {
  return async (url, init = {}) => {
    record(seen, url, init);
    if (url.startsWith('/api/hub-proof?')) return json(401, { ok: false, error: 'unauthorized' });
    return json(200, { pin_enabled: true, remote: true, authed: false });
  };
}

/** 画面のポートを取り、別のポートで動く本物の Hub へ確かめを中継する相手。 */
function relay(seen: Seen[], realHub: Handler, rewriteOriginPort?: string): Handler {
  return async (url, init = {}) => {
    record(seen, url, init);
    if (!url.startsWith('/api/hub-proof?')) return json(200, { pin_enabled: true, remote: true, authed: false });
    const query = new URLSearchParams(url.slice(url.indexOf('?') + 1));
    if (rewriteOriginPort) query.set('origin_port', rewriteOriginPort);
    return realHub(`/api/hub-proof?${query}`, {});
  };
}

const proofRequests = (seen: Seen[]) => seen.filter((s) => s.url.startsWith('/api/hub-proof?'));
const credentialed = (seen: Seen[]) => seen.filter((s) => s.authorization || /token|pin/i.test(s.body));

// ---- 計算そのもの ----

describe('SHA-256 と HMAC-SHA256（crypto.subtle の無い http:// の画面でも動く実装）', () => {
  const bytes = (text: string) => new TextEncoder().encode(text);
  const hex = (value: Uint8Array) => tokenStore.toHex(value);

  test('公開の試験値と一致する', () => {
    expect(hex(tokenStore.sha256(bytes('')))).toBe('e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855');
    expect(hex(tokenStore.sha256(bytes('abc')))).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
    expect(hex(tokenStore.sha256(bytes('abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq'))))
      .toBe('248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1');
    // RFC 4231 の 2 と 6（鍵がブロックより長い）。
    expect(hex(tokenStore.hmacSha256(bytes('Jefe'), bytes('what do ya want for nothing?'))))
      .toBe('5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843');
    expect(hex(tokenStore.hmacSha256(new Uint8Array(131).fill(0xaa), bytes('Test Using Larger Than Block-Size Key - Hash Key First'))))
      .toBe('60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54');
  });

  test('長さを変えた入力で node:crypto と一致する', () => {
    for (const length of [0, 1, 55, 56, 63, 64, 65, 119, 120, 200, 1000]) {
      const data = new Uint8Array(randomBytes(length));
      const key = new Uint8Array(randomBytes(length % 97));
      expect(hex(tokenStore.sha256(data))).toBe(createHash('sha256').update(data).digest('hex'));
      expect(hex(tokenStore.hmacSha256(key, data))).toBe(createHmac('sha256', key).update(data).digest('hex'));
    }
  });

  test('Hub（rust/src/hub/hub_proof.rs）と同じ文を同じ値にする', () => {
    // 同じ値を rust/src/hub/hub_proof.rs の試験にも置いた（.NET の HMACSHA256 で作った値）。
    expect(tokenStore.hubProofMac(HUB_TOKEN, NONCE, 48888, 47778))
      .toBe('e67c2f7d8fd7d502123225d31a6a2f341edd3ff5a514efaf1cc5fdb8101d432b');
  });

  test('比べ方は長さが違えば違う、同じなら全部を見る', () => {
    expect(tokenStore.sameProof('abcd', 'abcd')).toBe(true);
    expect(tokenStore.sameProof('abcd', 'abce')).toBe(false);
    expect(tokenStore.sameProof('abcd', 'abc')).toBe(false);
  });

  test('画面のポートは既定のポートも補う', () => {
    expect(tokenStore.originPortOf({ port: '47778', protocol: 'http:' })).toBe(47778);
    expect(tokenStore.originPortOf({ port: '', protocol: 'http:' })).toBe(80);
    expect(tokenStore.originPortOf({ port: '', protocol: 'https:' })).toBe(443);
  });
});

// ---- 確かめの手順（token-store.ts の createHubProofGate）----

function gate(handler: () => Handler, originPort = 47777, token = HUB_TOKEN) {
  return tokenStore.createHubProofGate({
    token,
    originPort: () => originPort,
    fetch: (url, init) => handler()(url, init),
    randomBytes: (length) => new Uint8Array(randomBytes(length)),
  });
}

describe('確かめの 4 通り', () => {
  test('成功: 同じ token を持つ相手。確かめの要求に token も cookie も付けない', async () => {
    const seen: Seen[] = [];
    const g = gate(() => hub(seen));
    expect((await g.ensure()).outcome).toBe('verified');
    expect(proofRequests(seen)).toHaveLength(1);
    expect(seen[0].authorization).toBe('');
    expect(seen[0].credentials).toBe('omit');
    expect(seen[0].url).toMatch(/^\/api\/hub-proof\?nonce=[0-9a-f]{32}&origin_port=47777$/);
    // 確かめた結果は切れるまで使い回す。
    expect((await g.ensure()).outcome).toBe('verified');
    expect(proofRequests(seen)).toHaveLength(1);
  });

  test('失敗: token を知らない相手は答えを作れない', async () => {
    const seen: Seen[] = [];
    const g = gate(() => impostor(seen));
    expect((await g.ensure()).outcome).toBe('mismatch');
    // 失敗は覚えず、次に送る前にもう一度確かめる（相手が入れ替われば通る）。
    expect((await g.ensure()).outcome).toBe('mismatch');
    expect(proofRequests(seen)).toHaveLength(2);
  });

  test('窓口なし: 確かめの窓口を持たない相手（古い Hub・形の違う答え）は本物と見なさない', async () => {
    const seen: Seen[] = [];
    expect((await gate(() => noProofEndpoint(seen)).ensure()).outcome).toBe('unsupported');
    const odd: Handler = async () => json(200, { hub_port: 47777, mac: 'not-hex' });
    expect((await gate(() => odd).ensure()).outcome).toBe('unsupported');
    const html: Handler = async () => new Response('<html>', { status: 200 });
    expect((await gate(() => html).ensure()).outcome).toBe('unsupported');
  });

  test('中継: 別のポートで動く本物の Hub へ中継されても通らない', async () => {
    const seen: Seen[] = [];
    let current: Handler = hub(seen, { port: 47777 });
    const g = gate(() => current, 47777);
    // ページを読み込んだときは、Hub は画面と同じ 47777 で待ち受けていた。
    expect((await g.ensure()).outcome).toBe('verified');
    // Hub が止まり、別のプログラムが 47777 を取った。起動し直した Hub は 47778 になり、
    // そのプログラムが確かめを 47778 の本物へ中継する。答えの HMAC は正しい。
    g.reset();
    current = relay(seen, hub(seen, { port: 47778 }));
    expect((await g.ensure()).outcome).toBe('mismatch');
    // 中継する側が画面のポートを書き換えても、HMAC に入っているので合わない。
    current = relay(seen, hub(seen, { port: 47777 }), '47778');
    expect((await g.ensure()).outcome).toBe('mismatch');
    // 本物の Hub が同じポートに戻れば通る。
    current = hub(seen, { port: 47777 });
    expect((await g.ensure()).outcome).toBe('verified');
  });

  test('SSH の転送で別のポート番号から見ている画面（スマホの 47778 → Hub の 47777）は通る', async () => {
    const seen: Seen[] = [];
    const g = gate(() => hub(seen, { port: 47777 }), 47778);
    expect((await g.ensure()).outcome).toBe('verified');
    expect(seen[0].url).toContain('origin_port=47778');
    g.reset();
    expect((await g.ensure()).outcome).toBe('verified');
  });

  test('届かない相手は unreachable。token の無い画面は確かめない', async () => {
    const down: Handler = async () => { throw new TypeError('synthetic connection refused'); };
    const result = await gate(() => down).ensure();
    expect(result.outcome).toBe('unreachable');
    expect(String(result.error)).toContain('synthetic connection refused');
    const seen: Seen[] = [];
    expect((await gate(() => hub(seen), 47777, '').ensure()).outcome).toBe('no-token');
    expect(seen).toHaveLength(0);
  });

  test('確かめの途中で切れたら、その答えは使わずに確かめ直す', async () => {
    const seen: Seen[] = [];
    let release: () => void = () => {};
    const slowHub = hub(seen);
    let current: Handler = async (url, init) => {
      await new Promise<void>((resolve) => { release = resolve; });
      return slowHub(url, init);
    };
    const g = gate(() => current);
    const waiting = g.ensure();
    await flush();
    g.reset();
    current = impostor(seen);
    release();
    expect((await waiting).outcome).toBe('mismatch');
    expect(g.suspect()).toBe(true);
  });
});

// ---- 画面の部品を実際に動かす（web/src/app/util.ts・ws-client.ts・remote-auth.ts）----

class FakeStorage {
  readonly items = new Map<string, string>();
  getItem(key: string): string | null { return this.items.get(key) ?? null; }
  setItem(key: string, value: string): void { this.items.set(key, String(value)); }
  removeItem(key: string): void { this.items.delete(key); }
}

const PC = { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0 Safari/537.36', platform: 'Win32', maxTouchPoints: 0 };
let utilCase = 0;
let restoreGlobals: () => void = () => {};

afterEach(() => { restoreGlobals(); restoreGlobals = () => {}; });

/**
 * 画面の util.ts を新しく読み込む。`server()` はそのとき同じポートで待ち受けている相手。
 * 読み込んだ画面は、PC の手元の画面（127.0.0.1:47777）で、URL の token と、前に受け取った券を持つ。
 */
async function boot(server: () => Handler, initialToken: string = HUB_TOKEN) {
  const g = globalThis as any;
  const names = ['location', 'navigator', 'history', 'localStorage', 'sessionStorage', 'fetch', 'setInterval', 'window'];
  const saved = names.map((name) => [name, Object.getOwnPropertyDescriptor(g, name)] as const);
  restoreGlobals = () => {
    for (const [name, descriptor] of saved) {
      if (descriptor) Object.defineProperty(g, name, descriptor);
      else delete g[name];
    }
  };
  const put = (name: string, value: unknown) => {
    Object.defineProperty(g, name, { value, configurable: true, writable: true });
  };
  const tab = new FakeStorage();
  if (initialToken) tab.setItem(tokenStore.ASSET_TICKET_STORAGE_KEY, '9999999999.synthetic-ticket');
  put('location', { hostname: '127.0.0.1', host: '127.0.0.1:47777', port: '47777', protocol: 'http:', origin: 'http://127.0.0.1:47777', search: initialToken ? `?token=${initialToken}` : '', pathname: '/', hash: '' });
  put('navigator', PC);
  put('history', { state: null, replaceState: () => {} });
  put('localStorage', new FakeStorage());
  put('sessionStorage', tab);
  put('fetch', (url: string, init?: RequestInit) => server()(url, init));
  const realSetInterval = g.setInterval;
  put('setInterval', () => 0);
  const util = await import(`../src/app/util.ts?hub-proof=${++utilCase}`);
  put('setInterval', realSetInterval);
  // 画面の文言（i18n.ts の t は window.t を引く）。読み込んだ後に置くので、i18n.ts の辞書の
  // 読み込みは走らない。
  put('window', { t: (key: string) => key });
  await flush();
  return util;
}

describe('util.ts の apiFetch は、相手を確かめてから token を送る', () => {
  test('本物の Hub には、確かめの後でだけ token を付ける', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => hub(seen));
    const res = await util.apiFetch('/api/auth/status');
    expect(res.ok).toBe(true);
    expect(seen[0].url.startsWith('/api/hub-proof?')).toBe(true);
    expect(seen[0].authorization).toBe('');
    expect(seen.slice(1).every((s) => s.authorization === `Bearer ${HUB_TOKEN}`)).toBe(true);
    expect(seen.map((s) => s.url.split('?')[0])).toEqual(['/api/hub-proof', '/api/asset-ticket', '/api/auth/status']);
  });

  test('token を知らない相手には、token も本文も送らない', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => impostor(seen));
    await expect(util.apiFetch('/api/auth/login', {
      method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ pin: '135790' }),
    })).rejects.toThrow();
    expect(credentialed(seen)).toEqual([]);
    expect(seen.every((s) => s.url.startsWith('/api/hub-proof?'))).toBe(true);
  });

  test('確かめの窓口を持たない相手にも送らない', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => noProofEndpoint(seen));
    await expect(util.apiFetch('/api/auth/status')).rejects.toThrow();
    expect(credentialed(seen)).toEqual([]);
  });

  test('切れた後は、確かめ直すまで券も token も出さない（中継する相手を含む）', async () => {
    const seen: Seen[] = [];
    let current: Handler = hub(seen);
    const util = await boot(() => current);
    expect(util.withAssetTicket('/api/avatar')).toContain('ticket=');
    expect(util.webSocketTicketQuery()).toContain('ticket=');
    // Hub が止まり、47777 を取った別のプログラムが、47778 で起動し直した本物へ中継する。
    util.resetHubProof();
    current = relay(seen, hub(seen, { port: 47778 }));
    const before = seen.length;
    expect(util.withAssetTicket('/api/avatar')).toBe('/api/avatar');
    expect(util.webSocketTicketQuery()).toBe('');
    await expect(util.apiFetch('/api/auth/status')).rejects.toThrow();
    expect(credentialed(seen.slice(before))).toEqual([]);
    // 本物が同じポートに戻れば、そのまま使える。
    current = hub(seen);
    expect((await util.apiFetch('/api/auth/status')).ok).toBe(true);
    expect(util.withAssetTicket('/api/avatar')).toContain('ticket=');
  });
});

// ---- ws-client.ts を vm で動かす（import は util.ts の実物と、何もしない代わりで埋める）----

const wsSource = readFileSync(new URL('../src/app/ws-client.ts', import.meta.url), 'utf8');
const wsImports = wsSource.match(/^import[\s\S]*?;\r?$/gm) || [];
const wsImportedNames = wsImports.flatMap((line) => {
  const names = /\{([\s\S]*?)\}/.exec(line);
  return names ? names[1].split(',').map((name) => name.trim()).filter(Boolean).map((name) => name.split(/\s+as\s+/).pop()!.trim()) : [];
});
const wsCode = esbuild.transformSync(
  wsSource.replace(/^import[\s\S]*?;\r?$/gm, '').replace(/^export /gm, '')
    + '\nglobalThis.__ws = { state: wsConnectionState };',
  { loader: 'ts', format: 'cjs', target: 'es2022' },
).code;

class FakeWebSocket {
  static CONNECTING = 0; static OPEN = 1; static CLOSING = 2; static CLOSED = 3;
  static made: FakeWebSocket[] = [];
  readyState = 0;
  sent: string[] = [];
  onopen: any; onclose: any; onmessage: any; onerror: any;
  constructor(readonly url: string) { FakeWebSocket.made.push(this); }
  send(data: string) { this.sent.push(data); }
  open() { this.readyState = 1; this.onopen?.(); }
  close() { this.readyState = 3; this.onclose?.({ code: 1006 }); }
}

function element(id: string) {
  return Object.assign(new EventTarget(), {
    id, hidden: true, disabled: false, textContent: '', innerHTML: '', value: '',
    clientWidth: 0, clientHeight: 0, focus: () => {},
  });
}

function dom() {
  const elements = new Map<string, any>();
  const doc = Object.assign(new EventTarget(), {
    hidden: false,
    getElementById: (id: string) => {
      if (!elements.has(id)) elements.set(id, element(id));
      return elements.get(id);
    },
  });
  return { doc, elements };
}

async function bootWsClient(util: any) {
  FakeWebSocket.made = [];
  const { doc } = dom();
  const timers: Array<{ fn: () => void; cleared: boolean }> = [];
  const stubs: Record<string, unknown> = {};
  for (const name of wsImportedNames) stubs[name] = () => undefined;
  Object.assign(stubs, {
    t: (key: string) => key,
    token: util.token,
    webSocketTicketQuery: util.webSocketTicketQuery,
    ensureHubVerified: util.ensureHubVerified,
    resetHubProof: util.resetHubProof,
    showToast: () => {},
    sessions: new Map(), terminals: new Map(), chatHistory: new Map(), autoDismissTimers: new Map(),
    activeSessionId: null, _elapsedTimerInterval: null, pendingAutoSwitch: false,
    CHAT_HISTORY_USER_TURN_MARKER: '\u0000', utf8Decoder: new TextDecoder(), utf8Encoder: new TextEncoder(),
    isDetachedTabView: () => false,
  });
  const context = createContext({
    ...stubs,
    document: doc,
    window: new EventTarget(),
    navigator: {},
    location: { protocol: 'http:', host: '127.0.0.1:47777', search: '', reload: () => {} },
    WebSocket: FakeWebSocket,
    URLSearchParams, Event, TextDecoder, TextEncoder, AbortSignal, console, Date, Math, JSON,
    fetch: (url: string, init?: RequestInit) => (globalThis as any).fetch(url, init),
    setTimeout: (fn: () => void) => { timers.push({ fn, cleared: false }); return timers.length; },
    clearTimeout: (id: number) => { if (timers[id - 1]) timers[id - 1].cleared = true; },
    setInterval: () => 0,
    clearInterval: () => {},
  });
  runInContext(wsCode, context);
  await flush();
  const runTimers = async () => {
    const due = timers.filter((timer) => !timer.cleared);
    for (const timer of due) { timer.cleared = true; timer.fn(); }
    await flush();
  };
  return { doc, runTimers, state: () => (context as any).__ws.state() };
}

const registers = (socket: FakeWebSocket) => socket.sent.map((data) => JSON.parse(data)).filter((m) => m.type === 'register');

describe('ws-client.ts は、相手を確かめてから WebSocket を開き、token を名乗る', () => {
  test('token を知らない相手には、WebSocket を開かず（券も送らず）、つなぎ直しを続ける', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => impostor(seen));
    const ws = await bootWsClient(util);
    expect(FakeWebSocket.made).toHaveLength(0);
    expect(credentialed(seen)).toEqual([]);
    expect(ws.doc.getElementById('summary').textContent).toBe('hub_proof_failed');
    expect(ws.doc.getElementById('reconnect-btn').hidden).toBe(false);
    expect(ws.state()).toBe('connecting');
    await ws.runTimers();
    expect(FakeWebSocket.made).toHaveLength(0);
    expect(proofRequests(seen).length).toBeGreaterThan(1);
  });

  test('本物の Hub では今までどおりつながり、切れた後は確かめ直してからつなぐ', async () => {
    const seen: Seen[] = [];
    let current: Handler = hub(seen);
    const util = await boot(() => current);
    const ws = await bootWsClient(util);
    expect(FakeWebSocket.made).toHaveLength(1);
    expect(FakeWebSocket.made[0].url).toBe('ws://127.0.0.1:47777/ws?ticket=9999999999.synthetic-ticket');
    FakeWebSocket.made[0].open();
    expect(registers(FakeWebSocket.made[0])[0].token).toBe(HUB_TOKEN);

    // Hub が止まり、別のプログラムが同じポートで待ち受けた。
    current = impostor(seen);
    const before = seen.length;
    FakeWebSocket.made[0].close();
    await flush();
    await ws.runTimers();
    await ws.runTimers();
    expect(FakeWebSocket.made).toHaveLength(1);
    expect(credentialed(seen.slice(before))).toEqual([]);

    // 中継する相手（本物は 47778 で起動し直した）にもつながない。
    current = relay(seen, hub(seen, { port: 47778 }));
    await ws.runTimers();
    expect(FakeWebSocket.made).toHaveLength(1);

    // 本物の Hub が同じポートに戻ると、つながる。
    current = hub(seen);
    await ws.runTimers();
    expect(FakeWebSocket.made).toHaveLength(2);
    FakeWebSocket.made[1].open();
    expect(registers(FakeWebSocket.made[1])[0].token).toBe(HUB_TOKEN);
  });
});

// ---- remote-auth.ts（PIN の画面）を vm で動かす。apiFetch は util.ts の実物 ----

const remoteAuthSource = readFileSync(new URL('../src/app/remote-auth.ts', import.meta.url), 'utf8');
const remoteAuthCode = esbuild.transformSync(
  remoteAuthSource.replace(/^import[\s\S]*?;\r?$/gm, '').replace(/^export /gm, '') + '\nglobalThis.init = initRemoteAuth;',
  { loader: 'ts', format: 'cjs', target: 'es2022' },
).code;

async function bootRemoteAuth(util: any) {
  const { doc } = dom();
  const reloads: string[] = [];
  const context: any = createContext({
    document: doc,
    location: { hostname: '127.0.0.1', reload: () => reloads.push('reload') },
    t: (key: string) => key,
    apiFetch: util.apiFetch,
    apiFetchVerified: util.apiFetchVerified,
    showToast: () => {},
    appConfirm: async () => true,
    Event, JSON, console,
  });
  runInContext(remoteAuthCode, context);
  context.init();
  await flush();
  const typePin = async (pin: string) => {
    doc.getElementById('pin-login-input').value = pin;
    doc.getElementById('pin-login-submit').dispatchEvent(new Event('click'));
    await flush();
  };
  return { doc, typePin, reloads };
}

describe('PIN の画面は、確かめた Hub の答えでだけ出し、PIN も確かめた Hub にだけ送る', () => {
  test('token を知らない相手が「PIN が要る」と答えても画面を出さず、入れた PIN も送らない', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => impostor(seen));
    const auth = await bootRemoteAuth(util);
    auth.doc.dispatchEvent(new Event('remote-auth-check'));
    await flush();
    expect(auth.doc.getElementById('pin-login-overlay').hidden).toBe(true);
    await auth.typePin('135790');
    expect(seen.some((s) => s.body.includes('135790'))).toBe(false);
    expect(credentialed(seen)).toEqual([]);
  });

  test('確かめの窓口を持たない相手でも同じ', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => noProofEndpoint(seen));
    const auth = await bootRemoteAuth(util);
    expect(auth.doc.getElementById('pin-login-overlay').hidden).toBe(true);
    await auth.typePin('135790');
    expect(seen.some((s) => s.body.includes('135790'))).toBe(false);
  });

  test('本物の Hub が「PIN が要る」と答えれば画面を出し、PIN を送る', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => hub(seen, { status: { pin_enabled: true, remote: true, authed: false } }));
    const auth = await bootRemoteAuth(util);
    expect(auth.doc.getElementById('pin-login-overlay').hidden).toBe(false);
    await auth.typePin('135790');
    const login = seen.find((s) => s.url === '/api/auth/login');
    expect(login?.body).toBe(JSON.stringify({ pin: '135790' }));
    expect(login?.authorization).toBe(`Bearer ${HUB_TOKEN}`);
    expect(auth.reloads).toEqual(['reload']);
  });

  test('K06 R1-6: token が無い（no-token）構成では相手を確かめられないため PIN を送らない', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => hub(seen, { status: { pin_enabled: true, remote: true, authed: false } }), '');
    const auth = await bootRemoteAuth(util);
    await auth.typePin('135790');
    expect(seen.some((s) => s.url === '/api/auth/login')).toBe(false);
    expect(seen.some((s) => s.body.includes('135790'))).toBe(false);
  });

  test('K06 R1-7: apiFetch の通信失敗後は resetHubProof が走り次回に相手を確かめ直す', async () => {
    const seen: Seen[] = [];
    let current: Handler = hub(seen);
    const util = await boot(() => current);
    expect((await util.apiFetch('/api/auth/status')).ok).toBe(true);
    const proofsBefore = proofRequests(seen).length;
    // 通信失敗を模擬。
    current = () => { throw new TypeError('network down'); };
    await expect(util.apiFetch('/api/auth/status')).rejects.toThrow();
    // 復旧後の次回通信では必ず再検証が走る。
    current = hub(seen);
    expect((await util.apiFetch('/api/auth/status')).ok).toBe(true);
    expect(proofRequests(seen).length).toBeGreaterThan(proofsBefore);
  });

  test('K06 R1-5: resetHubProof で DOM 要素に残った ?ticket= URL が回収される', async () => {
    const seen: Seen[] = [];
    const util = await boot(() => hub(seen));
    const attrs = new Map<string, string>([['src', '/api/avatar?ticket=9999999999.synthetic-ticket&size=32']]);
    const hrefAttrs = new Map<string, string>([['href', '/api/files-download?path=a.txt&ticket=9999999999.synthetic-ticket']]);
    const img = { getAttribute: (k: string) => attrs.get(k) ?? null, setAttribute: (k: string, v: string) => attrs.set(k, v) };
    const link = { getAttribute: (k: string) => hrefAttrs.get(k) ?? null, setAttribute: (k: string, v: string) => hrefAttrs.set(k, v) };
    const prevDoc = (globalThis as any).document;
    (globalThis as any).document = {
      querySelectorAll: (sel: string) => sel.includes('src') ? [img] : [link],
    };
    try {
      util.resetHubProof();
      expect(attrs.get('src')).toBe('/api/avatar?size=32');
      expect(hrefAttrs.get('href')).toBe('/api/files-download?path=a.txt');
    } finally {
      if (prevDoc === undefined) delete (globalThis as any).document;
      else (globalThis as any).document = prevDoc;
    }
  });
});
