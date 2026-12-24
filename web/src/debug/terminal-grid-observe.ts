// 一時観測: 全面描画の端末で、画面の格子と Hub へ送った寸法がずれた瞬間を残す。
// 会話の本文・入力・トークンは読まない。各行は右端の列番号だけを残す。
// sink が登録された debug ビルドだけで動く。通常ビルドではこのファイル自体が入らない。

import { registerProbeSink } from './probe.js';
import { apiFetch } from '../app/util.js';
import { providerFullFrameCursor } from '../app/provider-declarations.js';
import { activeSessionId, sessions, terminals } from '../app/state.js';
import { debugLastSentPtySize } from '../app/terminal.js';

const ENDPOINT = '/api/debug/terminal-grid-observe';
const MAX_POSTS = 600;
const SAMPLE_MS = 2000;

let posts = 0;
let lastSampleKey = '';
let timer: ReturnType<typeof setInterval> | null = null;

function occupiedColumns(term: any): number[] {
  const rows = Number(term?.rows) || 0;
  const cols = Number(term?.cols) || 0;
  const buffer = term?.buffer?.active;
  const top = Number(buffer?.viewportY) || 0;
  const occupied: number[] = [];
  for (let row = 0; row < rows; row += 1) {
    const line = buffer?.getLine?.(top + row);
    let last = -1;
    if (line && typeof line.getCell === 'function') {
      for (let col = 0; col < cols; col += 1) {
        const cell = line.getCell(col);
        const chars = cell && typeof cell.getChars === 'function' ? String(cell.getChars() || '') : '';
        if (chars.trim() !== '') last = col;
      }
    }
    occupied.push(last);
  }
  return occupied;
}

function cellSize(container: HTMLElement | null | undefined, cols: number, rows: number): { cellW: number; cellH: number } {
  const screen = container?.querySelector?.('.xterm-screen') as HTMLElement | null;
  const width = screen?.clientWidth ?? 0;
  const height = screen?.clientHeight ?? 0;
  return {
    cellW: cols > 0 && width > 0 ? Math.round((width / cols) * 100) / 100 : -1,
    cellH: rows > 0 && height > 0 ? Math.round((height / rows) * 100) / 100 : -1,
  };
}

function terminalTabVisible(): boolean {
  const area = document.getElementById('display-area');
  return !!area && area.classList.contains('mode-terminal');
}

function snapshot(sessionId: number, channel: string, extra: Record<string, unknown>): Record<string, unknown> | null {
  const session = sessions.get(sessionId);
  const provider = String(session?.provider || '');
  if (!providerFullFrameCursor(provider)) return null;
  const terminal = terminals.get(sessionId);
  const term = terminal?.term;
  if (!term) return null;
  const cols = Number(term.cols) || 0;
  const rows = Number(term.rows) || 0;
  const size = cellSize(terminal?.container, cols, rows);
  return {
    at: new Date().toISOString(),
    channel,
    sessionId,
    provider,
    cols,
    rows,
    elemW: terminal?.container?.clientWidth ?? -1,
    elemH: terminal?.container?.clientHeight ?? -1,
    cellW: size.cellW,
    cellH: size.cellH,
    lastSent: debugLastSentPtySize(sessionId),
    occupied: occupiedColumns(term),
    ...extra,
  };
}

function post(record: Record<string, unknown>): void {
  if (posts >= MAX_POSTS) return;
  posts += 1;
  void apiFetch(ENDPOINT, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(record),
  }).catch(() => {});
}

function record(channel: string, fields: Record<string, unknown>): void {
  const sessionId = Number(fields.sessionId) || 0;
  if (!sessionId) return;
  if (!terminalTabVisible() || Number(activeSessionId) !== sessionId) return;
  const extra: Record<string, unknown> = {};
  for (const key of ['prevCols', 'prevRows', 'forceVisualFit', 'suppressed', 'outcome', 'reason', 'ptyCols', 'ptyRows', 'applied']) {
    if (fields[key] !== undefined) extra[key] = fields[key];
  }
  const row = snapshot(sessionId, channel, extra);
  if (row) post(row);
}

for (const channel of ['geo.fit', 'geo.send', 'geo.apply', 'geo.scroll']) {
  registerProbeSink(channel, (_channel, fields) => {
    try { record(channel, fields); } catch { /* observation only */ }
  });
}

function sample(): void {
  try {
    if (!terminalTabVisible()) return;
    const sessionId = Number(activeSessionId) || 0;
    if (!sessionId) return;
    const row = snapshot(sessionId, 'geo.sample', {});
    if (!row) return;
    const key = JSON.stringify({
      sessionId: row.sessionId,
      cols: row.cols,
      rows: row.rows,
      elemW: row.elemW,
      elemH: row.elemH,
      cellW: row.cellW,
      cellH: row.cellH,
      lastSent: row.lastSent,
      occupied: row.occupied,
    });
    if (key === lastSampleKey) return;
    lastSampleKey = key;
    post(row);
  } catch { /* observation only */ }
}

if (typeof document !== 'undefined') {
  timer = setInterval(sample, SAMPLE_MS);
  void timer;
}
