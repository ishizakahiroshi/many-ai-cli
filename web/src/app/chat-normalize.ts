// チャットに入れる本文の軽い正規化（chat-history.ts から分けた。DOM に触らないので単体で試せる）。
//
// **この file の処理は、本文の長さに比例する時間で終わるように保つ。** 本文は AI の出力や
// 表示した file の中身で、長さも中身も選べない。受信のたびに（チャットを開いていなくても）走るので、
// 長さの二乗かかる処理が 1 つあると画面が止まる（監査 N34: 行末の空白を /\s+$/ で落としていて、
// 「文字 + 空白 20 万個 + 文字」の 1 行に 11 秒かかった）。先頭に固定していない正規表現で
// 「空白の並び + 行末」のような形を探さない。端を落とすのは trimEnd と下の走査で行う。

// Claude Code / Codex の「思考中」スピナー行を判定する。
// PTY を ANSI 除去しただけだと、思考中ステータス行
// （"✳ Imploring… (12s · ↑3.2k tokens · esc to interrupt)" 等）の再描画フレームが
// 大量に連結して残る。これらは会話本文ではないので 1 行まるごと落とす。
// 誤検出を避けるため、星形 dingbat（✢✳✶✷ U+2722–U+273F）と braille に絞り、
// ✓✗ など普通に使う記号は対象にしない。Go 側 sessionlog.IsThinkingNoiseLine と同義。
const SPINNER_ANIM_RE = /[✢-✿⠀-⣿]/;
const SPINNER_ANIM_RE_G = /[✢-✿⠀-⣿]/g;

export function isThinkingNoiseLine(line: unknown): boolean {
  const t = String(line == null ? '' : line).trim();
  if (!t) return false;
  const lower = t.toLowerCase();
  // 1) ステータスフッター（Claude/Codex とも "esc to interrupt" を必ず表示する）
  if (lower.includes('esc to interrupt')) return true;
  // 2) モード切替ヒント "auto mode on (shift+tab to cycle)"
  if (/shift\s*\+\s*tab to cycle/i.test(t)) return true;
  // 3) トークンバー "↑111.0k ↓764"
  if (t.includes('↑') && t.includes('↓')) return true;
  // 4) "thinking" + スピナーグリフ（思考アニメの再描画フレーム）
  if (lower.includes('thinking') && SPINNER_ANIM_RE.test(t)) return true;
  // 5) スピナーグリフが複数現れる断片（"Imp·rmpovri✶osviisng✶..." 等）
  const m = t.match(SPINNER_ANIM_RE_G);
  if (m && m.length >= 2) return true;
  return false;
}

// 先頭と末尾の改行を落とす（/^\n+|\n+$/g と同じ結果。末尾からの走査なので長さに比例する）。
function trimNewlines(s: string): string {
  let start = 0;
  let end = s.length;
  while (start < end && s.charCodeAt(start) === 10) start++;
  while (end > start && s.charCodeAt(end - 1) === 10) end--;
  return s.slice(start, end);
}

// 承認の印と完了の印（この file の文字としては分けて書く。印をそのまま書くと、画面の filter が本物と区別できない）。
const MARK = 'MANY-AI-CLI';
const DONE_OPEN = `[${MARK}-DONE]`;
const DONE_CLOSE = `[/${MARK}-DONE]`;
const APPROVAL_OPEN = `[${MARK}]`;
const APPROVAL_CLOSE = `[/${MARK}]`;

// 開始の印から、その後ろで最初の閉じの印までを落とす（/開始[\s\S]*?閉じ/g と同じ結果）。
// 監査 K08: 正規表現だと、閉じの無い開始の印ごとに末尾まで閉じを探し直し、開始の印が数万個並ぶと
// 長さの二乗の時間がかかった。ある開始の印の後ろに閉じが無ければ、それより後ろの開始の印にも
// 閉じは無いので、そこで残りをそのまま返す。前にだけ進むので、長さに比例する時間で終わる。
function stripBlocks(s: string, open: string, close: string): string {
  let out = '';
  let from = 0;
  for (;;) {
    const start = s.indexOf(open, from);
    if (start < 0) break;
    const end = s.indexOf(close, start + open.length);
    if (end < 0) break;
    out += s.slice(from, start);
    from = end + close.length;
  }
  return from === 0 ? s : out + s.slice(from);
}

// D15: 軽い正規化（行頭末 trim / prompt prefix 除去 / 連続空行圧縮）。
// コードブロック内（```...```）の trim はあえてしない。
export function normalizeChatText(raw: string | null | undefined): string {
  if (!raw) return '';
  // 承認の印のブロックと完了の印のブロックを除去
  // （承認マーカー・完了サマリーマーカーはチャットに表示しない。完了の印は -DONE 付きで
  //  別の文字列のため、承認の印に一致せず先に専用で除去する）
  const s = stripBlocks(stripBlocks(raw, DONE_OPEN, DONE_CLOSE), APPROVAL_OPEN, APPROVAL_CLOSE);
  const lines = s.split(/\r?\n/);
  const out: string[] = [];
  let inFence = false;
  let blankRun = 0;
  for (let line of lines) {
    const isFenceMarker = /^\s*```/.test(line);
    if (isFenceMarker) inFence = !inFence;
    // 思考中スピナーの再描画フレーム行を丸ごと落とす（コードフェンス内・フェンス行は対象外）
    if (!inFence && !isFenceMarker && isThinkingNoiseLine(line)) continue;
    if (!inFence) {
      // prompt prefix 除去（行頭のみ。行頭に固定した照合なので長さに比例する）
      line = line.replace(/^[\s]*[▌>$#]\s?/, '');
      // 行末の空白。trimEnd が落とす文字は正規表現の \s と同じ。
      line = line.trimEnd();
    }
    if (!inFence && line.trim() === '') {
      blankRun++;
      if (blankRun <= 1) out.push('');
    } else {
      blankRun = 0;
      out.push(line);
    }
  }
  return trimNewlines(out.join('\n'));
}
