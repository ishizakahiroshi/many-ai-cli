// 端末バッファ上のパス検出。DOM / xterm に依存しない純関数だけを置く。
// リンクポップアップや API 呼び出しは path-links.ts。

export type PathCandidate = {
  start: number;
  end: number;
  text: string;
};

export type PathWrapRow = {
  text: string;
  isWrapped: boolean;
  // 行頭から最後の空白でない文字までのセル幅。空白で埋めた行末は数えない。
  contentWidth: number;
};

// CLI が自分で入れた改行によるパス分断は、xterm の isWrapped では繋がらない。
// 1 本のパスが何行に割れても結合はするが、誤結合を抑える上限。
export const MAX_HARD_WRAP_EXTRA = 6;

// Nested repetitions here can backtrack exponentially on punctuation followed by
// an ordinary filename character. Link detection runs on the UI thread, so scan
// the suffix once instead, preserving the original end-anchor semantics.
function stripTrailingPathPunctuation(text: string): string {
  const last = /[,;:'"`<>\])}]$/.exec(text);
  if (!last) return text;
  let start = last.index;
  while (start > 0 && /[\s,;:'"`<>\])}]/.test(text[start - 1])) start--;
  return text.slice(0, start) + text.slice(last.index + 1);
}

// 拡張子の直後に（閉じ括弧・引用符・句読点を挟んで）全角/日本語が続くときの切り落とし。
// 「(/path/a.html)。画面で…」のように括弧や「。」「、」越しに日本語が続いても、そこで切る。
const EXT_THEN_CJK_RE = /(\.[a-zA-Z0-9]{1,15})[)\]}>'"`,;:]*\s*[　-ヿ㐀-鿿＀-￯].*$/u;

export function trimTerminalPathCandidate(path: string): string {
  let text = stripTrailingPathPunctuation(String(path || '').trim());
  // 拡張子の直後に全角/日本語が続く場合はそこで切る（相対パス・Unix 絶対パスにも適用）。
  // Windows 絶対パスは下の trimWindowsPathCandidate で同等処理を行う。
  text = text.replace(EXT_THEN_CJK_RE, '$1');
  if (/^[A-Za-z]:[\\/]/.test(text)) text = trimWindowsPathCandidate(text);
  text = stripTerminalLineSuffix(text);
  return text;
}

export function trimWindowsPathCandidate(path: string): string {
  let text = String(path || '');
  text = text.replace(/([\\/])\s+.*$/, '$1');
  text = text.replace(EXT_THEN_CJK_RE, '$1');
  text = stripWindowsDescription(text);
  if (/[A-Za-z]$/.test(text)) {
    let start = text.length - 1;
    while (start > 0 && /\s/.test(text[start - 1])) start--;
    if (start < text.length - 1) text = text.slice(0, start);
  }
  return stripTrailingPathPunctuation(text);
}

// Preserve the old whitespace + Japanese description suffix, including its
// non-multiline .* semantics, without retrying at every space in a long run.
function stripWindowsDescription(text: string): string {
  let lastLineBreak = -1;
  for (let i = text.length - 1; i >= 0; i--) {
    if (/[\r\n\u2028\u2029]/.test(text[i])) { lastLineBreak = i; break; }
  }
  for (let i = 0; i < text.length;) {
    if (!/\s/.test(text[i])) { i++; continue; }
    const start = i;
    while (i < text.length && /\s/.test(text[i])) i++;
    if (i > lastLineBreak && i < text.length && /[぀-ヿ㐀-鿿＀-￯]/u.test(text[i])) {
      return text.slice(0, start);
    }
  }
  return text;
}

export function stripTerminalLineSuffix(path: string): string {
  const text = String(path || '');
  return text.replace(/([^\s:]):\d+(?::\d+)?$/, '$1');
}

export function isAbsolutePath(path: string): boolean {
  return /^[A-Za-z]:[\\/]/.test(path) || path.startsWith('/');
}

// AI CLI が `file:///D:/...` の scheme を削った形（`/D:/...`）で出す Windows
// パスを、OS が受け付ける `D:/` へ畳む。Hub 側の scope::slash_disk と同じ段。
// 先頭 2 連続区切り（//host/... は別マシン名）は畳まない。
export function foldSlashDisk(path: string): string {
  return /^\/(?=[A-Za-z]:[\\/])/.test(path) ? path.slice(1) : path;
}

// Windows drive paths can appear with either backslashes or forward slashes
// in terminal output, e.g. D:\src\app.go or C:/example/project/README.md.
// バッククォートは Unix / 相対パスと同じく除外する（Markdown のコードスパン閉じをパスに含めない）。
// Consume each whitespace run once. Checking the next drive at every space
// would rescan the remaining run quadratically; the captures stay unchanged.
export const ABS_WIN_PATH_RE = /([A-Za-z]:[\\/](?:[^\s\x00-\x1f<>:"|?*(`]+|(?!\s+[A-Za-z]:[\\/])[^\S\x00-\x1f]+)+)/g;
// 空白を挟んだ説明文中の区切り（例: "hljs / highlight / prism"）を
// Unix 絶対パスとして誤検出しないよう、セグメント内の空白は許可しない。
export const ABS_UNIX_PATH_RE = /(\/[^\s\/\x00-\x1f"'<>`|(]+(?:\/[^\s\/\x00-\x1f"'<>`|(]*)*)/g;
// 日本語の文中では、パスの直前が全角の括弧・かぎ括弧になる（「…しました（docs/a.html）」）。
export const REL_PATH_RE = /(^|[\s([{"'`（「『【〔［｛〈《＜])((?:\.{1,2}[\\/]|[A-Za-z0-9_.-]+[\\/])(?:[^\s\x00-\x1f"'<>`|(]+[\\/])*[^\s\x00-\x1f"'<>`|(]+)/g;

// `Y/N` / `1/2` / `bash/zsh` 等を誤検出しないための post-filter。
// 受理条件: `./` `../` 始まり、またはセパレータ 2 個以上、または末尾拡張子あり。
export function isLikelyRelPath(path: string): boolean {
  if (!path) return false;
  if (/^\.{1,2}[\\/]/.test(path)) return true;
  const sepCount = (path.match(/[\\/]/g) || []).length;
  if (sepCount >= 2) return true;
  if (/\.[a-zA-Z0-9]{1,15}$/.test(path)) return true;
  return false;
}

export function isTerminalPathStartBoundary(text: string, start: number): boolean {
  if (start <= 0) return true;
  return /[\s([{"'`（「『【〔［｛〈《＜]/.test(text[start - 1] || '');
}

export function findPathCandidates(text: string): PathCandidate[] {
  const candidates: PathCandidate[] = [];
  for (const re of [ABS_WIN_PATH_RE, ABS_UNIX_PATH_RE]) {
    re.lastIndex = 0;
    let m: RegExpExecArray | null;
    while ((m = re.exec(text)) !== null) {
      if (re === ABS_UNIX_PATH_RE && !isTerminalPathStartBoundary(text, m.index)) continue;
      const pathStr = trimTerminalPathCandidate(m[1]);
      if (pathStr.length >= 3) candidates.push({ start: m.index, end: m.index + pathStr.length, text: pathStr });
    }
  }
  REL_PATH_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = REL_PATH_RE.exec(text)) !== null) {
    const pathStr = trimTerminalPathCandidate(m[2]);
    if (pathStr.length < 3) continue;
    if (!isLikelyRelPath(pathStr)) continue;
    candidates.push({ start: m.index + m[1].length, end: m.index + m[1].length + pathStr.length, text: pathStr });
  }
  candidates.sort((a, b) => a.start - b.start || b.end - a.end);
  const out: PathCandidate[] = [];
  for (const c of candidates) {
    if (out.some((x) => c.start < x.end && c.end > x.start)) continue;
    out.push(c);
  }
  return out;
}

const PATH_CONT_LINE_RE = /^[A-Za-z0-9._+\-]+(?:[\\/][A-Za-z0-9._+\-]+)*(?:\.[A-Za-z0-9]{1,15})?$/;
const INCOMPLETE_PATH_END_RE = /[-_.\\/]$/;

function trimWrapLine(text: string): string {
  return String(text || '').replace(/^[ \t]+/, '').replace(/[ \t]+$/g, '');
}

function stripTrailingWrapPunct(text: string): string {
  const value = String(text || '');
  let end = value.length;
  // 全角の閉じ括弧と句点（「12.html）。」）も、パスの一部ではない末尾として落とす。
  while (end > 0 && /[\s,;:'"`<>\])}）」』】〕］｝〉》＞。、，．]/.test(value[end - 1])) end--;
  return value.slice(0, end);
}

export function isPathContinuationText(text: string): boolean {
  const t = stripTrailingWrapPunct(trimWrapLine(text));
  if (!t) return false;
  if (/^[A-Za-z]:[\\/]/.test(t)) return false;
  if (t.startsWith('/')) return false;
  if (/^https?:/i.test(t)) return false;
  return PATH_CONT_LINE_RE.test(t);
}

export function looksLikePathWrapContinuation(
  prev: PathWrapRow,
  next: PathWrapRow,
  cols?: number,
): boolean {
  const nextText = trimWrapLine(next.text);
  if (!isPathContinuationText(nextText)) return false;
  const prevCore = stripTrailingWrapPunct(String(prev.text || '').replace(/[ \t]+$/g, ''));
  if (!prevCore) return false;
  const incomplete = INCOMPLETE_PATH_END_RE.test(prevCore);
  const fullWidth = cols != null && cols > 0 && prev.contentWidth >= cols;
  if (!incomplete && !fullWidth) return false;

  const candidates = findPathCandidates(prevCore);
  if (candidates.length === 0) {
    // 3 行以上に割れたときの中間行（例: "09-"）。パス先頭は持たない。
    return isPathContinuationText(prevCore);
  }
  const last = candidates[candidates.length - 1];
  return last.end >= prevCore.length;
}

export type WrapContinuation = (prev: PathWrapRow, next: PathWrapRow, cols?: number) => boolean;

// xterm の buffer.getLine() は内部が環状配列で、行数が上限まで埋まったバッファ（全画面 CLI の
// 代替画面、満杯のスクロールバック）では範囲外の index でも先頭側の行を返し、undefined にならない。
// そのまま expandLogicalPathLine に渡すと、折り返し行だけが続く画面で同じ行を回り続けて
// UI スレッドが止まる（2026-10-01 のフリーズ）。行数の範囲外は必ず null にする。
export function boundedRowGetter(
  length: number,
  read: (index: number) => PathWrapRow | null,
): (index: number) => PathWrapRow | null {
  return (index) => (index >= 0 && index < length ? read(index) : null);
}

// xterm の isWrapped は、文字が右端を越えて次の行へ送られた印。ところが文字が途中で終わった行の
// 次の行にも付いた画面があり、リンクが次の行の文まで伸びた（2026-10-09。印が付いた経緯は未確認）。
// 文字が右端に届いていない行は折り返していないので、印があってもつながない。
// 右端 1 マスの空きは許す（全角 1 文字が入らずに折り返すと、右端が 1 マス空く）。
function reachesRightEdge(row: PathWrapRow, cols?: number): boolean {
  if (cols == null || cols <= 0) return true;
  return row.contentWidth >= cols - 1;
}

// 右端に届いていない行の末尾の空白は、パスの一部ではない。行末まで空白で埋めて書く CLI の行は、
// xterm の translateToString(true) でも空白が残るので、そのまま次の行へつなぐと
// 「…2026-12-␣␣␣␣02.html」になり、空白を含むパスとして別の（存在しない）パスを送ってしまう。
// 右端に届いた行（Program Files の空白が折り返し位置に当たる場合など）は落とさない。
export function trimShortRowTail(text: string, contentWidth: number, cols?: number): string {
  if (cols == null || cols <= 0 || contentWidth >= cols - 1) return text;
  return String(text || '').replace(/[ \t]+$/, '');
}

// continues を差し替えると、パス以外（URL など）の折り返しも同じ手順で 1 本に戻せる。
export function expandLogicalPathLine(
  getRow: (index: number) => PathWrapRow | null,
  index: number,
  cols?: number,
  continues: WrapContinuation = looksLikePathWrapContinuation,
): { start: number; end: number } {
  if (index < 0 || !getRow(index)) return { start: Math.max(0, index), end: Math.max(0, index) };

  let start = index;
  let hardBack = 0;
  while (start > 0) {
    const cur = getRow(start);
    const prev = getRow(start - 1);
    if (!cur || !prev) break;
    if (cur.isWrapped && reachesRightEdge(prev, cols)) {
      start -= 1;
      continue;
    }
    // 印が付いていても右端に届いていない行は、印のない改行と同じに扱う（下の forward 側も同じ）。
    // 行末まで空白で埋めて書く CLI（Codex）は、次の行にも自動折り返しの印が付き、
    // ハイフンで割れたパスが先頭行だけで切れていた（2026-12-02）。続きの形をした行だけつなぐ。
    if (hardBack >= MAX_HARD_WRAP_EXTRA) break;
    if (continues(prev, cur, cols)) {
      start -= 1;
      hardBack += 1;
      continue;
    }
    break;
  }

  let end = index;
  let hardFwd = 0;
  while (true) {
    const cur = getRow(end);
    const next = getRow(end + 1);
    if (!cur || !next) break;
    if (next.isWrapped && reachesRightEdge(cur, cols)) {
      end += 1;
      continue;
    }
    if (hardFwd >= MAX_HARD_WRAP_EXTRA) break;
    if (continues(cur, next, cols)) {
      end += 1;
      hardFwd += 1;
      continue;
    }
    break;
  }
  return { start, end };
}

// 継続行の行頭にある空白のうち、パスの一部ではない分の長さ。
// CLI が自分で改行した行（isWrapped なし）の行頭インデントは全部落とす。
// xterm の自動折り返し（isWrapped あり）でも、CLI が字下げの空白を続けて書いた画面があり
//（Codex の箇条書きなど）、そのまま結合すると「F:/dir/␣␣file.txt」になって
// 「/」の直後の空白でパスが切れ、リンクが途中までになる（2026-11-11）。
// 折り返しの行は、前の行が区切り文字（/ か \）で終わるとき（ディレクトリ名は空白で始まらない）か、
// 空白が 2 つ以上続くとき（字下げ）だけ落とす。空白 1 つは「Program Files」のようにパスの一部かもしれない。
export function continuationIndentLength(prevText: string, text: string, isWrapped: boolean): number {
  const lead = (String(text || '').match(/^[ \t]*/) || [''])[0].length;
  if (lead === 0) return 0;
  if (!isWrapped) return lead;
  if (/[\\/]$/.test(String(prevText || '').replace(/[ \t]+$/, ''))) return lead;
  return lead >= 2 ? lead : 0;
}

export function joinPathWrapRowTexts(rows: PathWrapRow[], cols?: number): string {
  if (rows.length === 0) return '';
  const last = rows.length - 1;
  const head = (i: number) => (i < last ? trimShortRowTail(String(rows[i].text || ''), rows[i].contentWidth, cols) : String(rows[i].text || ''));
  let out = head(0);
  for (let i = 1; i < rows.length; i++) {
    const row = rows[i];
    const text = String(row.text || '');
    out += (i < last ? trimShortRowTail(text, row.contentWidth, cols) : text).slice(continuationIndentLength(rows[i - 1].text, text, row.isWrapped));
  }
  return out;
}
