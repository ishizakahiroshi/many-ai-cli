import { expect, test } from 'bun:test';
import xterm from '@xterm/headless';
import { filterBareCarriageReturnPure, type CarriageReturnFilterState } from '../src/app/cr-erase-filter';
import { filterCursorHideBlocksPure, type CursorHideFilterState } from '../src/app/cursor-hide-filter';

// cr-erase-filter を通したバイト列を、画面と同じ順（チャンクごとにふるいへ通し、状態を持ち越して
// xterm へ書く。terminal.ts の filterBareCarriageReturnForDisplay → writePTYChunk）で xterm に描かせ、
// 行が残るかを見る。バイト列の比較（cr-erase-filter-fixtures.ts）だけでは、描いた行が消えることまでは
// 分からない。データは合成の値だけ。

function cursorState(): CursorHideFilterState {
  return { carry: new Uint8Array(0), inBlock: false, blockBuf: [], hasAbsPos: false, hasNewline: false, altScreen: false };
}

const { Terminal } = xterm;
const encoder = new TextEncoder();

function chunked(bytes: Uint8Array, size: number): Uint8Array[] {
  const out: Uint8Array[] = [];
  for (let i = 0; i < bytes.length; i += size) out.push(bytes.slice(i, i + size));
  return out;
}

async function render(chunks: Uint8Array[], filtered: boolean): Promise<string[]> {
  const term = new Terminal({ cols: 60, rows: 12, scrollback: 100, allowProposedApi: true });
  let state: CarriageReturnFilterState = { carry: new Uint8Array(0), altScreen: false };
  for (const chunk of chunks) {
    let bytes = chunk;
    if (filtered) {
      const r = filterBareCarriageReturnPure(chunk, state);
      state = r.state;
      bytes = r.out;
    }
    if (bytes.length > 0) await new Promise<void>((resolve) => term.write(bytes, resolve));
  }
  const buf = term.buffer.active;
  const lines: string[] = [];
  for (let y = 0; y < buf.length; y++) lines.push(buf.getLine(y)?.translateToString(true) ?? '');
  term.dispose();
  while (lines.length > 0 && lines[lines.length - 1] === '') lines.pop();
  return lines;
}

test('代替画面の切替を分割しても行を消さず、再生後の解除で通常画面に戻る', async () => {
  for (const mode of ['47', '1047', '25;1049', '1049;25']) {
    const enter = encoder.encode(`\x1b[?${mode}h`);
    const exit = encoder.encode(`\x1b[?${mode}l`);
    const parts = chunked(enter, 1);
    expect(await render([...parts, encoder.encode('first\r\x1b[1Bsecond')], true)).toEqual(['first', 'second']);
    let state = cursorState();
    for (const part of parts) state = filterCursorHideBlocksPure(part, state).state;
    expect(state.altScreen).toBe(true);
    for (const part of chunked(exit, 1)) state = filterCursorHideBlocksPure(part, state).state;
    expect(state.altScreen).toBe(false);
    const replay = encoder.encode('\x1b[?1049h');
    expect(await render([replay, ...chunked(exit, 1), encoder.encode('long\rx')], true)).toEqual(['x']);
  }
});

test('カーソル非表示の間に届いた代替画面の終了列を描画側まで渡す', async () => {
  const start = encoder.encode('main\x1b[?1049h\x1b[?25l\x1b[1;1Hbusy\x1b[?10');
  const end = encoder.encode('49l\x1b[?25hnext');
  const first = filterCursorHideBlocksPure(start, cursorState());
  const last = filterCursorHideBlocksPure(end, first.state);
  expect(await render([first.out, last.out], true)).toEqual(['mainnext']);
});

// Linux の PTY（ONLCR）が流す形: アプリの \r\n が \r\r\n になる。alt screen には入らない。
const WELCOME_ROWS = [
  '\x1b[1mWelcome to the sample CLI\x1b[0m',
  '',
  '  Choose a login method:',
  '  \x1b[36m> 1. Account\x1b[0m',
  '    2. API key',
  '',
  '  Press Enter to continue',
];
const WELCOME = encoder.encode(WELCOME_ROWS.map((row) => `${row}\r\r\n`).join(''));

test('\\r\\r\\n で送られる main buffer の画面は、ふるいを通しても 1 行も消えない', async () => {
  const plain = await render([WELCOME], false);
  expect(plain.filter((line) => line.trim() !== '')).toHaveLength(5);
  // 1・2・3 は境目が \r の直後・\r\r の直後に必ず来る大きさ。1024 は 1 チャンクで届く場合。
  for (const size of [1, 2, 3, 7, 1024]) {
    expect(await render(chunked(WELCOME, size), true)).toEqual(plain);
  }
});

test('同じ流れの中でも、\\r で上書きした行の残りは消える', async () => {
  const stream = encoder.encode('downloading 100%\rdone\r\r\nnext line\r\r\n');
  expect(await render([stream], false)).toEqual(['doneloading 100%', 'next line']);
  for (const size of [1, 2, 3, 1024]) {
    expect(await render(chunked(stream, size), true)).toEqual(['done', 'next line']);
  }
});
