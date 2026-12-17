// check-approval-rules-residue.mjs の試験。公開リポ（プロジェクトがリポジトリの直下）と、
// 開発の本拠地（プロジェクトが下の段 projects/many-ai-cli にある）の両方で、
// 配線の検査が通り、プロジェクトの根の CLAUDE.md の混入を見つけ、根の外のファイルは見ないことを確かめる。
import test from 'node:test';
import assert from 'node:assert/strict';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const SCRIPT = join(dirname(fileURLToPath(import.meta.url)), 'check-approval-rules-residue.mjs');
// 注入処理が書く形（コメント開始記号から始まる行）。旧名を部分文字列に持つので新旧どちらにも当たる。
const BLOCK_LINE = '<!-- many-ai-cli:approval-rules:start -->';
const WIRING = `const START: &str = "${BLOCK_LINE}";\nconst IMPORT: &str = "@~/.many-ai-cli/approval-rules.md";\n`;

function git(cwd, ...args) {
  const r = spawnSync('git', [
    '-c', 'user.name=residue-test', '-c', 'user.email=residue-test@example.com',
    '-c', 'commit.gpgsign=false', '-c', 'core.autocrlf=false', '-c', `core.hooksPath=${join(cwd, '.no-hooks')}`,
    ...args,
  ], { cwd, encoding: 'utf8' });
  assert.equal(r.status, 0, `git ${args.join(' ')}: ${r.stderr}`);
  return r.stdout;
}

function write(root, rel, text) {
  const file = join(root, rel);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, text);
}

// prefix: プロジェクトの根までのパス（'' なら直下）。返すのは [リポジトリの根, プロジェクトの根]。
function repo(prefix) {
  const top = mkdtempSync(join(tmpdir(), 'residue-test-'));
  const project = prefix ? join(top, prefix) : top;
  git(top, 'init', '-q');
  mkdirSync(join(project, 'scripts'), { recursive: true });
  copyFileSync(SCRIPT, join(project, 'scripts', 'check-approval-rules-residue.mjs'));
  write(project, 'rust/src/wrapper/approval_injection.rs', WIRING);
  write(project, 'CLAUDE.md', '# project rules\n');
  write(project, 'CHANGELOG.md', `the marker is named ${BLOCK_LINE.slice(5, -4)} in prose\n`);
  if (prefix) write(top, 'CLAUDE.md', '# monorepo rules\n');
  git(top, 'add', '-A');
  git(top, 'commit', '-q', '-m', 'base');
  return [top, project];
}

function check(project, args = [], cwd = project) {
  return spawnSync(process.execPath, [join(project, 'scripts', 'check-approval-rules-residue.mjs'), ...args], { cwd, encoding: 'utf8' });
}

for (const [layout, prefix] of [['flat (public repo)', ''], ['nested (projects/many-ai-cli)', join('projects', 'many-ai-cli')]]) {
  test(`${layout}: a clean tree passes both modes, from any working directory`, () => {
    const [top, project] = repo(prefix);
    try {
      for (const args of [['--all-tracked'], []]) {
        const r = check(project, args);
        assert.equal(r.status, 0, r.stderr);
        assert.match(r.stdout, /^OK:/);
      }
      const elsewhere = check(project, ['--all-tracked'], tmpdir());
      assert.equal(elsewhere.status, 0, elsewhere.stderr);
    } finally {
      rmSync(top, { recursive: true, force: true });
    }
  });

  test(`${layout}: an injected block in the project's CLAUDE.md is found in HEAD and in the index`, () => {
    const [top, project] = repo(prefix);
    try {
      write(project, 'CLAUDE.md', `# project rules\n${BLOCK_LINE}\n`);
      git(top, 'add', '-A');
      const staged = check(project);
      assert.equal(staged.status, 1);
      assert.match(staged.stderr, /^\s+CLAUDE\.md:2\s/m);
      git(top, 'commit', '-q', '-m', 'residue');
      const tracked = check(project, ['--all-tracked']);
      assert.equal(tracked.status, 1);
      assert.match(tracked.stderr, /^\s+CLAUDE\.md:2\s/m);
    } finally {
      rmSync(top, { recursive: true, force: true });
    }
  });
}

test('nested: files above the project root are not this project\'s files', () => {
  const [top, project] = repo(join('projects', 'many-ai-cli'));
  try {
    write(top, 'CLAUDE.md', `# monorepo rules\n${BLOCK_LINE}\n`);
    write(top, 'NOTES.md', `${BLOCK_LINE}\n`);
    git(top, 'add', '-A');
    assert.equal(check(project).status, 0);
    git(top, 'commit', '-q', '-m', 'outside');
    const r = check(project, ['--all-tracked']);
    assert.equal(r.status, 0, r.stderr);
  } finally {
    rmSync(top, { recursive: true, force: true });
  }
});

test('a renamed marker in the injection code fails the wiring check', () => {
  const [top, project] = repo(join('projects', 'many-ai-cli'));
  try {
    write(project, 'rust/src/wrapper/approval_injection.rs', 'const START: &str = "renamed";\n');
    git(top, 'add', '-A');
    git(top, 'commit', '-q', '-m', 'rename');
    const r = check(project, ['--all-tracked']);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /approval_injection\.rs/);
  } finally {
    rmSync(top, { recursive: true, force: true });
  }
});
