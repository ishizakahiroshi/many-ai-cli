import { expect, test } from 'bun:test';
import { createContext, runInContext } from 'node:vm';
import { fakeClock, moduleBody, readSource } from './dom-harness';

// ブラウザは裏に置いたタブを止め、戻った瞬間に WebSocket を切る。つなぎ直して履歴が届くまでの間、
// 端末と一覧を空にせず直前の画面を残すこと、書きかけの入力を消さないことを確かめる。

const wsSource = readSource('../src/app/ws-client.ts');
const importedNames = (wsSource.match(/^import[\s\S]*?;$/gm) || []).flatMap((line) => {
  const names = /\{([\s\S]*?)\}/.exec(line);
  return names ? names[1].split(',').map((name) => name.trim()).filter(Boolean) : [];
});

class FakeSocket {
  static OPEN = 1; static CONNECTING = 0; static CLOSING = 2; static CLOSED = 3;
  static made: FakeSocket[] = [];
  readyState = 0;
  onopen: any; onclose: any; onmessage: any;
  constructor() { FakeSocket.made.push(this); }
  send() {}
  open() { this.readyState = 1; this.onopen(); }
  drop() { this.readyState = 3; this.onclose({ code: 1001 }); }
  receive(message: unknown) { this.onmessage({ data: JSON.stringify(message) }); }
}

async function boot() {
  FakeSocket.made = [];
  const clock = fakeClock();
  const calls: string[] = [];
  const elements = new Map<string, any>();
  const element = (id: string) => {
    if (!elements.has(id)) elements.set(id, Object.assign(new EventTarget(), { hidden: false, textContent: '', innerHTML: '', clientWidth: 0, clientHeight: 0, classList: { contains: () => true } }));
    return elements.get(id);
  };
  let held = false;
  const ctx: any = {};
  for (const name of importedNames) ctx[name] = () => undefined;
  Object.assign(ctx, {
    t: (key: string) => key, token: '', webSocketTicketQuery: () => '', isDetachedTabView: () => false,
    ensureHubVerified: async () => ({ outcome: 'no-token' }),
    sessions: new Map(), terminals: new Map([[2, {}]]), chatHistory: new Map(), autoDismissTimers: new Map(),
    activeSessionId: null, _elapsedTimerInterval: null, pendingAutoSwitch: false,
    CHAT_HISTORY_USER_TURN_MARKER: '\u0000', utf8Decoder: new TextDecoder(), utf8Encoder: new TextEncoder(),
    isReconnectHeld: () => held,
    setReconnectHeld: (next: boolean) => { held = next; calls.push(next ? 'hold' : 'release'); },
    set_activeSessionId: (id: number | null) => { ctx.activeSessionId = id; },
    renderSessionList: () => { calls.push('list'); },
    resetAllLocalSessionHistory: (keepScreen: boolean) => { calls.push(`reset:${keepScreen}`); },
    saveInputStateFor: (id: number) => { calls.push(`draft:${id}`); },
    preserveSessionListSelection: (action: () => void) => action(),
    activateSession: (id: number) => { ctx.activeSessionId = id; calls.push(`open:${id}`); },
    document: Object.assign(new EventTarget(), { hidden: false, getElementById: element }),
    window: new EventTarget(), navigator: {}, WebSocket: FakeSocket,
    location: { protocol: 'http:', host: '127.0.0.1:47777', search: '', reload() {} },
    URLSearchParams, Event, AbortSignal, console, Math, JSON, ...clock.api,
  });
  createContext(ctx);
  runInContext(moduleBody(wsSource), ctx);
  await clock.advance(0);
  const connect = async () => { await clock.advance(1000); const socket = FakeSocket.made.at(-1)!; socket.open(); return socket; };
  const snapshot = (socket: FakeSocket, ids: number[], hub = 'hub-a') => socket.receive({ type: 'snapshot', hub_instance: hub, sessions: ids.map((id) => ({ id, state: 'standby', cwd: 'C:\\work' })) });
  const first = await connect();
  snapshot(first, [1, 2]);
  ctx.activeSessionId = 2;
  element('terminal-area').innerHTML = 'last screen';
  calls.length = 0;
  return { clock, calls, ctx, connect, snapshot, first, area: () => element('terminal-area').innerHTML, held: () => held };
}

