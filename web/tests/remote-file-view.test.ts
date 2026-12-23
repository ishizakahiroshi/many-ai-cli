import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { isHttpUrl } from '../src/app/url-detect';
import { markdownSanitizeConfig } from '../src/app/markdown-sanitize';

// remote-file-view.ts（ssh 先のファイルを読み取り専用で開く画面）と、それが使う files-view.ts の
// Markdown 変換（renderMarkdown の remote モード）の実コードを、合成 DOM / 合成 fetch で動かす。
// Hub・ブラウザ・web/dist は使わない。DOM が無いので、DOMPurify の実際の除去と scrubRemoteMarkdownDom の
// 属性の走査はここでは動かせない（その分は isAllowedRemoteAttribute の表と、renderMarkdown が DOMPurify へ渡す
// 設定で確かめる。jsdom を使った実物の確認は plan の検証欄に別に書く）。
const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const transpile = (code: string) => new Bun.Transpiler({ loader: 'ts' }).transformSync(code);
const between = (source: string, from: string, to: string) => {
  const start = source.indexOf(from);
  const end = source.indexOf(to, start);
  if (start < 0 || end < 0) throw new Error(`cannot slice ${from} .. ${to}`);
  return source.slice(start, end);
};

class FakeNode {
  children: FakeNode[] = [];
  className = ''; title = ''; src = ''; alt = ''; type = ''; textContent = '';
  dataset: Record<string, string> = {};
  attrs = new Map<string, string>();
  listeners = new Map<string, Function[]>();
  constructor(public tagName: string) {}
  appendChild(node: FakeNode) { this.children.push(node); return node; }
  append(...nodes: FakeNode[]) { this.children.push(...nodes); }
  replaceChildren(...nodes: FakeNode[]) { this.children = [...nodes]; this.textContent = ''; }
  setAttribute(key: string, value: string) { this.attrs.set(key, value); }
  addEventListener(name: string, fn: Function) { this.listeners.set(name, [...(this.listeners.get(name) || []), fn]); }
  querySelectorAll() { return []; }
  removeAttribute() {}
  all(): FakeNode[] { return [this, ...this.children.flatMap((child) => child.all())]; }
}

const encode = (text: string) => new TextEncoder().encode(text);

function fixture() {
  const toasts: Array<{ message: string; ms?: number }> = [];
  const fetches: string[] = [];
  const revoked: string[] = [];
  const rendered: Array<{ text: string; options: any }> = [];
  const state: { onClose: (() => void) | null; cancelled: number; closeCalls: number; body: FakeNode | null; signal: AbortSignal | null } =
    { onClose: null, cancelled: 0, closeCalls: 0, body: null, signal: null };
  let respond: () => Promise<any> = async () => ({ ok: false, status: 500, headers: { get: () => null }, json: async () => ({}) });

  const ctx: any = {
    t: (key: string, vars?: Record<string, unknown>) => (vars ? `${key}|${JSON.stringify(vars)}` : key),
    showToast: (message: string, _anchor?: unknown, ms?: number) => toasts.push({ message, ms }),
    apiFetch: async (url: string, init?: { signal: AbortSignal }) => { fetches.push(url); state.signal = init?.signal || null; return respond(); },
    basenameForPath: (p: string) => String(p).split('/').pop() || '',
    copyPathText: async () => {},
    closeFileModal: () => { state.closeCalls++; const fn = state.onClose; state.onClose = null; if (fn) fn(); },
    openFileModalShell: (onClose: () => void) => {
      state.onClose = onClose;
      state.body = new FakeNode('div');
      return { dialogEl: new FakeNode('div'), body: state.body };
    },
    FilesPreview: { renderMarkdown: (text: string, _base: string, _cb: unknown, options: any) => { rendered.push({ text, options }); return '<p>md</p>'; } },
    bindUrlLinksIn: () => {}, linkifyUrlsInElement: () => {}, openLightbox: () => {},
    document: { createElement: (tag: string) => new FakeNode(tag), importNode: (node: FakeNode) => node, querySelectorAll: () => [] },
    DOMParser: class { parseFromString() { return { body: { firstElementChild: new FakeNode('div') } }; } },
    URL: { createObjectURL: () => 'blob:synthetic-image', revokeObjectURL: (url: string) => revoked.push(url) },
    isHttpUrl,
    Blob, TextDecoder, AbortController, encodeURIComponent, Promise, Array, Number, String, JSON, Math,
  };
  ctx.isImagePath = undefined; ctx.isTextPath = undefined;
  // 種類の判定は path-links.ts の実物を使う（拡張子の表を写さない）。
  const links = read('../src/app/path-links.ts');
  runInNewContext(
    transpile(between(links, 'export function isImagePath', '// MANY-AI-CLI 内蔵プレビュー').replace(/^export /gm, ''))
      + '\nglobalThis.isImagePath = isImagePath; globalThis.isTextPath = isTextPath;',
    ctx,
  );
  const source = read('../src/app/remote-file-view.ts').replace(/^import .*;\r?$/gm, '').replace(/^export /gm, '');
  runInNewContext(
    transpile(source) + '\nglobalThis.api = { remoteViewKind, isRemoteViewablePath, isFetchableRemotePath, isAllowedRemoteAttribute, openRemoteFileView, REMOTE_VIEW_MAX_TEXT_BYTES, REMOTE_VIEW_MAX_IMAGE_BYTES };',
    ctx,
  );
  const response = (opts: { ok?: boolean; status?: number; body?: Uint8Array; headers?: Record<string, string>; json?: unknown } = {}) => {
    const bytes = opts.body || new Uint8Array();
    return {
      ok: opts.ok ?? true,
      status: opts.status ?? 200,
      headers: { get: (key: string) => opts.headers?.[key] ?? null },
      json: async () => opts.json ?? {},
      arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength),
      body: { cancel: async () => { state.cancelled++; } },
    };
  };
  return {
    api: ctx.api, toasts, fetches, revoked, rendered, state, response,
    setResponse(fn: () => Promise<any>) { respond = fn; },
    texts() { return state.body ? state.body.all().map((node) => node.textContent).filter(Boolean) : []; },
    find(predicate: (node: FakeNode) => boolean) { return state.body?.all().find(predicate); },
  };
}

