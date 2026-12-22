import { afterEach, beforeEach, expect, test } from 'bun:test';
import ja from '../src/i18n/ja.json';

// はじめの案内（60 秒ツアー）が、辞書が届く前に始まって文言がキー名のまま出ないことを確かめる。
// 画面と同じ順でそろえる: app.ts が仮の window.t（キー名をそのまま返す）を入れる →
// app-entry.ts が initFirstRunTour() を呼ぶ → あとから辞書が届いて i18n-ready が来る。
// first-run-tour.ts は window / document にだけ触れるので、最小の偽物を置いて試す。

class FakeElement extends EventTarget {
  id = '';
  type = '';
  className = '';
  disabled = false;
  textContent = '';
  children: FakeElement[] = [];
  parent: FakeElement | null = null;
  readonly classList = { add: (name: string) => { this.className = `${this.className} ${name}`.trim(); } };
  private readonly attrs = new Map<string, string>();

  constructor(readonly tagName: string) { super(); }

  set innerHTML(_value: string) { this.children = []; this.textContent = ''; }
  setAttribute(name: string, value: string): void { this.attrs.set(name, value); }
  getAttribute(name: string): string | null { return this.attrs.get(name) ?? null; }
  hasAttribute(name: string): boolean { return this.attrs.has(name); }
  removeAttribute(name: string): void { this.attrs.delete(name); }
  append(...els: FakeElement[]): void { for (const el of els) this.appendChild(el); }
  appendChild(el: FakeElement): FakeElement { el.parent = this; this.children.push(el); return el; }
  remove(): void { if (this.parent) this.parent.children = this.parent.children.filter((el) => el !== this); }
  focus(): void {}
  allText(): string { return [this.textContent, ...this.children.map((child) => child.allText())].join(' '); }
}

const dict = ja as Record<string, string>;
let body: FakeElement;
let helpButton: FakeElement;

beforeEach(() => {
  body = new FakeElement('body');
  helpButton = new FakeElement('button');
  (globalThis as any).document = Object.assign(new EventTarget(), {
    body,
    documentElement: new FakeElement('html'),
    getElementById: (id: string) => (id === 'first-run-tour-btn' ? helpButton : null),
    createElement: (tag: string) => new FakeElement(tag),
  });
  // app.ts の 59 行目と同じ仮の関数。辞書が届くまではキー名をそのまま返す。
  // indexedDB は置かない（保存した状態が無い = 初めて開いた人として、ツアーが自動で開く）。
  (globalThis as any).window = { t: (key: string) => key };
});

afterEach(() => {
  delete (globalThis as any).window;
  delete (globalThis as any).document;
});

function i18nReady(): void {
  (globalThis as any).window.t = (key: string, vars?: Record<string, unknown>) => {
    let text = String(dict[key] ?? key);
    if (vars) for (const [k, v] of Object.entries(vars)) text = text.replaceAll(`{${k}}`, String(v));
    return text;
  };
  const doc = (globalThis as any).document;
  doc.documentElement.setAttribute('data-i18n-ready', '');
  doc.dispatchEvent(new Event('i18n-ready'));
}

const nextTask = () => new Promise((resolve) => setTimeout(resolve, 0));
const overlay = () => body.children.find((el) => el.id === 'first-run-tour');

test('辞書が届く前には始めず、届いてから訳した文で出す（キー名のまま出さない）', async () => {
  const { initFirstRunTour } = await import('../src/app/first-run-tour.ts');
  initFirstRunTour();
  await nextTask();
  expect(overlay()).toBeUndefined();
  expect(helpButton.getAttribute('aria-label')).toBeNull();

  i18nReady();
  await nextTask();
  expect(helpButton.getAttribute('aria-label')).toBe(dict.first_run_tour_open_tooltip);
  const text = overlay()?.allText() ?? '';
  expect(text).toContain(dict.first_run_tour_skip);
  expect(text).toContain(dict.first_run_tour_slide1_title);
  expect(text).toContain(dict.first_run_tour_next);
  expect(text).not.toContain('first_run_tour_');
});

function useCompletedTourState(): void {
  const request = { result: {}, onsuccess() {} };
  const stateRequest = { result: { completed: true }, onsuccess() {} };
  request.result = {
    transaction: () => ({
      objectStore: () => ({
        get: () => {
          queueMicrotask(() => stateRequest.onsuccess());
          return stateRequest;
        },
      }),
    }),
  };
  (globalThis as any).window.indexedDB = {
    open: () => {
      queueMicrotask(() => request.onsuccess());
      return request;
    },
  };
}

test('辞書の到着前に押したら待機し、到着後は完了済みでもツアーを開く', async () => {
  const { initFirstRunTour } = await import('../src/app/first-run-tour.ts');
  useCompletedTourState();
  initFirstRunTour();
  helpButton.dispatchEvent(new Event('click'));
  expect(helpButton.getAttribute('aria-busy')).toBe('true');
  expect(overlay()).toBeUndefined();

  i18nReady();
  await nextTask();
  expect(helpButton.getAttribute('aria-busy')).toBeNull();
  expect(overlay()?.allText()).toContain(dict.first_run_tour_slide1_title);
});

test('辞書到着後に初期化しても、自動表示とボタンが使える', async () => {
  const { initFirstRunTour } = await import('../src/app/first-run-tour.ts');
  i18nReady();
  initFirstRunTour();
  await nextTask();
  expect(helpButton.getAttribute('aria-label')).toBe(dict.first_run_tour_open_tooltip);
  expect(overlay()?.allText()).toContain(dict.first_run_tour_slide1_title);

  const escape = Object.assign(new Event('keydown', { cancelable: true }), { key: 'Escape' });
  (globalThis as any).document.dispatchEvent(escape);
  expect(overlay()).toBeUndefined();
  helpButton.dispatchEvent(new Event('click'));
  expect(overlay()?.allText()).toContain(dict.first_run_tour_slide1_title);
});