test('切れても直前の端末と一覧を残し、新しい一覧が届いたら同じセッションを開き直す', async () => {
  const hub = await boot();
  hub.first.drop();
  expect(hub.held()).toBe(true);
  expect(hub.area()).toBe('last screen');
  const next = await hub.connect();
  expect(hub.calls).toContain('reset:true');
  hub.calls.length = 0;
  hub.snapshot(next, [1, 2]);
  expect(hub.held()).toBe(false);
  expect(hub.area()).toBe('last screen');
  // 一覧を描けるようにしてから描き、書きかけを控えてから開き直す（逆だと書きかけが消える）。
  expect(hub.calls.filter((call) => /^(release|list|draft|open)/.test(call)).slice(0, 4)).toEqual(['release', 'list', 'draft:2', 'open:2']);
});

test('期限までにつながらなければ、切れたと分かるよう空にする', async () => {
  const hub = await boot();
  hub.first.drop();
  hub.ctx.ensureHubVerified = async () => ({ outcome: 'unreachable' });
  await hub.clock.advance(4900);
  expect(hub.area()).toBe('last screen');
  await hub.clock.advance(200);
  expect(hub.held()).toBe(false);
  expect(hub.area()).toBe('');
  expect(hub.calls.at(-1)).toBe('list');
});

test('切れている間に終わったセッションの画面は残さない', async () => {
  const hub = await boot();
  hub.first.drop();
  hub.snapshot(await hub.connect(), [1]);
  expect(hub.area()).toBe('');
});

test('Hub が起動し直していたら、番号の同じ別のセッションへ書きかけを渡さない', async () => {
  const hub = await boot();
  hub.first.drop();
  hub.snapshot(await hub.connect(), [1, 2], 'hub-b');
  expect(hub.calls.some((call) => call.startsWith('draft:'))).toBe(false);
});

test('残した表示は、履歴を書く直前に消し、書き終えるまでを 1 つの同期描画にする', () => {
  const terminal = readSource('../src/app/terminal.ts');
  const start = terminal.indexOf('export function writePTYChunk(');
  const body = moduleBody(terminal.slice(start, terminal.indexOf('// ---- バッファスキャン共通 ----', start)));
  const log: string[] = [];
  const term = {
    clear: () => { log.push('clear'); },
    write: (data: string | Uint8Array, done?: () => void) => { log.push(typeof data === 'string' ? JSON.stringify(data) : new TextDecoder().decode(data)); done?.(); },
  };
  const entry: any = { term, clearBeforeReplay: true };
  const same = (_id: number, bytes: Uint8Array) => bytes;
  const ctx: any = {
    terminals: new Map([[1, entry]]), sessions: new Map(), scanMouseModePure: () => null, initialMouseModeTrackerState: () => null,
    detectScreenClearSeqForAutoScroll: () => false, filterBareCarriageReturnForDisplay: same, filterCursorHideShowBlocksForDisplay: same,
    filterEraseScrollbackForDisplay: same, filterReverseVideoForDisplay: same, filterHubMarkersForDisplay: same,
    primeScrollbarVisibility() {}, hasPendingAltScrollNotch: () => false, updateAltScrollRail() {}, probe() {},
  };
  createContext(ctx);
  runInContext(body, ctx);
  ctx.writePTYChunk(1, term, new TextEncoder().encode('history'), () => log.push('done'));
  expect(log).toEqual(['"\\u001b[?2026h"', 'clear', 'history', '"\\u001b[?2026l"', 'done']);
  log.length = 0;
  ctx.writePTYChunk(1, term, new TextEncoder().encode('live'));
  expect(log).toEqual(['live']);
});
