import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

// ファイルの編集中に、保存していない変更を確かめずに捨てないこと（監査 U9-B1）。
// path-links.ts のモーダルの開け閉めと、files-view.ts の isDirty / confirmDiscard の実コードを、
// 合成 DOM で動かす。Hub・ブラウザ・web/dist は使わない。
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
  className = '';
  parent: FakeNode | null = null;
  listeners = new Map<string, Function[]>();
  [key: string]: any;
  constructor(public tagName: string) {}
  appendChild(node: FakeNode) { node.parent = this; this.children.push(node); return node; }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); this.parent = null; }
  addEventListener(name: string, fn: Function) { this.listeners.set(name, [...(this.listeners.get(name) || []), fn]); }
  querySelector(selector: string): FakeNode | null {
    const cls = selector.replace(/^\./, '');
    for (const child of this.children) {
      if (child.className.split(/\s+/).includes(cls)) return child;
      const found = child.querySelector(selector);
      if (found) return found;
    }
    return null;
  }
}

function modalFixture() {
  const keyHandlers: Function[] = [];
  const body = new FakeNode('body');
  const ctx: any = {
    document: {
      body,
      createElement: (tag: string) => new FakeNode(tag),
      addEventListener: (_: string, fn: Function) => keyHandlers.push(fn),
      removeEventListener: (_: string, fn: Function) => { const i = keyHandlers.indexOf(fn); if (i >= 0) keyHandlers.splice(i, 1); },
    },
  };
  const links = read('../src/app/path-links.ts');
  runInNewContext(
    transpile(between(links, 'export let fileModalEl', '/** プレビューの起点').replace(/^export /gm, ''))
      + '\nglobalThis.api = { closeFileModal, openFileModalShell, modal: () => fileModalEl };',
    ctx,
  );
  const escape = () => { for (const fn of [...keyHandlers]) fn({ key: 'Escape', stopPropagation() {} }); };
  return { api: ctx.api, body, escape };
}

/** モーダルの本文に、編集中のプレビュー（files-view.ts の外部 API の形）を載せる。 */
function editingPreview(host: FakeNode, answer: boolean) {
  const state = { dirty: true, asked: 0 };
  host._filesPreview = {
    isEditing: () => state.dirty,
    isDirty: () => state.dirty,
    confirmDiscard: () => {
      if (!state.dirty) return true;
      state.asked++;
      if (!answer) return false;
      state.dirty = false;
      return true;
    },
  };
  return state;
}

describe('ファイルのモーダルは、保存していない編集を確かめずに捨てない', () => {
  test('Esc で閉じるとき、捨てないと答えたらモーダルも編集も残る', () => {
    const { api, escape } = modalFixture();
    const shell = api.openFileModalShell();
    const state = editingPreview(shell.body, false);
    escape();
    expect(state.asked).toBe(1);
    expect(api.modal()).not.toBeNull();
    expect(state.dirty).toBe(true);
  });

  test('背景のクリックでも同じ', () => {
    const { api } = modalFixture();
    const shell = api.openFileModalShell();
    const state = editingPreview(shell.body, false);
    const overlay = api.modal();
    for (const fn of overlay.listeners.get('click') || []) fn({ target: overlay });
    expect(state.asked).toBe(1);
    expect(api.modal()).toBe(overlay);
  });

  test('編集中のモーダルの上で別のファイルを開くとき、残すと答えたら新しい枠を作らない', () => {
    const { api, body } = modalFixture();
    const first = api.openFileModalShell();
    editingPreview(first.body, false);
    const closed: number[] = [];
    expect(api.openFileModalShell(() => closed.push(1))).toBeNull();
    expect(body.children.length).toBe(1);
    expect(closed.length).toBe(0);
  });

  test('捨てると答えたら閉じる。変更が無ければ聞かずに閉じる', () => {
    const { api, escape } = modalFixture();
    const shell = api.openFileModalShell();
    const state = editingPreview(shell.body, true);
    escape();
    expect(state.asked).toBe(1);
    expect(api.modal()).toBeNull();

    const again = api.openFileModalShell();
    const clean = editingPreview(again.body, false);
    clean.dirty = false;
    expect(api.closeFileModal()).toBe(true);
    expect(clean.asked).toBe(0);
    expect(api.modal()).toBeNull();
  });

  test('ssh 先のモーダル（プレビューの API が無い）は今までどおり閉じる', () => {
    const { api, escape } = modalFixture();
    let closed = 0;
    api.openFileModalShell(() => { closed++; });
    escape();
    expect(closed).toBe(1);
    expect(api.modal()).toBeNull();
  });
});