describe('remote-file-view の種類の判定', () => {
  test('PC のプレビューと同じ分け方（.md は Markdown、文字は等幅、画像は画像、それ以外は開かない）', () => {
    const { api } = fixture();
    expect(api.remoteViewKind('/srv/a/report.md')).toBe('markdown');
    expect(api.remoteViewKind('/srv/a/REPORT.MD')).toBe('markdown');
    expect(api.remoteViewKind('/srv/a/notes.txt')).toBe('text');
    expect(api.remoteViewKind('/srv/a/Dockerfile')).toBe('text');
    expect(api.remoteViewKind('/srv/a/out.PNG')).toBe('image');
    expect(api.remoteViewKind('/srv/a/photo.jpeg')).toBe('image');
    expect(api.remoteViewKind('/srv/a/movie.mp4')).toBeNull();
    expect(api.remoteViewKind('/srv/a/tool.exe')).toBeNull();
    expect(api.remoteViewKind('/etc/hosts')).toBeNull();
    expect(api.isRemoteViewablePath('/srv/a/report.md')).toBe(true);
    expect(api.isRemoteViewablePath('/srv/a/movie.mp4')).toBe(false);
  });
});

describe('送り先のパスの規則（「取ってくる」と「開く」で共有）', () => {
  test('/ か ~/ で始まるファイルのパスだけ受ける', () => {
    const { api } = fixture();
    for (const ok of ['/srv/a.md', '~/out/a.png', '/a', '~/a']) expect(api.isFetchableRemotePath(ok)).toBe(true);
    for (const ng of ['', 'docs/a.md', './a.md', '/', '~/', '~', '/srv/dir/', 'C:\\a.txt', '/srv/a\u0000.md', '/srv/a\n.md', `/${'a'.repeat(4096)}`]) {
      expect(api.isFetchableRemotePath(ng)).toBe(false);
    }
  });
});

describe('端末のパスのメニュー（attachments.ts の remoteFetchMenuItems）', () => {
  // attachments.ts の実コード（開く・取ってくるの項目を作る部分）だけを取り出して動かす。
  function menu() {
    const f = fixture();
    const calls: Array<{ fn: string; args: unknown[] }> = [];
    const ctx: any = {
      t: (key: string, vars?: Record<string, unknown>) => (vars ? `${key}|${JSON.stringify(vars)}` : key),
      remoteAttachTarget: (id: number) => (id === 7 ? 'dev@host' : ''),
      remoteAttachIdentity: () => 'D:/synthetic keys/id_ed25519',
      readOnlyRemote: (id: number) => ({ target: id === 7 ? 'dev@host' : '', identity: 'D:/synthetic keys/id_ed25519' }),
      isFetchableRemotePath: f.api.isFetchableRemotePath,
      isRemoteViewablePath: f.api.isRemoteViewablePath,
      openRemoteFileView: async (...args: unknown[]) => { calls.push({ fn: 'open', args }); return true; },
      fetchRemoteFile: async (...args: unknown[]) => { calls.push({ fn: 'fetch', args }); return true; },
      Promise,
    };
    const attachments = read('../src/app/attachments.ts');
    const code = between(attachments, '/**\n * ssh 先のファイルを、ダウンロードせずに', 'function openRemoteFetchPopup').replace(/^export /gm, '');
    runInNewContext(`${transpile(code)}\nglobalThis.remoteFetchMenuItems = remoteFetchMenuItems;`, ctx);
    return { items: ctx.remoteFetchMenuItems as (id: number | null, path: string) => any[], calls };
  }

  test('開ける種類なら「開く」を先に、「取ってくる」を後に出す。開くは onFetch 付きで画面を呼ぶ', () => {
    const { items, calls } = menu();
    const list = items(7, '/srv/a.md');
    expect(list.map((item) => item.label.split('|')[0])).toEqual(['remote_view_menu', 'remote_fetch_menu']);
    list[0].action();
    expect(calls[0].fn).toBe('open');
    expect(calls[0].args.slice(0, 3)).toEqual([7, 'dev@host', '/srv/a.md']);
    expect((calls[0].args[3] as { identity: string }).identity).toBe('D:/synthetic keys/id_ed25519');
    (calls[0].args[3] as { onFetch: () => void }).onFetch();
    expect(calls[1]).toEqual({ fn: 'fetch', args: [7, '/srv/a.md'] });
    list[1].action();
    expect(calls[2]).toEqual({ fn: 'fetch', args: [7, '/srv/a.md'] });
  });

  test('開けない種類は「取ってくる」だけ。送り先が無い・相対パス・セッションなしは何も出さない', () => {
    const { items } = menu();
    expect(items(7, '/srv/data.zip').map((item) => item.label.split('|')[0])).toEqual(['remote_fetch_menu']);
    expect(items(8, '/srv/a.md')).toEqual([]);
    expect(items(7, 'docs/a.md')).toEqual([]);
    expect(items(null, '/srv/a.md')).toEqual([]);
  });
});

