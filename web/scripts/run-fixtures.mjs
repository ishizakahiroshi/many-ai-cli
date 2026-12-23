// dist の fixture（web/src/app/*-fixtures.ts を組み立てたもの）を node --test で全部回す。
//
// 以前は package.json の test に dist の path を手で並べていた。2 つの path の間の空白が
// 落ちて 1 語になり、その 2 本が回らないまま CI が成功していた（node --test は無い path を
// 黙って飛ばす。監査 N37）。一覧に入れ忘れた fixture も 3 本あった。
// ここでは一覧を src から作り（fixture-files.mjs）、組み立てた file が 1 本でも無ければ、
// 回す前に失敗させる。
//
// この file は読み込まれたら必ず回す（「直接起動されたときだけ回す」の判定を置かない。
// リンク越しの folder から起動すると判定が外れ、何も回さずに成功で終わるため）。
//
// --source を付けると、組み立てずに元の .ts を bun test で回す（dist に触らない。AI の確認と、公開の写しの検査用）。
import { access } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fixtureFiles, fixtureSources, rootDir } from './fixture-files.mjs';

const fromSource = process.argv.includes('--source');
const files = fromSource ? await fixtureSources() : await fixtureFiles();
if (files.length === 0) {
  console.error('fixture が 1 本も見つからない（web/src/app/*-fixtures.ts）');
  process.exit(1);
}
const missing = [];
for (const file of files) {
  try {
    await access(path.join(rootDir, file));
  } catch {
    missing.push(file);
  }
}
if (missing.length > 0) {
  console.error(`fixture が無い（--source でなければ、先に build する）:\n  ${missing.join('\n  ')}`);
  process.exit(1);
}
console.log(`fixture ${files.length} 本を回す`);
const [command, args] = fromSource ? ['bun', ['test', ...files]] : [process.execPath, ['--test', ...files]];
const result = spawnSync(command, args, { cwd: rootDir, stdio: 'inherit' });
if (result.error) console.error(`fixture を回せない: ${result.error.message}`);
process.exit(result.status ?? 1);
