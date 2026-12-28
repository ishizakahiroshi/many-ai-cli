import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { createContext, runInContext } from 'node:vm';

const readSource = (relative: string) => readFileSync(resolve(import.meta.dir, relative), 'utf8');
const moduleBody = (source: string) => source.replace(/\bexport\s+/g, '').replace(/\s+as number\[\]/g, '');

const terminalSource = readSource('../src/app/terminal.ts');
const wsSource = readSource('../src/app/ws-client.ts');

test('再接続で再利用する端末のストリーム状態を初期化する', () => {
  const start = terminalSource.indexOf('function initialTerminalStreamState()');
  const end = terminalSource.indexOf('export function isTerminalAtBottom', start);
  const body = moduleBody(terminalSource.slice(start, end));
  const entry: any = {
    textDecoder: null,
    markerFilterCarry: new Uint8Array([1]),
    inMarkerBlock: true,
    markerLineStart: false,
    markerEscPhase: 2,
    screenClearSeqCarry: new Uint8Array([2]),
    eraseScrollbackFilterCarry: new Uint8Array([3]),
    crFilterCarry: new Uint8Array([4]),
    crFilterAltScreen: true,
    crFilterErasePending: true,
    mouseMode: { tracking: true, sgr: true },
    cursorHideFilterCarry: new Uint8Array([5]),
    inCursorHideBlock: true,
    cursorHideBlockBuf: [6],
    cursorHideHasAbsPos: true,
    cursorHideHasNewline: true,
  };
  const ctx: any = {
    terminals: new Map([[1, entry]]),
    TextDecoder,
    Uint8Array,
    initialMouseModeTrackerState: () => ({ tracking: false, sgr: false }),
  };
  createContext(ctx);
  runInContext(body, ctx);
  ctx.resetTerminalStreamState();

  expect(entry.markerFilterCarry.length).toBe(0);
  expect(entry.inMarkerBlock).toBe(false);
  expect(entry.markerLineStart).toBe(true);
  expect(entry.screenClearSeqCarry.length).toBe(0);
  expect(entry.eraseScrollbackFilterCarry.length).toBe(0);
  expect(entry.crFilterCarry.length).toBe(0);
  expect(entry.crFilterAltScreen).toBe(false);
  expect(entry.crFilterErasePending).toBe(false);
  expect(entry.mouseMode).toEqual({ tracking: false, sgr: false });
  expect(entry.cursorHideFilterCarry.length).toBe(0);
  expect(entry.inCursorHideBlock).toBe(false);
});

test('Hub 再接続時に履歴リセットの後で端末ストリーム状態を初期化する', () => {
  const start = wsSource.indexOf('if (terminals.size > 0 || chatHistory.size > 0)');
  const end = wsSource.indexOf('refreshSessionCards();', start);
  const body = moduleBody(wsSource.slice(start, end));
  const calls: string[] = [];
  const ctx: any = {
    terminals: new Map([[1, {}]]),
    chatHistory: new Map(),
    resetAllLocalSessionHistory: () => calls.push('history'),
    resetTerminalStreamState: () => calls.push('stream'),
  };
  createContext(ctx);
  runInContext(body, ctx);
  expect(calls).toEqual(['history', 'stream']);
});
