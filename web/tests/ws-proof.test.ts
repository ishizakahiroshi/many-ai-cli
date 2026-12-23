import { expect, test } from 'bun:test';
import { readSource } from './dom-harness';

// 画面の印（Hub が出した UI cookie）を WebSocket に載せる（followups の段 0）。Hub を起動し直すと
// 前の cookie は効かないので、WebSocket を開く前に token で取り直す。印の無い画面が危険度の高い
// 確認に答えようとすると、Hub は input_refused を返し、画面はその理由を出す。
const ws = readSource('../src/app/ws-client.ts');

test('WebSocket を開く前に、token で UI cookie を取り直す', () => {
  const connect = ws.slice(ws.indexOf('export function _connectWs()'), ws.indexOf('function _retryUnverified('));
  expect(connect).toContain('void refreshUiCookie().finally(() => {');
  expect(connect.indexOf('refreshUiCookie()')).toBeLessThan(connect.indexOf('_openWs();'));
  expect(ws).toContain("await apiFetch('/api/auth/status');");
});

test('Hub が危険度の高い確認への答えを断ったら、理由を出す', () => {
  expect(ws).toContain("if (m.type === 'input_refused') {");
  expect(ws).toContain("showToast(t('toast_input_refused_proof', { id: m.session_id }));");
  for (const lang of ['ja', 'en', 'vi']) {
    const text = JSON.parse(readSource(`../src/i18n/${lang}.json`)).toast_input_refused_proof;
    expect(typeof text).toBe('string');
    expect(text).toContain('{id}');
  }
});
