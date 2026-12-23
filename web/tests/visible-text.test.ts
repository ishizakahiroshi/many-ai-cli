import { afterEach, describe, expect, test } from 'bun:test';
import { hasInvisible, setVisibleText, showInvisible, visibleHtml } from '../src/app/visible-text';
import * as providerModel from '../src/app/provider-confirm-model';
import { domWindow, readSource } from './dom-harness';
import { runInNewContext } from 'node:vm';

// 見えない文字を U+XXXX の形で見せる共通の部品（visible-text.ts）と、それを使う承認カード（approval.ts）。
const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => {
  for (const w of windows.splice(0)) await w.happyDOM.close();
});

describe('共通の部品', () => {
  test('bidi と幅のない文字を U+ の形にし、ほかの文字は変えない', () => {
    expect(showInvisible('a\u202Eb\u2066c\u200Bd\uFEFF')).toBe('a⟦U+202E⟧b⟦U+2066⟧c⟦U+200B⟧d⟦U+FEFF⟧');
    expect(showInvisible('rm -rf ./build 日本語')).toBe('rm -rf ./build 日本語');
    expect(hasInvisible('x\u2069')).toBe(true);
    expect(hasInvisible('x')).toBe(false);
  });

  test('HTML へ埋める形は、U+ にしてから HTML の文字を逃がす', () => {
    expect(visibleHtml('<b a="1">&\u202E\'</b>')).toBe('&lt;b a=&quot;1&quot;&gt;&amp;⟦U+202E⟧&#39;&lt;/b&gt;');
    expect(visibleHtml(undefined)).toBe('');
  });

  test('provider の確認は同じ部品を使う（別の表を持たない）', () => {
    expect(providerModel.showInvisible).toBe(showInvisible);
    expect(providerModel.hasInvisible).toBe(hasInvisible);
    const model = readSource('../src/app/provider-confirm-model.ts');
    expect(model).not.toMatch(/\\u202A-\\u202E/);
  });

  test('要素に入れる形は、文字と title の両方を U+ の形にする', () => {
    const window = domWindow();
    windows.push(window);
    const el = window.document.createElement('span') as unknown as HTMLElement;
    setVisibleText(el, 'ok\u202Egnp', true);
    expect(el.textContent).toBe('ok⟦U+202E⟧gnp');
    expect(el.title).toBe('ok⟦U+202E⟧gnp');
  });
});

describe('承認カード（approval.ts）', () => {
  const source = readSource('../src/app/approval.ts');
  const slice = (from: string, to: string) => {
    const start = source.indexOf(from);
    const end = source.indexOf(to, start);
    if (start < 0 || end < 0) throw new Error(`cannot slice ${from}`);
    return source.slice(start, end);
  };
  const code = new Bun.Transpiler({ loader: 'ts' }).transformSync([
    slice('function setActionBtnText(', 'export function bindHighRiskApproval('),
    slice('function appendApprovalSummaryCard(', 'export function showBatchActionBar('),
  ].join('\n'));

  function cards() {
    const window = domWindow();
    windows.push(window);
    const ctx: any = { document: window.document, showInvisible };
    runInNewContext(`${code}\nglobalThis.api = { setActionBtnText, appendApprovalSummaryCard };`, ctx);
    return { document: window.document, api: ctx.api };
  }

  test('選択肢のボタンは見えない文字を U+ の形で出す', () => {
    const { document, api } = cards();
    const btn = document.createElement('button');
    api.setActionBtnText(btn, '1. Yes, run rm -rf \u202Etxt.exe');
    expect(btn.textContent).toBe('1. Yes, run rm -rf ⟦U+202E⟧txt.exe');
  });

  test('コマンドの要約・パス・生の文字も U+ の形で出す', () => {
    const { document, api } = cards();
    const bar = document.createElement('div');
    api.appendApprovalSummaryCard(bar, { risk: 'high', command: 'curl\u200B', paths: ['C:\\work\\a\u2066b'], raw: 'raw \u202E text' });
    expect(bar.querySelector('.approval-summary-command')?.textContent).toBe('curl⟦U+200B⟧ を実行してよいか');
    expect(bar.querySelector('.approval-path-badge')?.textContent).toBe('C:\\work\\a⟦U+2066⟧b');
    expect((bar.querySelector('.approval-path-badge') as HTMLElement).title).toBe('C:\\work\\a⟦U+2066⟧b');
    expect(bar.querySelector('.approval-summary-raw pre')?.textContent).toBe('raw ⟦U+202E⟧ text');
    expect(bar.innerHTML).not.toMatch(/[\u200B\u2066\u202E]/);
  });

  test('質問・前置き・一括と複数選択の文言も同じ部品を通す', () => {
    for (const fragment of [
      'body.textContent = showInvisible(text);',
      'qhead.textContent = showInvisible(question);',
      'txt.textContent = showInvisible(sec.title);',
      'lEl.textContent = showInvisible(batchShortText(opt));',
      "label.textContent = question ? `⚠ ${showInvisible(question)}` : t('approval_multi_label');",
      'text.textContent = showInvisible(summary);',
    ]) expect(source).toContain(fragment);
  });
});