describe('ssh 先の Markdown に残してよい属性', () => {
  test('PC のファイルとして開かれうる URL・押すと PC のパスを開く印・on* は残さない', () => {
    const { api } = fixture();
    const ok = (tag: string, name: string, value: string) => api.isAllowedRemoteAttribute(tag, name, value);
    // 残してよいもの
    expect(ok('a', 'href', 'https://example.com/a')).toBe(true);
    expect(ok('a', 'href', 'HTTP://example.com/a')).toBe(true);
    expect(ok('img', 'src', 'data:image/png;base64,iVBORw0KGgo=')).toBe(true);
    expect(ok('p', 'class', 'x')).toBe(true);
    expect(ok('img', 'alt', '/api/files-asset?path=x')).toBe(true); // alt は文字でしかない
    // 残さないもの
    for (const value of ['docs/other.md', './other.md', '../x', '/etc/passwd', '/api/files-content?path=C:/s.txt', 'C:\\work\\s.txt', 'file:///C:/x', '#intro', 'javascript:alert(1)', 'mailto:a@example.com', '']) {
      expect(ok('a', 'href', value)).toBe(false);
    }
    expect(ok('img', 'src', '/api/files-asset?path=C%3A%2Fs.png')).toBe(false);
    expect(ok('img', 'src', 'images/a.png')).toBe(false);
    expect(ok('img', 'src', 'https://example.com/a.png')).toBe(false);
    expect(ok('img', 'src', 'data:image/svg+xml;base64,PHN2Zz4=')).toBe(false);
    expect(ok('img', 'srcset', 'https://example.com/a.png 2x')).toBe(false);
    expect(ok('video', 'src', 'https://example.com/a.mp4')).toBe(false);
    expect(ok('video', 'poster', 'https://example.com/a.png')).toBe(false);
    expect(ok('a', 'data-files-path-link', 'C:\\secret.txt')).toBe(false);
    expect(ok('a', 'data-files-rel-link', 'other.md')).toBe(false);
    // 処理済みに見せる印・自前のリンクの印も、文書からは残さない（data-* は名前で選ばず全部外す）
    expect(ok('a', 'data-url-link-bound', '1')).toBe(false);
    expect(ok('a', 'DATA-URL-LINK-BOUND', 'inert')).toBe(false);
    expect(ok('a', 'data-md-self-link', 'x-0')).toBe(false);
    expect(ok('p', 'data-files-skip-search', '')).toBe(false);
    expect(ok('a', 'onclick', 'x()')).toBe(false);
    expect(ok('use', 'xlink:href', '/api/x#a')).toBe(false);
    expect(ok('A', 'HREF', '/etc/passwd')).toBe(false);
  });

  test('http(s) の判定は bindUrlLinksIn と同じ isHttpUrl: `//` の直後が英数字でない行き先は残さない', () => {
    const { api } = fixture();
    for (const value of ['https://%65vil.example/login', 'https://@evil.example', 'https:///evil.example', '//evil.example']) {
      expect(api.isAllowedRemoteAttribute('a', 'href', value)).toBe(false);
    }
    expect(api.isAllowedRemoteAttribute('a', 'href', 'https://[::1]:8080/')).toBe(true);
  });
});

