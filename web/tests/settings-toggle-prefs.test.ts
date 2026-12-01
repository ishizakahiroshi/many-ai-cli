import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

// 設定パネルのトグルの保存（PUT /api/user-prefs は全置換）が、現在値を読めなかったときに
// 空の値を元に送ってほかの設定を消さないこと（監査 U9-B2）。settings.ts の実コードを合成 fetch で動かす。
const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const transpile = (code: string) => new Bun.Transpiler({ loader: 'ts' }).transformSync(code);
const between = (source: string, from: string, to: string) => {
  const start = source.indexOf(from);
  const end = source.indexOf(to, start);
  if (start < 0 || end < 0) throw new Error(`cannot slice ${from} .. ${to}`);
  return source.slice(start, end);
};

type Call = { url: string; init?: { method?: string; headers?: Record<string, string>; body?: string } };

function fixture(getStatus: number, current: unknown) {
  const calls: Call[] = [];
  const ctx: any = {
    apiFetch: async (url: string, init?: Call['init']) => {
      calls.push({ url, init });
      if (!init || !init.method || init.method === 'GET') {
        return { ok: getStatus >= 200 && getStatus < 300, status: getStatus, json: async () => current };
      }
      return { ok: true, status: 200, json: async () => ({}) };
    },
    document: { getElementById: () => null },
    setStatusbarEnabled: () => {},
    JSON, Object,
  };
  const source = read('../src/app/settings.ts');
  runInNewContext(
    transpile(between(source, '// ---- トークン/コスト ステータスバー トグル ----', '// 設定パネルのトグルが DOM に存在する時点').replace(/^export /gm, ''))
      + '\nglobalThis.api = { saveTokenStatusbarPrefs };',
    ctx,
  );
  return { api: ctx.api, calls, puts: () => calls.filter((c) => c.init?.method === 'PUT') };
}

describe('ステータスバーのトグルの保存', () => {
  test('現在値の GET が失敗したら PUT しない（空の値でテンプレートなどを消さない）', async () => {
    for (const status of [401, 500, 502, 504]) {
      const f = fixture(status, {});
      await f.api.saveTokenStatusbarPrefs({ enabled: true });
      expect(f.puts().length).toBe(0);
    }
  });

  test('読めたときは今の値に重ねて送り、テンプレートは Hub 側を残すよう頼む', async () => {
    const current = { templates: [{ name: 'synthetic' }], token_statusbar: { enabled: false, segments: { cost: true } } };
    const f = fixture(200, current);
    await f.api.saveTokenStatusbarPrefs({ segments: { tokens: false } });
    const [put] = f.puts();
    expect(put).toBeDefined();
    expect(put.init?.headers?.['X-Template-Write']).toBe('preserve');
    const body = JSON.parse(put.init?.body || '{}');
    expect(body.templates).toEqual([{ name: 'synthetic' }]);
    expect(body.token_statusbar).toEqual({ enabled: false, segments: { cost: true, tokens: false } });
  });
});

describe('完了の通知のトグルの保存', () => {
  test('同じ保存の関数を使う（GET の失敗で空の値を送る書き方を残さない）', () => {
    const source = read('../src/app/settings.ts');
    const toggle = between(source, 'export function attachDoneSummaryNotifyToggle', '// ---- グローバルカスタムツールチップ');
    expect(toggle).toContain('saveUserPrefsField(');
    expect(source).not.toContain("res.ok ? await res.json() : {}");
  });
});
