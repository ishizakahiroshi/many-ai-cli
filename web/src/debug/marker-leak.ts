// marker-leak.ts — 一時観測専用。完了マーカーが画面（端末）へ隠れずに出た瞬間の記録。
//
// 症状: [MANY-AI-CLI-DONE] ... [/MANY-AI-CLI-DONE] のタグ文字列が端末に見えてしまう
// （2026-12-02 Codex の session で、修正 9ffaa297 のあとも再現）。
// 再現が不定期で、その場の端末のバイト列が残らないため、出た瞬間を後から調べられる形で残す。
//
// 拾い方は 2 通り（どちらか一方だけでは取りこぼす）:
//   marker.leak   隠す処理を通した直後のバイト列に、タグが残っていた
//   marker.screen 描画が終わった画面（xterm のバッファ）に、タグの文字が並んでいた。
//                 CLI が差分描画でタグを数回に分けて書くと、バイト列には一続きで現れない。
//                 利用者が見ているのは画面なので、こちらが最終的な判定になる
//
// 記録するもの（本文は残さない）:
//   - 直前までの入力バイト列。本文・パス・入力は読めない形にする
//     （制御文字と ESC シーケンスはそのまま、見える文字は「.」に潰す。タグだけ印を付ける）
//   - 隠す処理が持っていた状態（行頭か・ESC 解析の途中か・完了ブロック中か）
//   - 画面で見つけたときは、その行の何桁目にタグがあるか（行の文字も「.」に潰す）
//
// 残し方: ブラウザの「ダウンロード」へ JSON を 1 件ずつ保存する（1 ページ 10 件まで）。
// 控えとして localStorage にも直近 30 件を持つ。Hub への送信はしない。
// 保存先に出るファイル名は mai-marker-leak-<日時>.json。

import { registerProbeSink } from './probe.js';

export const MARKER_LEAK_CHANNEL = 'marker.leak';
export const MARKER_SCREEN_CHANNEL = 'marker.screen';

const CONTEXT_BYTES = 8192;
const TAIL_BYTES = 48;
const MAX_DOWNLOADS = 10;
const STORE_KEY = 'mai.markerLeak.records';
const STORE_LIMIT = 30;
const DEDUPE_MS = 2000;
const SCAN_INTERVAL_MS = 400;
const SEEN_LIMIT = 200;

const OPEN_TAG = '[MANY-AI-CLI-DONE]';
const CLOSE_TAG = '[/MANY-AI-CLI-DONE]';
const TAG_RE = /\[(\/?)MANY-AI-CLI-DONE\]/;

function toLatin1(bytes: ArrayLike<number>): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 4096) {
    s += String.fromCharCode(...Array.from({ length: Math.min(4096, bytes.length - i) }, (_, k) => bytes[i + k]));
  }
  return s;
}

/**
 * 見える文字（本文・パス・入力）を残さず、制御列と完了マーカーのタグだけを読める形にする。
 * バイト列でも、画面から読んだ 1 行の文字列でも受ける。
 */
export function maskForRecord(input: ArrayLike<number> | string): string {
  const text = typeof input === 'string' ? input : toLatin1(input);
  let out = '';
  let run = 0;
  const flush = (): void => {
    if (run > 0) out += run === 1 ? '.' : `.{${run}}`;
    run = 0;
  };
  let i = 0;
  while (i < text.length) {
    if (text.startsWith(OPEN_TAG, i)) { flush(); out += '<DONE-OPEN>'; i += OPEN_TAG.length; continue; }
    if (text.startsWith(CLOSE_TAG, i)) { flush(); out += '<DONE-CLOSE>'; i += CLOSE_TAG.length; continue; }
    const c = text.charCodeAt(i);
    if (c === 0x1b) {
      flush();
      if (text[i + 1] === '[') {
        let k = i + 2;
        while (k < text.length && text.charCodeAt(k) >= 0x20 && text.charCodeAt(k) <= 0x3f) k++;
        if (k < text.length) { out += '\\e' + text.slice(i + 1, k + 1); i = k + 1; continue; }
      }
      out += '\\e';
      i++;
      continue;
    }
    if (c === 0x0d) { flush(); out += '\\r'; i++; continue; }
    if (c === 0x0a) { flush(); out += '\\n'; i++; continue; }
    if (c === 0x09) { flush(); out += '\\t'; i++; continue; }
    if (c === 0x20) { flush(); out += '_'; i++; continue; }
    if (c < 0x20) { flush(); out += `\\x${c.toString(16).padStart(2, '0')}`; i++; continue; }
    run++;
    i++;
  }
  flush();
  return out;
}

/**
 * 画面へ渡すバイト列に、完了マーカーのタグが残っているか。
 * 折り返しや再描画の ESC・改行・空白がタグの途中に挟まっても拾えるよう、それらを除いて探す。
 */
export function findLeak(tail: ArrayLike<number>, out: ArrayLike<number>): 'open' | 'close' | null {
  const compact = toLatin1([...Array.from(tail), ...Array.from(out)])
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, '')
    .replace(/[\x00-\x20]/g, '');
  const m = TAG_RE.exec(compact);
  if (!m) return null;
  return m[1] === '/' ? 'close' : 'open';
}

export interface ScreenLineSource {
  length: number;
  getLine(index: number): { isWrapped: boolean; translateToString(trimRight?: boolean): string } | undefined;
}

