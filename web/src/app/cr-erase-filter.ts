// 単独 \r（CR）の直後へ \x1b[K（EL: Erase Line from cursor to right）を挿入する
// 表示用フィルタの純関数版。terminal.ts の filterBareCarriageReturnForDisplay から
// 状態の橋渡しのみ受けて呼ばれる。cursor-hide-filter.ts と同じ方式で、DOM/xterm 依存
// なしに node:test から検証できるようにしている。
//
// 挿入の目的:
// \r で行頭へ戻ったあと行末を消去しないと、短い上書きテキストの後ろに旧テキストの
// 末尾が残り、scrollback 上で混在して見える。\r\n（正常な改行ペア）の \r には挿入
// しない（不要かつ \n 前の空白消去になる）。
//
// \r が続いた後ろに \n が来る並び（\r\r\n など）にも挿入しない:
// Linux の PTY（ONLCR）は、アプリが書いた \r\n を \r\r\n にして流す。1 つ目の \r を
// 単独 CR と見て EL を入れると、main buffer に描いたばかりの行が毎行消える（Issue #56:
// Linux Hub で未ログインの Claude Code の初回画面が真っ白のまま・2026-12-09。実測の
// 20,773 バイトは \r\r\n が 222 個・それ以外の単独 CR が 0 個・?1049h なしで、
// xterm 134x40 へ流すと素の出力 32 行に対し EL 挿入後は 0 行だった）。
// そのため \r の並びはまとめて見て、並びの後ろが \n でないときだけ、並びの後ろへ EL を
// 1 回入れる（\r は何個続いても行頭へ戻るだけなので、上書きの残りを消す働きは変わらない）。
//
// alternate screen buffer（\x1b[?1049h 〜 \x1b[?1049l）中は挿入しない:
// この防御は「main buffer の scrollback に残留が化石化する」ことへの対策で、
// scrollback を持たない alt buffer では防御自体が不要。そのうえ Claude Code は
// alt buffer 上で「1 行描く → \r で行頭へ戻る → カーソル下移動で次の行」という
// 描き方をするため、\r の直後へ EL を入れると描いたばかりの行を毎回消してしまい、
// 画面がほぼ空になる（bugfix: Linux Hub の Claude ペイン黒画面・2026-09-01）。
// Linux の実測 PTY 出力で単独 CR 38 個 / LF 0 個。@xterm/headless 173x22 で再生した
// ところ、素の出力 674 文字に対し EL 挿入後は 73 文字（最下段のステータス行のみ）
// まで落ちた。alt 中の挿入をやめると 674 文字へ戻り、Codex（単独 CR 0 個）は
// 658 文字で不変だった。
// Windows Hub で露見しなかったのは ConPTY が画面を作り直して出すためで、実測した
// Windows のセッションログ 6 本はいずれも単独 CR が 0 個だった。
//
// \r の後ろが文字でなければ挿入しない（main buffer でも同じ描き方をする CLI がある）:
// 「1 行描く → \r → 位置だけ動かす」の \r は上書きではないので、EL を入れると描いた行が
// 空白になる。\r の後ろを、次に来る文字かカーソルの移動まで読み、文字のときだけ入れる。
// 間に挟まる色や表示の指定（ESC[0m・ESC[?25h など）は、行頭に居たままなので読み飛ばす。
// EL を入れる場所は今までどおり \r の直後（色の後ろへ入れると、行末までその背景色で塗られる）。
//
// alt 判定は xterm の buffer.active.type ではなく本ストリーム内の ?1049h/l を自前
// 追跡する（write キューの遅延でストリーム位置とずれるため。cursor-hide-filter.ts
// と同じ理由）。

import { altScreenMode } from './cursor-hide-filter.js';

const eraseLineSeq = new TextEncoder().encode('\x1b[K');
const asciiDecoder = new TextDecoder();

// \r の後ろが決まらないまま持ち越すバイト数の上限。終わらない制御の列を溜め続けないため。
const maxCarriedBytes = 4096;

export interface CarriageReturnFilterState {
  carry: Uint8Array;
  altScreen: boolean;
  /** \r は出し終えたが、後ろが文字かどうかがまだ決まっていない（文字が来たら、その手前で消す）。 */
  erasePending?: boolean;
}

// \r の後ろに来るもの 1 つ。text = 文字（上書き）/ color = 色の指定 / setting = 行頭に居たままの
// ほかの指定 / move = カーソルの移動・消去・画面の切り替えなど、上書きではないもの全部。
type Piece = { kind: 'text' | 'color' | 'setting' | 'move'; next: number };

// ESC[?…h / l のうち、カーソルか画面を動かすもの（80/132 桁・原点・代替画面・カーソルの復元）。
const movingPrivateModes = new Set(['3', '6', '47', '1047', '1048', '1049']);

function csiKind(params: string, final: string): Piece['kind'] {
  if (final === 'm') return 'color';
  if (final === 'h' || final === 'l') {
    return params.startsWith('?') && !params.slice(1).split(';').some((mode) => movingPrivateModes.has(mode))
      ? 'setting' : 'move';
  }
  // 1 桁目への移動は、行頭に居たまま。
  if (final === 'G') return /^[01]?$/.test(params) ? 'setting' : 'move';
  // 引数の無い ESC[s は位置の保存、記号付きの ESC[…u はキーボードの設定。引数の無い ESC[u は位置の復元。
  if (final === 's') return params === '' ? 'setting' : 'move';
  if (final === 'u') return /^[<=>?]/.test(params) ? 'setting' : 'move';
  // 問い合わせ・窓の題名・カーソルの形。
  return 'cntq'.includes(final) ? 'setting' : 'move';
}

