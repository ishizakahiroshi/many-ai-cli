// 見えない文字を、見える形にして画面に出すための共通の部品（DOM に触れない）。
//
// 文字の並びを入れ替える制御文字（bidi）と、幅のない文字は、そのまま画面に出すと見えない。
// AI が出したコマンド・パス・指示文にこれが混ざると、本人が読んだ並びと、実際に送られる・
// 実行される並びが食い違っても気づけない。確認の画面（承認カード・子の起動・relay・
// AI CLI の追加）では、表示する文字だけを `⟦U+XXXX⟧` の形に置き換えて見せる。
// 送る値・実行する値は変えない（置き換えるのは表示用の文字列だけ）。
const INVISIBLE = /[­͏؜ᅟᅠ឴឵᠋-᠎​-‏‪-‮⁠-⁯ㅤ︀-️﻿ﾠ]/g;

export function hasInvisible(value: string): boolean {
  return new RegExp(INVISIBLE.source).test(value);
}

export function showInvisible(value: string): string {
  return String(value ?? '').replace(INVISIBLE, (ch) => `⟦U+${ch.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0')}⟧`);
}

// HTML の文字列へ埋め込む形。先に見えない文字を置き換えてから、HTML の特別な文字を逃がす。
export function visibleHtml(value: unknown): string {
  return showInvisible(String(value ?? ''))
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

// 要素の文字として出す形。title（マウスを載せたときの文字）も同じ形にする。
export function setVisibleText(el: HTMLElement, value: unknown, withTitle = false): void {
  const text = showInvisible(String(value ?? ''));
  el.textContent = text;
  if (withTitle) el.title = text;
}