export interface ScreenLeak {
  line: number;
  col: number;
  trigger: 'open' | 'close';
  masked: string;
}

/**
 * 描画済みの画面に、完了マーカーのタグの文字が並んでいる行を探す。
 * 端末の幅で折り返された行（isWrapped）は前の行へつないでから探す。
 */
export function findScreenLeaks(buf: ScreenLineSource, fromLine: number): ScreenLeak[] {
  const hits: ScreenLeak[] = [];
  let text = '';
  let first = -1;
  const close = (): void => {
    if (first < 0) return;
    const m = TAG_RE.exec(text);
    if (m) hits.push({ line: first, col: m.index, trigger: m[1] === '/' ? 'close' : 'open', masked: maskForRecord(text.replace(/\s+$/, '')) });
    text = '';
    first = -1;
  };
  for (let y = Math.max(0, fromLine); y < buf.length; y++) {
    const line = buf.getLine(y);
    if (!line) continue;
    if (!line.isWrapped) close();
    if (first < 0) first = y;
    text += line.translateToString(false);
  }
  close();
  return hits;
}

interface SessionState {
  input: number[];
  tail: number[];
  lastAt: number;
  states: unknown;
  seen: Set<string>;
  lastScanAt: number;
  timer: ReturnType<typeof setTimeout> | null;
}

const sessions = new Map<number, SessionState>();
let downloads = 0;

function stateFor(sessionId: number): SessionState {
  let st = sessions.get(sessionId);
  if (!st) {
    st = { input: [], tail: [], lastAt: 0, states: null, seen: new Set(), lastScanAt: 0, timer: null };
    sessions.set(sessionId, st);
  }
  return st;
}

function keep(buf: number[], add: ArrayLike<number>, limit: number): void {
  for (let i = Math.max(0, add.length - limit); i < add.length; i++) buf.push(add[i]);
  if (buf.length > limit) buf.splice(0, buf.length - limit);
}

function persist(record: Record<string, unknown>): void {
  try {
    const list = JSON.parse(localStorage.getItem(STORE_KEY) || '[]');
    list.push(record);
    while (list.length > STORE_LIMIT) list.shift();
    localStorage.setItem(STORE_KEY, JSON.stringify(list));
  } catch { /* observation only */ }
  if (downloads >= MAX_DOWNLOADS) return;
  try {
    const blob = new Blob([JSON.stringify(record, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `mai-marker-leak-${String(record.at).replace(/[:.]/g, '-')}.json`;
    a.style.display = 'none';
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
    downloads++;
  } catch { /* observation only */ }
}

registerProbeSink(MARKER_LEAK_CHANNEL, (_channel, fields) => {
  try {
    const sessionId = Number(fields.sessionId);
    const input = fields.input as Uint8Array;
    const out = fields.out as Uint8Array;
    const st = stateFor(sessionId);
    keep(st.input, input, CONTEXT_BYTES);
    st.states = { before: fields.before, after: fields.after };

    const trigger = findLeak(st.tail, out);
    keep(st.tail, out, TAIL_BYTES);
    if (!trigger) return;

    const now = Date.now();
    if (now - st.lastAt < DEDUPE_MS) return;
    st.lastAt = now;
    st.tail = [];
    persist({
      version: 2,
      at: new Date(now).toISOString(),
      sessionId,
      trigger: `stream-${trigger}`,
      states: st.states,
      inputContext: maskForRecord(st.input),
      outputTail: maskForRecord(out.length > CONTEXT_BYTES ? out.slice(out.length - CONTEXT_BYTES) : out),
    });
  } catch { /* observation only */ }
});

interface ScreenTerm {
  rows: number;
  cols: number;
  buffer: { active: ScreenLineSource & { baseY?: number; type?: string } };
}

function scanScreen(sessionId: number, term: ScreenTerm): void {
  const st = stateFor(sessionId);
  st.lastScanAt = Date.now();
  const buf = term.buffer.active;
  for (const hit of findScreenLeaks(buf, buf.length - term.rows * 2)) {
    // 同じ行を描き直すたびに記録しない（位置ではなく中身で見分ける。スクロールで位置は変わる）。
    if (st.seen.has(hit.masked)) continue;
    if (st.seen.size >= SEEN_LIMIT) st.seen.clear();
    st.seen.add(hit.masked);
    persist({
      version: 2,
      at: new Date().toISOString(),
      sessionId,
      trigger: `screen-${hit.trigger}`,
      screen: { line: hit.line, col: hit.col, cols: term.cols, rows: term.rows, baseY: buf.baseY, bufferType: buf.type, text: hit.masked },
      states: st.states,
      inputContext: maskForRecord(st.input),
    });
    return;
  }
}

registerProbeSink(MARKER_SCREEN_CHANNEL, (_channel, fields) => {
  try {
    const sessionId = Number(fields.sessionId);
    const term = fields.term as ScreenTerm;
    const st = stateFor(sessionId);
    if (st.timer) return;
    // 完了マーカーは出力の最後に来る。間引いた直後に出力が止まっても見逃さないよう、
    // 間引いた分は時間を置いて必ず 1 回見る。
    const wait = Math.max(0, SCAN_INTERVAL_MS - (Date.now() - st.lastScanAt));
    st.timer = setTimeout(() => {
      st.timer = null;
      try { scanScreen(sessionId, term); } catch { /* observation only */ }
    }, wait);
  } catch { /* observation only */ }
});
