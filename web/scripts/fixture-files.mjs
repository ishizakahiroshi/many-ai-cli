// node --test で回す fixture の一覧。web/src/app/*-fixtures.ts から作る（手で並べない。監査 N37）。
import { readdir } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

// 元の file（web からの相対 path）。名前の順。組み立てずに bun で回すとき用。
export async function fixtureSources() {
  const names = await readdir(path.join(rootDir, 'src', 'app'));
  return names
    .filter((name) => /-fixtures\.(?:ts|js)$/.test(name) && !name.endsWith('.d.ts'))
    .sort()
    .map((name) => `./src/app/${name}`);
}

// 回す file（web からの相対 path）。名前の順。
export async function fixtureFiles() {
  return (await fixtureSources())
    .map((file) => path.join('dist', 'app', path.basename(file).replace(/\.ts$/, '.js')));
}
