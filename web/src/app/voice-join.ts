// 音声入力の結果を、入力欄にすでにある文字へつなぐときの区切り。
//
// 区切りの半角空白を入れるのは、前後がどちらも英数字の語のとき（`hello` と `world`）だけ。日本語は
// 語のあいだに空白を書かないので、日本語の前後には入れない（「音声入力テスト」と「次の文です」は
// そのままつなぐ）。以前は確定のたびに末尾へ半角空白を足し、録音を始めるときにも空白で終わって
// いない入力欄へ足していたため、日本語では「音声入力テスト 次の文です 」になっていた（vtype Issue #5）。
//
// 規則は vtype の拡張機能の separatorBefore（packages/extension/src/content/controller.ts）と同じ。
// 片方だけ変えると、同じ話し方で拡張機能と many-ai-cli の結果が食い違う。

/** `before` の後ろに音声の `next` をつなぐときに挟む文字。`''` か `' '`。 */
export function voiceJoinSeparator(before: string, next: string): string {
  // 入力欄が空か、すでに空白・改行で終わっている。認識結果の側が空白で始まっているときも足さない。
  if (before === '' || /\s$/.test(before)) return '';
  if (next === '' || /^\s/.test(next)) return '';
  return /[A-Za-z0-9.,!?;:)'"]$/.test(before) && /^[A-Za-z0-9('"]/.test(next) ? ' ' : '';
}
