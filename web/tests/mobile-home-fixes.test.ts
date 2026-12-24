import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (rel: string) => readFileSync(join(root, rel), 'utf8');

test('Esc with draft text keeps the input, and empty Esc still clears', () => {
  const app = read('src/app.ts');
  assert.match(app, /if \(!\(e\.key === 'Escape' && inputEl\.value !== ''\)\)/);
  assert.match(app, /inputEl\.value = ''; \/\/ TUI 操作中の誤入力を流さないようにクリア/);
});

test('phone running time uses started_at, and search filters recent cards', () => {
  const home = read('src/app/mobile-home.ts');
  const cards = read('src/app/session-cards.ts');
  const list = read('src/app/session-list.ts');
  assert.match(home, /elapsedMinutesSince\(id == null \? '' : sessions\.get\(id\)\?\.started_at\)/);
  assert.doesNotMatch(home, /mobile_status_running', \{ min: 0 \}/);
  assert.match(home, /stoppedCardsSection\(mobileHomeSearch\)/);
  assert.match(home, /stoppedCardsSection\(mobileDrawerSearch\)/);
  assert.match(home, /window\.refreshMobileElapsed = refreshMobileElapsed/);
  assert.match(cards, /sessionCardMatchesQuery\(card, options\.query \|\| ''\)/);
  assert.match(list, /window\.refreshMobileElapsed\?\.\(\)/);
});
