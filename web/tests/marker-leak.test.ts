import { describe, expect, test } from 'bun:test';
import { findLeak, findScreenLeaks, maskForRecord } from '../src/debug/marker-leak.js';

const enc = (s: string): Uint8Array => new TextEncoder().encode(s);

// xterm のバッファの代わり。cols 桁で折り返し、2 行目以降を isWrapped にする。
function screen(cols: number, lines: string[]) {
  const rows: Array<{ isWrapped: boolean; text: string }> = [];
  for (const line of lines) {
    if (line.length === 0) rows.push({ isWrapped: false, text: '' });
    for (let i = 0; i < line.length; i += cols) rows.push({ isWrapped: i > 0, text: line.slice(i, i + cols) });
  }
  return {
    length: rows.length,
    getLine: (y: number) => rows[y] && {
      isWrapped: rows[y].isWrapped,
      translateToString: () => rows[y].text.padEnd(cols, ' '),
    },
  };
}

describe('maskForRecord', () => {
  test('keeps escape sequences and tags, drops visible text', () => {
    const masked = maskForRecord(enc('\x1b[2;1H  • [MANY-AI-CLI-DONE] 秘密の本文 dir/sub/name.txt\r\n[/MANY-AI-CLI-DONE]'));
    expect(masked).toBe('\\e[2;1H__.{3}_<DONE-OPEN>_.{15}_.{16}\\r\\n<DONE-CLOSE>');
    expect(masked).not.toContain('sub');
    expect(masked).not.toContain('name');
  });

  test('collapses runs of visible bytes', () => {
    expect(maskForRecord(enc('abcd'))).toBe('.{4}');
    expect(maskForRecord(enc('a'))).toBe('.');
  });
});

describe('findLeak', () => {
  test('detects a tag that stayed in the output', () => {
    expect(findLeak([], enc('• [MANY-AI-CLI-DONE] 終わり'))).toBe('open');
    expect(findLeak([], enc('終わり [/MANY-AI-CLI-DONE]'))).toBe('close');
  });

  test('detects a tag split across chunks and wrapped by escapes', () => {
    expect(findLeak(Array.from(enc('[MANY-AI-C')), enc('LI-DONE]'))).toBe('open');
    expect(findLeak([], enc('[MANY-AI-\r\n\x1b[1G  CLI-DONE]'))).toBe('open');
  });

  test('ignores output without a tag', () => {
    expect(findLeak([], enc('完了サマリーだけ'))).toBeNull();
    expect(findLeak([], enc('[MANY-AI-CLI] 承認'))).toBeNull();
  });
});

describe('findScreenLeaks', () => {
  test('finds a tag drawn on screen and reports its column without the text', () => {
    const hits = findScreenLeaks(screen(80, ['• 本文', '', '  [MANY-AI-CLI-DONE] 秘密 [/MANY-AI-CLI-DONE]']), 0);
    expect(hits.length).toBe(1);
    expect(hits[0].line).toBe(2);
    expect(hits[0].col).toBe(2);
    expect(hits[0].trigger).toBe('open');
    expect(hits[0].masked).toBe('__<DONE-OPEN>_.{2}_<DONE-CLOSE>');
  });

  test('joins rows wrapped by the terminal width', () => {
    const hits = findScreenLeaks(screen(12, ['  [MANY-AI-CLI-DONE] done']), 0);
    expect(hits.length).toBe(1);
    expect(hits[0].line).toBe(0);
    expect(hits[0].trigger).toBe('open');
  });

  test('reports nothing when the tags were hidden', () => {
    expect(findScreenLeaks(screen(80, ['• 本文', '  完了サマリー']), 0)).toEqual([]);
  });

  test('scans only from the given line', () => {
    expect(findScreenLeaks(screen(80, ['[/MANY-AI-CLI-DONE]', '本文']), 1)).toEqual([]);
  });
});