describe('FilesPreview の isDirty / confirmDiscard', () => {
  function previewFixture(answer: boolean) {
    const calls = { confirm: 0, exit: 0 };
    const ctx: any = {
      editMode: false,
      editTextarea: null as null | { value: string },
      editBaseContent: null as null | string,
      t: () => '',
      window: { confirm: () => { calls.confirm++; return answer; } },
    };
    ctx.exitEditMode = () => { calls.exit++; ctx.editMode = false; ctx.editTextarea = null; ctx.editBaseContent = null; };
    const source = read('../src/app/files-view.ts');
    runInNewContext(
      transpile(between(source, '    /** 編集中で、保存していない変更があるか。 */', '    function normalizeEditLineEndings'))
        + '\nglobalThis.api = { isDirty, confirmDiscard };',
      ctx,
    );
    return { ctx, calls, api: ctx.api };
  }

  test('変更のある編集は、断られたら残し、認められたら編集を終える', () => {
    const refused = previewFixture(false);
    Object.assign(refused.ctx, { editMode: true, editTextarea: { value: 'changed' }, editBaseContent: 'original' });
    expect(refused.api.isDirty()).toBe(true);
    expect(refused.api.confirmDiscard()).toBe(false);
    expect(refused.ctx.editMode).toBe(true);
    expect(refused.calls.exit).toBe(0);

    const accepted = previewFixture(true);
    Object.assign(accepted.ctx, { editMode: true, editTextarea: { value: 'changed' }, editBaseContent: 'original' });
    expect(accepted.api.confirmDiscard()).toBe(true);
    expect(accepted.calls).toEqual({ confirm: 1, exit: 1 });
    // 続けて呼んでも二度は聞かない
    expect(accepted.api.confirmDiscard()).toBe(true);
    expect(accepted.calls.confirm).toBe(1);
  });

  test('変更の無い編集・編集していないときは聞かない', () => {
    const f = previewFixture(false);
    Object.assign(f.ctx, { editMode: true, editTextarea: { value: 'same' }, editBaseContent: 'same' });
    expect(f.api.isDirty()).toBe(false);
    expect(f.api.confirmDiscard()).toBe(true);
    expect(f.calls.confirm).toBe(0);
    expect(f.api.confirmDiscard()).toBe(true);
  });

  test('別のファイルを読む・✕で閉じる・ツリーで選ぶ前に、確かめてから進む', () => {
    const source = read('../src/app/files-view.ts');
    const load = between(source, '    async function loadFile(absPath, relPath) {', 'const generation = ++loadGeneration;');
    expect(load).toContain('if (!confirmDiscard()) return;');
    const close = between(source, "    closeBtn.addEventListener('click', () => {", '++loadGeneration;');
    expect(close).toContain('if (!confirmDiscard()) return;');
    const select = between(source, '      onFileSelect: (node) => {', 'previewPaneEl._filesPreview.loadFile(node.absPath');
    expect(select).toContain('confirmDiscard()');
    expect(source).toMatch(/isEditing: \(\) => editMode,\s*\n(?:\s*\/\/.*\n)*\s*isDirty,\s*\n\s*confirmDiscard,/);
  });
});

describe('UTF-8 でないファイルは編集できない（監査 U4-B1）', () => {
  test('編集ボタンは Hub が editable を true と返したときだけ出る', () => {
    const source = read('../src/app/files-view.ts');
    expect(source).toContain('const canEdit = !data.truncated && !data.readOnly && data.editable === true;');
  });
});
