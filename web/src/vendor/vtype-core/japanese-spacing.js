// Japanese spacing. Some recognition paths put a half-width space between the words of a Japanese
// result ("音声 入力 テスト"); Japanese is written without them ("音声入力テスト"). Pure functions only
// (no DOM), shared by the browser recognizer and the transcript transform.
//
// The rule: a run of half-width spaces (U+0020) goes when a Japanese character touches it on
// either side and the other side is a character too. So it goes between two Japanese words and
// between Japanese and Latin letters, digits or symbols ("GitHub の" -> "GitHubの", "12 月" -> "12月"),
// and stays between two words that are not Japanese ("Visual Studio Code", "Windows 11"). A full-width
// space, a line break, a tab and a space at the start or the end are left as they are.
/** Whether a recognition language is Japanese: `ja` or `ja-*` (any case). */
export function isJapaneseLang(lang) {
    return /^ja(?:-|$)/i.test(lang ?? '');
}
function isFullwidthAlnum(cp) {
    return (cp >= 0xff10 && cp <= 0xff19) || (cp >= 0xff21 && cp <= 0xff3a) || (cp >= 0xff41 && cp <= 0xff5a);
}
/** Kanji, kana and the punctuation written with them. Full-width letters and digits are not. */
export function isJapaneseChar(char) {
    const cp = char.codePointAt(0);
    if (cp === undefined)
        return false;
    return ((cp >= 0x3001 && cp <= 0x303f) || // 、。「」々〆〜 … (not U+3000, the full-width space)
        (cp >= 0x3040 && cp <= 0x30ff) || // hiragana, katakana, ー, ・
        (cp >= 0x31f0 && cp <= 0x31ff) || // katakana phonetic extensions
        (cp >= 0x3400 && cp <= 0x4dbf) || // CJK extension A
        (cp >= 0x4e00 && cp <= 0x9fff) || // CJK unified ideographs
        (cp >= 0xf900 && cp <= 0xfaff) || // CJK compatibility ideographs
        (cp >= 0xff01 && cp <= 0xff9f && !isFullwidthAlnum(cp)) || // full-width punctuation, half-width katakana
        (cp >= 0x20000 && cp <= 0x3134f) // CJK extensions B to G
    );
}
// A run of half-width spaces with a character (not whitespace) on both sides. The character after
// it is only looked at, so it can start the next run's match ("あ い う").
const INNER_SPACES = /(\S) +(?=(\S))/gu;
/**
 * `text` without the half-width spaces that touch a Japanese character (see the top of this
 * file). Applying it twice gives the same text as applying it once.
 */
export function removeJapaneseSpaces(text) {
    if (!text.includes(' '))
        return text;
    return text.replace(INNER_SPACES, (run, before, after) => isJapaneseChar(before) || isJapaneseChar(after) ? before : run);
}
