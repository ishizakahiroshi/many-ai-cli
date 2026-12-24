import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (rel: string) => readFileSync(join(root, rel), 'utf8');

test('running session close asks once, and automatic dismiss does not', () => {
  const list = read('src/app/session-list.ts');
  const app = read('src/app.ts');
  const ws = read('src/app/ws-client.ts');
  assert.match(list, /await confirmRunningDismiss\('dismiss_running_session_confirm'\)/);
  assert.match(list, /await confirmRunningDismiss\('dismiss_running_project_confirm'\)/);
  assert.match(list, /action: 'close'/);
  assert.match(list, /kind: 'danger'/);
  assert.match(list, /void dismissFromList\(s\.id\)/);
  assert.match(list, /void dismissGroupFromList\(groupSessions\.map\(s => s\.id\)\)/);
  assert.doesNotMatch(app, /appConfirm\([\s\S]{0,200}dismiss_running_session_confirm/);
  assert.doesNotMatch(ws, /dismiss_running_session_confirm/);
  assert.match(ws, /requestSessionDismiss\(s\.id\)/);
});

test('running close confirm text exists in every locale', () => {
  for (const locale of ['ja', 'en', 'vi']) {
    const dict = JSON.parse(read(`src/i18n/${locale}.json`));
    assert.equal(typeof dict.dismiss_running_session_confirm, 'string');
    assert.ok(dict.dismiss_running_session_confirm.length > 0);
    assert.equal(typeof dict.dismiss_running_project_confirm, 'string');
    assert.ok(dict.dismiss_running_project_confirm.length > 0);
  }
});
