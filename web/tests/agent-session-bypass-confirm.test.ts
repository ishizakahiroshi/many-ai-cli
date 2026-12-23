import { afterEach, describe, expect, test } from 'bun:test';
import { liveOrder, waitingSessions } from '../src/app/agent-session-model';
import { uiButtonClass } from '../src/app/ui-components';
import { domWindow, moduleBody, readSource, runModule, settle } from './dom-harness';

// 監査 2026-12-18 M4: エージェントセッション（app/agent-session.ts）を「許可の確認をスキップ」で
// 始めるときは、端末のセッションの「すべて許可」と同じ文で 1 度聞いてから送る。happy-dom の中で
// 画面の部品をそのまま動かし、Hub の応答は代役にする。
const code = moduleBody(readSource('../src/app/agent-session.ts'));

const windows: Array<ReturnType<typeof domWindow>> = [];
afterEach(async () => {
  for (const w of windows.splice(0)) await w.happyDOM.close();
});

function fixture() {
  const window = domWindow();
  windows.push(window);
  const posts: Array<Record<string, unknown>> = [];
  const apiFetch = async (path: string, init?: { method?: string; body?: string }) => {
    if ((init?.method || 'GET') === 'POST') {
      posts.push({ path, ...JSON.parse(init?.body || '{}') });
      // 始めたあとの会話の画面は、この試験の外。断られた形で返して一覧に留まる。
      return { ok: false, status: 400, json: async () => ({ error: 'synthetic_refusal' }) };
    }
    return { ok: true, status: 200, json: async () => ({ sessions: [], saved: [] }) };
  };
  const ui = runModule(code, window, {
    t: (key: string) => key,
    apiFetch,
    uiButtonClass,
    confirmationLabels: () => ({ question: 'ui_confirm_question', decline: 'ui_confirm_decline', accept: 'ui_confirm_accept' }),
    activeSessionId: null,
    sessions: new Map(),
    declaredProviderIds: () => ['synthetic-acp'],
    acpProviderIds: () => ['synthetic-acp'],
    onProviderDeclarationsChanged: () => () => {},
    providerIsAcp: () => true,
    providerLongLabel: (id: string) => id,
    applyEventsResponse: () => undefined,
    diffLines: () => [],
    emptyState: () => ({}),
    permissionAnswer: () => ({}),
    liveOrder,
    waitingSessions,
    Intl,
    Date,
    setTimeout,
    clearTimeout,
    // 許可を待つ会話の数の数え直し（30 秒ごと）は、この試験では進めない。
    setInterval: () => 0,
    queueMicrotask,
  }, ['openAgentSessions']);
  const doc = window.document;
  const form = () => doc.querySelector('form.agent-session-start') as any;
  const button = (text: string) =>
    Array.from(doc.querySelectorAll('button')).find((b: any) => b.textContent === text) as any;
  return {
    posts,
    open: async () => {
      ui.openAgentSessions();
      await settle();
      // happy-dom は、足した option の最初を select の値にしないので、人が選んだ形にする。
      (doc.querySelector('select[name="provider"]') as any).value = 'synthetic-acp';
    },
    form,
    bypass: () => doc.querySelector('input[name="bypass_permissions"]') as any,
    cwd: () => doc.querySelector('input[name="cwd"]') as any,
    start: () => button('agent_session_start'),
    confirmBox: () => doc.querySelector('[role="alertdialog"]') as any,
    button,
    submit: async () => {
      form().dispatchEvent(new window.Event('submit', { cancelable: true }));
      await settle();
    },
  };
}

describe('starting an agent session that skips permission checks', () => {
  test('asks first with the terminal bypass wording, and sends nothing until the person agrees', async () => {
    const f = fixture();
    await f.open();
    f.cwd().value = '/synthetic/project';
    f.bypass().checked = true;
    await f.submit();
    expect(f.posts).toHaveLength(0);
    const box = f.confirmBox();
    expect(box).not.toBeNull();
    expect(box.textContent).toContain('full_allow_confirm_message');
    expect(f.button('ui_confirm_accept').className).toBe(uiButtonClass('danger', 'compact'));
    expect(f.start().disabled).toBe(true);
    // 取りやめ: 何も送らず、もう一度押せる。
    f.button('ui_confirm_decline').click();
    await settle();
    expect(f.posts).toHaveLength(0);
    expect(f.confirmBox()).toBeNull();
    expect(f.start().disabled).toBe(false);
    // 二度目に「起動する」を押したときだけ送る。
    await f.submit();
    expect(f.posts).toHaveLength(0);
    f.button('ui_confirm_accept').click();
    await settle();
    expect(f.posts).toEqual([
      { path: '/api/acp/sessions', provider: 'synthetic-acp', cwd: '/synthetic/project', bypass_permissions: true },
    ]);
    expect(f.confirmBox()).toBeNull();
  });

  test('an ordinary start is sent without asking', async () => {
    const f = fixture();
    await f.open();
    f.cwd().value = '/synthetic/project';
    await f.submit();
    expect(f.confirmBox()).toBeNull();
    expect(f.posts).toEqual([
      { path: '/api/acp/sessions', provider: 'synthetic-acp', cwd: '/synthetic/project', bypass_permissions: false },
    ]);
  });
});