describe('FilesPreview.renderMarkdown の remote モード', () => {
  // files-view.ts の renderMarkdown の実コードを、本物の marked と DOMPurify の代役（渡された設定を記録）で動かす。
  function renderer() {
    const files = read('../src/app/files-view.ts');
    const code = transpile(between(files, '  let markedBaseConfigured = false;', '  /**\n   * 各 <pre> ブロックを wrapper'));
    const sanitizeConfigs: any[] = [];
    const ctx: any = {
      escapeHtml: (s: unknown) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;'),
      findUrlCandidates: () => [],
      isHttpUrl,
      markdownSanitizeConfig,
      DOMPurify: { isSupported: true, sanitize: (html: string, config: any) => { sanitizeConfigs.push(config); return html; } },
      crypto: globalThis.crypto,
      hljs: undefined, Array, Object, String, RegExp, JSON, Uint8Array, Set, Number,
    };
    runInNewContext(read('../src/vendor/marked.min.js'), ctx); // UMD: ctx.marked を定義する
    runInNewContext(`${code}\nglobalThis.renderMarkdown = renderMarkdown; globalThis.takeMarkdownSelfLinks = typeof takeMarkdownSelfLinks === 'function' ? takeMarkdownSelfLinks : undefined;`, ctx);
    return {
      render: ctx.renderMarkdown as (...args: unknown[]) => string,
      take: ctx.takeMarkdownSelfLinks as (root: unknown, selfLinks: { key: string; links: Array<{ kind: string; target: string }> }) => Array<{ el: FakeEl; link: { kind: string; target: string } }>,
      sanitizeConfigs,
    };
  }
  test('自前のリンクの仕組みを説明するコメントは、実在する関数の名前だけを指す', () => {
    const files = read('../src/app/files-view.ts');
    const named = new Set(files.match(/\b[a-z]\w*MarkdownSelfLinks?\b/g) ?? []);
    expect(named.size).toBeGreaterThan(0);
    for (const name of named) {
      expect(files).toContain(`function ${name}(`);
    }
  });

  const markdown = [
    '[web](https://example.com/a)',
    '[rel](docs/other.md)',
    '[abs](/etc/passwd)',
    '[win](C:\\work\\secret.txt)',
    '[file](file:///C:/work/secret.txt)',
    '[hub](/api/files-content?path=C:/secret.txt)',
    '![rel img](images/a.png)',
    '![hub img](/api/files-asset?path=C%3A%2Fsecret.png)',
    '![data img](data:image/png;base64,iVBORw0KGgo=)',
  ].join('\n\n');

  test('http(s) 以外のリンク・画像は、PC のファイルを開く形（<a data-files-*> / <img src>）にならない', () => {
    const { render } = renderer();
    const html = render(markdown, '', null, { remote: true });
    expect(html).toContain('<a href="https://example.com/a"');
    expect(html).not.toContain('data-files-rel-link');
    expect(html).not.toContain('data-files-path-link');
    expect(html).not.toMatch(/<a [^>]*href="(?!https?:\/\/)/); // http(s) 以外を指す <a> は無い
    expect(html).not.toMatch(/<img [^>]*src="(?!data:image\/)/); // data:image 以外の <img> は無い
    expect(html).not.toMatch(/(?:src|href)="\/api\//); // PC の Hub の API を指す属性は無い（title の文字として出るのは URL ではない）
    expect(html).toContain('<img src="data:image/png;base64,iVBORw0KGgo=" alt="data img">');
    // 文字は残る（読めなくならない）
    expect(html).toContain('>rel</span>');
    expect(html).toContain('rel img');
  });

  test('DOMPurify には http(s) だけを通す設定を渡し、動画・埋め込みなども禁止する', () => {
    const { render, sanitizeConfigs } = renderer();
    render('x', '', null, { remote: true });
    const config = sanitizeConfigs[0];
    const allowed = (url: string) => config.ALLOWED_URI_REGEXP.test(url);
    expect(allowed('https://example.com/')).toBe(true);
    for (const url of ['/api/files-content?path=x', 'docs/a.md', 'C:\\x', 'file:///C:/x', '#a', 'javascript:alert(1)']) expect(allowed(url)).toBe(false);
    for (const tag of ['video', 'audio', 'source', 'iframe', 'object', 'embed', 'svg', 'form', 'style']) expect(config.FORBID_TAGS).toContain(tag);
    for (const attr of ['srcset', 'poster', 'style']) expect(config.FORBID_ATTR).toContain(attr);
    expect(config.ADD_ATTR).not.toContain('data-files-path-link');
    expect(config.ADD_ATTR).not.toContain('data-files-rel-link');
  });

  test('通常のモード（PC のファイル）: 相対リンクとパスのリンクの行き先は属性に書かず、描くたびの鍵 + 表の番号だけを書く', () => {
    const { render, sanitizeConfigs } = renderer();
    const selfLinks = { key: '', links: [] as Array<{ kind: string; target: string }> };
    const html = render('[rel](a.md) [abs](/x/y.png) [win](C:\\work\\s.png) [web](https://example.com/)\n\n![i](images/a.png)', '', null, { selfLinks });
    expect(selfLinks.key).toMatch(/^[0-9a-f]{32}$/);
    expect(selfLinks.links).toEqual([
      { kind: 'rel', target: 'a.md' },
      { kind: 'path', target: '/x/y.png' },
      { kind: 'path', target: 'C:\\work\\s.png' },
    ]);
    expect(html).toContain(`<a href="#" data-md-self-link="${selfLinks.key}-0" class="files-md-link">rel</a>`);
    expect(html).toContain(`<a href="#" data-md-self-link="${selfLinks.key}-1" class="files-md-link">abs</a>`);
    expect(html).not.toContain('data-files-');
    expect(html).not.toContain('/x/y.png'); // 行き先は HTML に出ない
    expect(html).toContain('<img src="images/a.png" alt="i">');
    expect(sanitizeConfigs[0].ALLOWED_URI_REGEXP).toBeUndefined();
    // 鍵は描くたびに変わる（文書は描く前に決まっているので、鍵を書き込めない）
    const again = { key: '', links: [] };
    render('[rel](a.md)', '', null, { selfLinks: again });
    expect(again.key).not.toBe(selfLinks.key);
  });

  test('DOMPurify は data-* を既定で通さず、明示した属性だけ通す（文書が data-files-* や処理済みの印を書けない）', () => {
    const { render, sanitizeConfigs } = renderer();
    render('x', '', null);
    render('x', '', null, { remote: true });
    for (const config of sanitizeConfigs) {
      expect(config.ALLOW_DATA_ATTR).toBe(false);
      for (const name of config.ADD_ATTR) expect(['target', 'data-md-self-link']).toContain(name);
      for (const name of ['data-files-rel-link', 'data-files-path-link', 'data-files-skip-search', 'data-url-link-bound']) {
        expect(config.ADD_ATTR).not.toContain(name);
      }
    }
    expect(sanitizeConfigs[1].ADD_ATTR).not.toContain('data-md-self-link'); // ssh 先は自前のリンクを作らない
  });

  test('描いたあとに自前のリンクとして受け持つのは、鍵と番号が表に合う <a> だけ（文書が書いた印は外して受け持たない）', () => {
    const { render, take } = renderer();
    const selfLinks = { key: '', links: [] as Array<{ kind: string; target: string }> };
    render('[rel](a.md) [abs](/x/y.png)', '', null, { selfLinks });
    const genuine = new FakeEl('a', { href: '#', 'data-md-self-link': `${selfLinks.key}-1` });
    const forgedKey = new FakeEl('a', { href: '//evil.example/', 'data-md-self-link': '00000000000000000000000000000000-0' });
    const outOfRange = new FakeEl('a', { href: '#', 'data-md-self-link': `${selfLinks.key}-9` });
    const notNumber = new FakeEl('a', { href: '#', 'data-md-self-link': `${selfLinks.key}-0x` });
    const duplicate = new FakeEl('a', { href: 'https://evil.example/', 'data-md-self-link': `${selfLinks.key}-1` });
    const notAnchor = new FakeEl('area', { href: 'https://evil.example/', 'data-md-self-link': `${selfLinks.key}-0` });
    const all = [genuine, forgedKey, outOfRange, notNumber, duplicate, notAnchor];
    const got = take(fakeRoot(all), selfLinks);
    expect(got).toHaveLength(1);
    expect(got[0].el).toBe(genuine);
    expect(got[0].link).toEqual({ kind: 'path', target: '/x/y.png' });
    for (const el of all) expect(el.hasAttribute('data-md-self-link')).toBe(false); // 印は全部外す
    // 鍵の無い表（描いていない）では何も受け持たない
    const stale = new FakeEl('a', { href: '#', 'data-md-self-link': '-0' });
    expect(take(fakeRoot([stale]), { key: '', links: [{ kind: 'rel', target: 'a.md' }] })).toEqual([]);
  });

  test('http(s) に見えて isHttpUrl に合わない行き先は、どちらのモードでも押せるリンクにしない（文字は残す）', () => {
    const { render } = renderer();
    const md = '[docs](https://%65vil.example/login) [at](https://@evil.example) [ok](https://example.com/a)';
    for (const options of [undefined, { remote: true }]) {
      const html = render(md, '', null, options);
      expect(html).toContain('<a href="https://example.com/a"');
      expect(html).not.toContain('href="https://%65vil');
      expect(html).not.toContain('href="https://@');
      expect(html).not.toContain('data-files-path-link="https://'); // PC のパスとしても扱わない
      expect(html).toContain('<span class="files-md-link files-md-link--inert">docs</span>');
      expect(html).toContain('<span class="files-md-link files-md-link--inert">at</span>');
    }
  });

  test('DOMPurify には、画像の上に押せる行き先を置く map / area / usemap を禁止する設定を渡す', () => {
    const { render, sanitizeConfigs } = renderer();
    render('x', '', null);
    render('x', '', null, { remote: true });
    for (const config of sanitizeConfigs) {
      expect(config.FORBID_TAGS).toContain('map');
      expect(config.FORBID_TAGS).toContain('area');
      expect(config.FORBID_ATTR).toContain('usemap');
    }
  });

  test('DOMPurify には、文書の外の部品を押させる label / output と for を禁止する設定を渡す（監査 U9-S2）', () => {
    const { render, sanitizeConfigs } = renderer();
    render('x', '', null);
    render('x', '', null, { remote: true });
    for (const config of sanitizeConfigs) {
      expect(config.FORBID_TAGS).toContain('label');
      expect(config.FORBID_TAGS).toContain('output');
      expect(config.FORBID_ATTR).toContain('for');
    }
  });
});

describe('openRemoteFileView', () => {
  test('プレビュー取得にも指定した秘密鍵パスを渡す', async () => {
    const f = fixture();
    const identity = 'D:/synthetic keys/id_ed25519';
    f.setResponse(async () => f.response({ ok: false, status: 502, json: { detail: 'synthetic failure' } }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/a.md', { identity })).toBe(false);
    expect(new URL(f.fetches[0], 'http://localhost').searchParams.get('remote_identity')).toBe(identity);
  });

  test('送り先が無い・パスが / か ~/ で始まらない・開けない種類のときは、通信もモーダルも出さない', async () => {
    const f = fixture();
    expect(await f.api.openRemoteFileView(7, '', '/srv/a.md')).toBe(false);
    expect(await f.api.openRemoteFileView(7, 'dev@host', 'docs/a.md')).toBe(false);
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/tool.exe')).toBe(false);
    expect(f.toasts.map((toast) => toast.message.split('|')[0])).toEqual(['remote_fetch_no_target', 'remote_fetch_invalid', 'remote_view_unsupported']);
    expect(f.fetches).toEqual([]);
    expect(f.state.body).toBeNull();
  });

  test('Hub が失敗を返したら detail をトーストに出してモーダルを閉じる。PC のファイルを読む API は叩かない', async () => {
    const f = fixture();
    f.setResponse(async () => f.response({ ok: false, status: 404, json: { detail: 'no such file: /srv/a.md' } }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/a.md')).toBe(false);
    expect(f.fetches).toEqual(['/api/files-download?session=7&remote_target=dev%40host&path=%2Fsrv%2Fa.md']);
    expect(f.toasts).toHaveLength(1);
    expect(f.toasts[0].message).toBe('remote_view_failed|{"target":"dev@host","detail":"no such file: /srv/a.md"}');
    expect(f.state.closeCalls).toBe(1);
  });

  test('文字のファイルは等幅のまま文字として入れる（HTML として解釈しない）', async () => {
    const f = fixture();
    const text = '<script>alert(1)</script>\n[x](/etc/passwd)';
    f.setResponse(async () => f.response({ body: encode(text) }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/log.txt')).toBe(true);
    const pre = f.find((node) => node.tagName === 'pre');
    expect(pre?.textContent).toBe(text);
    expect(f.rendered).toEqual([]); // Markdown の変換は通らない
    expect(f.find((node) => node.tagName === 'a')).toBeUndefined();
  });

  test('.md は remote モードの変換を通す', async () => {
    const f = fixture();
    f.setResponse(async () => f.response({ body: encode('[abs](/etc/passwd)') }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/README.md')).toBe(true);
    expect(f.rendered).toEqual([{ text: '[abs](/etc/passwd)', options: { remote: true } }]);
  });

  test('大きすぎるものは描かず「取ってくる」を案内する。Content-Length で分かれば本文は読まない', async () => {
    const f = fixture();
    f.setResponse(async () => f.response({ headers: { 'Content-Length': String(f.api.REMOTE_VIEW_MAX_TEXT_BYTES + 1) } }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/big.log')).toBe(false);
    expect(f.state.cancelled).toBe(1);
    expect(f.texts().join('\n')).toContain('remote_view_too_large');
    expect(f.state.closeCalls).toBe(0);
  });

  test('文字として読めない中身（UTF-8 でない・NUL を含む）は描かず案内する', async () => {
    const f = fixture();
    f.setResponse(async () => f.response({ body: new Uint8Array([0x83, 0x65, 0x83, 0x58, 0x83, 0x67]) })); // Shift_JIS の「テスト」
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/sjis.txt')).toBe(false);
    expect(f.texts().join('\n')).toContain('remote_view_unreadable');
    f.setResponse(async () => f.response({ body: encode('abc\u0000def') }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/bin.txt')).toBe(false);
    expect(f.texts().join('\n')).toContain('remote_view_unreadable');
  });

  test('読み込み中に閉じたら通信を止め、あとから届いた中身は描かない', async () => {
    const f = fixture();
    let release: (value: unknown) => void = () => {};
    f.setResponse(() => new Promise((resolve) => { release = resolve; }));
    const opened = f.api.openRemoteFileView(7, 'dev@host', '/srv/a.md');
    await Promise.resolve();
    f.state.onClose?.(); // Esc・背景クリック・ほかのモーダルが開いたとき
    expect(f.state.signal?.aborted).toBe(true);
    release(f.response({ body: encode('late') }));
    expect(await opened).toBe(false);
    expect(f.rendered).toEqual([]);
  });

  test('画像は Blob URL で出し、閉じたら解放する', async () => {
    const f = fixture();
    f.setResponse(async () => f.response({ body: new Uint8Array([0x89, 0x50, 0x4e, 0x47]) }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/out.png')).toBe(true);
    const image = f.find((node) => node.tagName === 'img');
    expect(image?.src).toBe('blob:synthetic-image');
    expect(f.fetches[0]).not.toContain('files-asset');
    f.state.onClose?.();
    expect(f.revoked).toEqual(['blob:synthetic-image']);
  });
});

// url-links.ts の bindUrlLinksIn（Markdown プレビューを描いたあとにリンクのクリックを受け持つ）の実コードを、
// 合成 DOM で動かす。files-view.ts と remote-file-view.ts は、描いた要素をこの関数へ渡す。
// 決め（url-links.ts の冒頭・2026-07 監査 H5）: AI や文書が出した行き先を 1 クリックで開かせない。
// isHttpUrl に合う行き先は URL の全文を見せるポップアップへ、合わない行き先は押しても遷移させない。

const XLINK_NS = 'http://www.w3.org/1999/xlink';

class FakeEl {
  dataset: Record<string, string> = {};
  attrs = new Map<string, string>();
  nsAttrs = new Map<string, string>();
  listeners = new Map<string, Function[]>();
  constructor(public tagName: string, attrs: Record<string, string> = {}) {
    for (const [k, v] of Object.entries(attrs)) this.attrs.set(k, v);
  }
  getAttribute(name: string) { return this.attrs.has(name) ? this.attrs.get(name)! : null; }
  getAttributeNS(ns: string, name: string) { return this.nsAttrs.has(`${ns}|${name}`) ? this.nsAttrs.get(`${ns}|${name}`)! : null; }
  hasAttribute(name: string) { return this.attrs.has(name); }
  setAttribute(name: string, value: string) { this.attrs.set(name, value); }
  removeAttribute(name: string) { this.attrs.delete(name); }
  addEventListener(name: string, fn: Function) { this.listeners.set(name, [...(this.listeners.get(name) || []), fn]); }
  getBoundingClientRect() { return { left: 10, bottom: 20 }; }
  // 押したときにブラウザが遷移するか（どのリスナーも preventDefault しなければ遷移する）
  press(type = 'click', button = 0) {
    const ev = { button, clientX: 5, clientY: 6, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {} };
    for (const fn of this.listeners.get(type) || []) fn(ev);
    return { navigates: !ev.defaultPrevented };
  }
}

// querySelectorAll はセレクタを守る（`a[href]` のように属性を要求する書き方なら、属性の無い要素は返さない）。
function fakeRoot(children: FakeEl[]) {
  return {
    querySelectorAll(selector: string) {
      const parts = selector.split(',').map((s) => s.trim());
      return children.filter((el) => parts.some((part) => {
        const m = /^([a-z]*)(?:\[([a-z:-]+)\])?$/.exec(part);
        if (!m || (!m[1] && !m[2])) throw new Error(`unsupported selector in fake: ${part}`);
        return (!m[1] || el.tagName === m[1]) && (!m[2] || el.attrs.has(m[2]));
      }));
    },
  };
}

function load() {
  const popups: string[] = [];
  const ctx: any = {
    isHttpUrl,
    findUrlCandidates: () => [], splitUrlPieces: () => [],
    appendLinkedText: () => {}, copyPathText: async () => {},
    cancelPathPopupHideTimer: () => {},
    getOrCreatePathPopup: () => ({ innerHTML: '', hidden: true, appendChild: () => {} }),
    renderPathPopupItems: () => {},
    // showUrlPopup が URL の全文を出す head 要素に入れた文字を、出したポップアップとして記録する
    document: { createElement: () => ({ set textContent(v: string) { popups.push(v); } }) },
    window: { open: () => { throw new Error('must not open without the popup'); } },
    Array, String, Object,
  };
  const source = read('../src/app/url-links.ts').replace(/^import [\s\S]*?;\n/gm, '').replace(/^export /gm, '');
  runInNewContext(`${transpile(source)}\nglobalThis.api = { bindUrlLinksIn, markSelfHandledLink: typeof markSelfHandledLink === 'function' ? markSelfHandledLink : () => {} };`, ctx);
  return {
    bindUrlLinksIn: ctx.api.bindUrlLinksIn as (root: unknown) => void,
    markSelfHandledLink: ctx.api.markSelfHandledLink as (el: unknown) => void,
    popups,
  };
}

describe('bindUrlLinksIn: 1 クリックで外へ飛ばさない', () => {
  test('isHttpUrl に合う行き先は、遷移させずに URL の全文のポップアップを出す', () => {
    const { bindUrlLinksIn, popups } = load();
    const a = new FakeEl('a', { href: 'https://example.com/docs', target: '_blank' });
    bindUrlLinksIn(fakeRoot([a]));
    expect(a.press().navigates).toBe(false);
    expect(popups).toEqual(['https://example.com/docs']);
    expect(a.getAttribute('title')).toBe('https://example.com/docs');
  });

  test('http(s) に見えて isHttpUrl に合わない行き先（%エスケープ・空の userinfo）は押しても遷移しない', () => {
    const { bindUrlLinksIn, popups } = load();
    const links = ['https://%65vil.example/login', 'https://@evil.example', 'HTTPS://%2F%2Fevil.example'].map((href) => new FakeEl('a', { href, target: '_blank' }));
    bindUrlLinksIn(fakeRoot(links));
    for (const a of links) {
      expect(a.press().navigates).toBe(false);
      expect(a.press('auxclick', 1).navigates).toBe(false); // 中クリックで新しいタブにも開かせない
    }
    expect(popups).toEqual([]); // 形の合わない行き先はポップアップの「開く」にも載せない
  });

  test('生の HTML のプロトコル相対・javascript: の <a> は、target が無くても Hub のタブを遷移させない', () => {
    const { bindUrlLinksIn } = load();
    const links = ['//evil.example/', 'javascript:alert(1)', '#top'].map((href) => new FakeEl('a', { href }));
    bindUrlLinksIn(fakeRoot(links));
    for (const a of links) expect(a.press().navigates).toBe(false);
  });

  test('<area href> と SVG の <a xlink:href> も受け持つ', () => {
    const { bindUrlLinksIn, popups } = load();
    const area = new FakeEl('area', { href: 'https://evil.example/', shape: 'default' });
    const svgA = new FakeEl('a');
    svgA.nsAttrs.set(`${XLINK_NS}|href`, 'https://%65vil.example/');
    bindUrlLinksIn(fakeRoot([area, svgA]));
    expect(area.press().navigates).toBe(false);
    expect(popups).toEqual(['https://evil.example/']);
    expect(svgA.press().navigates).toBe(false);
  });

  test('呼び出し側が markSelfHandledLink で登録したリンクと、行き先の無い <a> には付けない。2 回呼んでも 1 つだけ', () => {
    const { bindUrlLinksIn, markSelfHandledLink } = load();
    const rel = new FakeEl('a', { href: '#' });
    const path = new FakeEl('a', { href: '#' });
    const plain = new FakeEl('a', { name: 'anchor' });
    const web = new FakeEl('a', { href: 'https://example.com/' });
    markSelfHandledLink(rel);
    markSelfHandledLink(path);
    const root = fakeRoot([rel, path, plain, web]);
    bindUrlLinksIn(root);
    bindUrlLinksIn(root);
    expect(rel.listeners.size).toBe(0);
    expect(path.listeners.size).toBe(0);
    expect(plain.listeners.size).toBe(0);
    expect(web.listeners.get('click')).toHaveLength(1);
  });

  test('文書が書いた印の属性（data-url-link-bound・data-files-*）では素通りしない', () => {
    const { bindUrlLinksIn, popups } = load();
    // 処理済みに見せかけた外向きのリンク
    const boundWeb = new FakeEl('a', { href: 'https://evil.example/login', 'data-url-link-bound': '1' });
    boundWeb.dataset.urlLinkBound = '1';
    const boundInert = new FakeEl('a', { href: '//evil.example/', 'data-url-link-bound': 'inert' });
    boundInert.dataset.urlLinkBound = 'inert';
    // 呼び出し側が自分で受けるリンクに見せかけたもの
    const fakeRel = new FakeEl('a', { href: '//evil.example/', 'data-files-rel-link': 'docs/a.md' });
    const fakePath = new FakeEl('a', { href: 'https://%65vil.example/', 'data-files-path-link': 'C:/x/y.png' });
    const fakeSelf = new FakeEl('a', { href: 'javascript:alert(1)', 'data-md-self-link': 'guess-0' });
    bindUrlLinksIn(fakeRoot([boundWeb, boundInert, fakeRel, fakePath, fakeSelf]));
    expect(boundWeb.press().navigates).toBe(false);
    expect(popups).toEqual(['https://evil.example/login']); // URL の全文を見せる確認を通る
    for (const a of [boundInert, fakeRel, fakePath, fakeSelf]) {
      expect(a.press().navigates).toBe(false);
      expect(a.press('auxclick', 1).navigates).toBe(false);
    }
    expect(popups).toHaveLength(1);
  });
});

describe('ssh 先の文書の画面: 押したリンクの標準の動きを止める', () => {
  test('文書が data-url-link-bound を書いた <a> も、画面の移動を止める', async () => {
    const f = fixture();
    f.setResponse(async () => f.response({ body: encode('[x](https://example.com/)') }));
    expect(await f.api.openRemoteFileView(7, 'dev@host', '/srv/a.md')).toBe(true);
    const content = f.find((node) => node.className === 'files-preview-markdown');
    const onClick = content?.listeners.get('click')?.[0];
    expect(onClick).toBeDefined();
    const press = (anchor: unknown) => {
      const ev = { target: { closest: () => anchor }, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
      onClick!(ev);
      return ev.defaultPrevented;
    };
    expect(press({ dataset: { urlLinkBound: '1' }, getAttribute: () => '1' })).toBe(true);
    expect(press({ dataset: {} })).toBe(true);
    expect(press(null)).toBe(false); // リンクでない所を押したときは何もしない
  });
});