/** i から始まる 1 つを見分ける。制御の列がまだ終わっていなければ null。 */
function readPiece(bytes: Uint8Array, i: number): Piece | null {
  const b = bytes[i];
  if (b === 0x0d) return { kind: 'color', next: i + 1 }; // \r は何個あっても行頭のまま
  if (b >= 0x09 && b <= 0x0c) return { kind: 'move', next: i + 1 }; // タブ・改行
  if (b !== 0x1b) return { kind: b < 0x20 || b === 0x7f ? 'setting' : 'text', next: i + 1 };
  if (i + 1 >= bytes.length) return null;
  const lead = bytes[i + 1];
  if (lead === 0x5b) { // ESC [
    let end = i + 2;
    while (end < bytes.length && bytes[end] >= 0x20 && bytes[end] <= 0x3f) end++;
    if (end >= bytes.length) return null;
    return { kind: csiKind(asciiDecoder.decode(bytes.subarray(i + 2, end)), String.fromCharCode(bytes[end])), next: end + 1 };
  }
  if (lead === 0x5d || lead === 0x50 || lead === 0x58 || lead === 0x5e || lead === 0x5f) { // ESC ] P X ^ _（題名・リンクなど）
    for (let end = i + 2; end < bytes.length; end++) {
      if ((bytes[end] === 0x07 && lead === 0x5d) || bytes[end] === 0x18 || bytes[end] === 0x1a) return { kind: 'setting', next: end + 1 };
      if (bytes[end] !== 0x1b) continue;
      if (end + 1 >= bytes.length) return null;
      return { kind: 'setting', next: bytes[end + 1] === 0x5c ? end + 2 : end };
    }
    return null;
  }
  if (lead >= 0x20 && lead <= 0x2f) { // ESC ( B など。文字集合の指定（ESC # だけは画面を描き換える）
    let end = i + 2;
    while (end < bytes.length && bytes[end] >= 0x20 && bytes[end] <= 0x2f) end++;
    if (end >= bytes.length) return null;
    return { kind: lead === 0x23 ? 'move' : 'setting', next: end + 1 };
  }
  // ESC 7（位置の保存）・ESC =・ESC >（テンキーの設定）
  return { kind: lead === 0x37 || lead === 0x3d || lead === 0x3e ? 'setting' : 'move', next: i + 2 };
}

/** \r の並びの後ろを、文字かカーソルの移動に当たるまで読む。end は、当たった所か、読めた所の終わり。 */
function readAfterCarriageReturn(bytes: Uint8Array, start: number): { followedBy: 'text' | 'move' | 'unknown'; end: number; colorOnly: boolean } {
  let end = start;
  let colorOnly = true;
  while (end < bytes.length) {
    const piece = readPiece(bytes, end);
    if (!piece) break;
    if (piece.kind === 'text' || piece.kind === 'move') return { followedBy: piece.kind, end, colorOnly };
    if (piece.kind === 'setting') colorOnly = false;
    end = piece.next;
  }
  return { followedBy: 'unknown', end, colorOnly };
}

export function filterBareCarriageReturnPure(
  bytes: Uint8Array,
  state: CarriageReturnFilterState,
): { out: Uint8Array; state: CarriageReturnFilterState } {
  const combined = new Uint8Array(state.carry.length + bytes.length);
  combined.set(state.carry, 0);
  combined.set(bytes, state.carry.length);

  const out: number[] = [];
  const pushRange = (from: number, to: number) => { for (let k = from; k < to; k++) out.push(combined[k]); };
  let altScreen = state.altScreen;
  let erasePending = state.erasePending || false;
  let i = 0;

  while (i < combined.length) {
    if (erasePending || combined[i] === 0x0d) {
      // \r の並び（\r\r\n の \r\r など）の終わりを探す。
      let runEnd = i;
      while (runEnd < combined.length && combined[runEnd] === 0x0d) runEnd++;
      const after = altScreen
        ? { followedBy: runEnd < combined.length ? 'move' : 'unknown', end: runEnd, colorOnly: true }
        : readAfterCarriageReturn(combined, runEnd);
      if (after.followedBy === 'unknown') {
        // 後ろが文字か \n か移動かは、次のチャンクまで決まらない。\r と色の指定だけなら、最後の \r から
        // 後ろを carry に残す。ほかの指定（カーソルの表示・同期描画の終わりなど）は、待たせると画面が
        // 止まって見えるので先に出し、終わっていない制御の列だけを残す。
        let carryFrom = after.colorOnly ? Math.max(i, runEnd - 1) : after.end;
        let pending = erasePending || !after.colorOnly;
        if (combined.length - carryFrom > maxCarriedBytes) {
          // 制御の列の途中で手放すときは、その中へ EL を挟まないよう、消すのをやめる。
          carryFrom = combined.length;
          pending = after.end === combined.length;
        }
        pushRange(i, carryFrom);
        return { out: new Uint8Array(out), state: { carry: combined.slice(carryFrom), altScreen, erasePending: pending } };
      }
      pushRange(i, runEnd);
      if (after.followedBy === 'text') {
        for (const b of eraseLineSeq) out.push(b);
      }
      pushRange(runEnd, after.end);
      erasePending = false;
      i = after.end;
      continue;
    }
    const mode = altScreenMode(combined, i);
    if (mode === 'partial') {
      return { out: new Uint8Array(out), state: { carry: combined.slice(i), altScreen, erasePending: false } };
    }
    if (mode !== undefined) altScreen = mode;
    out.push(combined[i]);
    i++;
  }

  return { out: new Uint8Array(out), state: { carry: new Uint8Array(0), altScreen, erasePending: false } };
}
