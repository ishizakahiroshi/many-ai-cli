// 画面の部品を、本物の DOM（happy-dom）の中で動かすための共通の道具。
//
// 部品のソースから import を外して Bun で JS にし、node:vm の中で動かす。import で受け取っていた
// 名前（apiFetch・t など）は、試験ごとに ctx に置いた代役で渡す。時計（setTimeout など）は
// 試験が進める偽物にして、120 秒・60 秒の待ちを待たずに確かめる。
// Hub・ブラウザ・web/dist は使わない。
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { Window } from 'happy-dom';

export function readSource(relative: string): string {
  return readFileSync(new URL(relative, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
}

// import 文（複数行も）と export の印を外し、TypeScript を JS にする。
export function moduleBody(source: string): string {
  const stripped = source
    .replace(/^import\s[\s\S]*?from\s+['"][^'"]+['"];[ \t]*$/gm, '')
    .replace(/^export\s+\{[^}]*\}(?:\s+from\s+['"][^'"]+['"])?;[ \t]*$/gm, '')
    .replace(/^export\s+/gm, '');
  return new Bun.Transpiler({ loader: 'ts' }).transformSync(stripped);
}

export interface FakeClock {
  now: number;
  timers: Map<number, { at: number; fn: () => void; every: number }>;
  advance(ms: number): Promise<void>;
  api: Record<string, unknown>;
}

// 試験が進める時計。advance(ms) で、その時刻までに来るタイマーを順に動かす。
export function fakeClock(start = 1_000_000): FakeClock {
  let seq = 0;
  const timers = new Map<number, { at: number; fn: () => void; every: number }>();
  const clock: FakeClock = {
    now: start,
    timers,
    async advance(ms: number) {
      const until = clock.now + ms;
      for (;;) {
        let nextId = 0;
        let next: { at: number; fn: () => void; every: number } | null = null;
        for (const [id, timer] of timers) {
          if (timer.at <= until && (!next || timer.at < next.at)) { next = timer; nextId = id; }
        }
        if (!next) break;
        clock.now = next.at;
        if (next.every > 0) next.at += next.every; else timers.delete(nextId);
        next.fn();
        // 毎秒の時計などで回数が多いので、ここでは Promise の続きだけを進める。
        for (let i = 0; i < 4; i += 1) await Promise.resolve();
      }
      clock.now = until;
      await settle();
    },
    api: {},
  };
  const add = (fn: () => void, ms: number, every: number) => {
    seq += 1;
    timers.set(seq, { at: clock.now + Math.max(0, Number(ms) || 0), fn, every });
    return seq;
  };
  clock.api = {
    setTimeout: (fn: () => void, ms?: number) => add(fn, ms ?? 0, 0),
    clearTimeout: (id: number) => { timers.delete(id); },
    setInterval: (fn: () => void, ms?: number) => add(fn, ms ?? 0, Math.max(1, Number(ms) || 1)),
    clearInterval: (id: number) => { timers.delete(id); },
    Date: Object.assign(function FakeDate(this: unknown, ...args: unknown[]) {
      return args.length ? new (Date as any)(...args) : new Date(clock.now);
    }, { now: () => clock.now }),
  };
  return clock;
}

// Promise の続きと、happy-dom の MutationObserver の知らせが届くまで待つ。
export async function settle(): Promise<void> {
  for (let i = 0; i < 6; i += 1) {
    await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

export function domWindow(url = 'http://127.0.0.1:47777/'): Window {
  return new Window({ url });
}

// DOMPurify は、文書に上書きされない読み方として Node.prototype の nodeName・nodeType・ownerDocument の
// getter を取り出して使う。ブラウザではその getter がどの節にも正しい値を返すが、happy-dom では
// 派生の型ごとに getter を持ち、Node.prototype の getter は空を返す（要素の名前が '' になり、全部が
// 消される）。ブラウザと同じ答えになるよう、Node.prototype の getter を派生の型の getter へつなぐ。
export function browserNodeGetters(window: Window): void {
  const nodeProto = (window as any).Node.prototype;
  for (const prop of ['nodeName', 'nodeType', 'ownerDocument']) {
    const base = Object.getOwnPropertyDescriptor(nodeProto, prop);
    Object.defineProperty(nodeProto, prop, {
      configurable: true,
      get(this: object) {
        let proto = Object.getPrototypeOf(this);
        while (proto && proto !== nodeProto) {
          const own = Object.getOwnPropertyDescriptor(proto, prop);
          if (own?.get) return own.get.call(this);
          proto = Object.getPrototypeOf(proto);
        }
        return base?.get?.call(this);
      },
    });
  }
}

// 部品の JS を、happy-dom の document と代役の名前を持つ vm の中で動かす。
export function runModule(code: string, window: Window, names: Record<string, unknown>, expose: string[]): Record<string, any> {
  const ctx: Record<string, any> = {
    window,
    document: window.document,
    location: window.location,
    navigator: window.navigator,
    HTMLElement: window.HTMLElement,
    HTMLDialogElement: window.HTMLDialogElement,
    MutationObserver: window.MutationObserver,
    KeyboardEvent: window.KeyboardEvent,
    Event: window.Event,
    getComputedStyle: (el: any) => window.getComputedStyle(el),
    CSS: { escape: (value: string) => String(value).replace(/[^\w-]/g, (ch) => `\\${ch}`) },
    console,
    ...names,
  };
  runInNewContext(`${code}\n;globalThis.__exposed = { ${expose.join(', ')} };`, ctx);
  return ctx.__exposed;
}
