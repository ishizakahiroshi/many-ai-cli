import { afterEach, expect, test } from 'bun:test';
import { createRequire } from 'node:module';
import { runInNewContext } from 'node:vm';
import { markdownSanitizeConfig } from '../src/app/markdown-sanitize';
import { isHttpUrl } from '../src/app/url-detect';
import { browserNodeGetters, domWindow, readSource } from './dom-harness';

// ローカルの Markdown のプレビュー（files-view.ts の renderMarkdown）の実コードを、本物の marked と
// 本物の DOMPurify（happy-dom の window に結んだもの）で動かす（監査 C37）。
const require = createRequire(import.meta.url);
const createDOMPurify = require('../src/vendor/purify.min.js');
const files = readSource('../src/app/files-view.ts');
const start = files.indexOf('  let markedBaseConfigured = false;');
const end = files.indexOf('  /**\n   * 各 <pre> ブロックを wrapper');
if (start < 0 || end < 0) throw new Error('renderMarkdown の範囲が見つからない');
const code = new Bun.Transpiler({ loader: 'ts' }).transformSync(files.slice(start, end));

const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => {
  for (const w of windows.splice(0)) await w.happyDOM.close();
});

function render(markdown: string, remote = false) {
  const window = domWindow();
  windows.push(window);
  browserNodeGetters(window);
  window.document.body.innerHTML = '<div id="action-bar"></div><form name="cookie"></form><div id="preview"></div>';
  const ctx: any = {
    escapeHtml: (s: unknown) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;'),
    findUrlCandidates: () => [],
    isHttpUrl,
    markdownSanitizeConfig,
    DOMPurify: createDOMPurify(window),
    crypto: globalThis.crypto,
    hljs: undefined, Array, Object, String, RegExp, JSON, Uint8Array, Set, Number,
  };
  runInNewContext(readSource('../src/vendor/marked.min.js'), ctx);
  runInNewContext(`${code}\nglobalThis.renderMarkdown = renderMarkdown;`, ctx);
  expect(ctx.DOMPurify.isSupported).toBe(true);
  const preview = window.document.getElementById('preview')!;
  preview.innerHTML = ctx.renderMarkdown(markdown, '', null, remote ? { remote: true } : {});
  return { window, preview };
}

const markdown = [
  '# Title',
  '',
  '<div id="action-bar">fake approval bar</div>',
  '',
  '<a name="top" href="https://example.com/">anchor</a> <img name="cookie" src="images/a.png" alt="x">',
  '',
  '<p id="model-picker-overlay">overlay</p>',
].join('\n');

for (const remote of [false, true]) {
  test(`${remote ? 'ssh 先' : 'この PC'} の Markdown から、id と name の付いた要素を作らない`, () => {
    const { window, preview } = render(markdown, remote);
    expect(preview.querySelector('[id]')).toBeNull();
    expect(preview.querySelector('[name]')).toBeNull();
    // 画面の部品は、文書の中の同じ名前の要素に取って代わられない。
    expect(window.document.getElementById('action-bar')?.parentElement).toBe(window.document.body);
    expect(window.document.querySelectorAll('#action-bar')).toHaveLength(1);
    expect(window.document.getElementById('model-picker-overlay')).toBeNull();
    // 文字は残る。
    expect(preview.textContent).toContain('fake approval bar');
    expect(preview.textContent).toContain('anchor');
  });
}

test('id と name を止めても、見出し・リンク・画像はそのまま描ける', () => {
  const { preview } = render('# Heading\n\n[web](https://example.com/a)\n\n![pic](images/a.png)');
  expect(preview.querySelector('h1')?.textContent).toBe('Heading');
  expect(preview.querySelector('a[href="https://example.com/a"]')).not.toBeNull();
  expect(preview.querySelector('img[src="images/a.png"]')).not.toBeNull();
});

test('この試験の DOMPurify は本当に属性を外している（id を止めない設定なら id が残る）', () => {
  const window = domWindow();
  windows.push(window);
  browserNodeGetters(window);
  const purify = createDOMPurify(window);
  expect(purify.sanitize('<div id="action-bar">x</div>')).toBe('<div id="action-bar">x</div>');
  expect(purify.sanitize('<div id="action-bar" onclick="x()">x</div>', { FORBID_ATTR: ['id'] })).toBe('<div>x</div>');
});

test('設定の表に id と name がある（この PC と ssh 先の両方）', () => {
  for (const remote of [false, true]) {
    const config = markdownSanitizeConfig(remote, 'data-md-self-link') as { FORBID_ATTR: string[] };
    expect(config.FORBID_ATTR).toContain('id');
    expect(config.FORBID_ATTR).toContain('name');
  }
});
