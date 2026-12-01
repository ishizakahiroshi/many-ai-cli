/** Whether a recognition language is Japanese: `ja` or `ja-*` (any case). */
export declare function isJapaneseLang(lang: string | null | undefined): boolean;
/** Kanji, kana and the punctuation written with them. Full-width letters and digits are not. */
export declare function isJapaneseChar(char: string): boolean;
/**
 * `text` without the half-width spaces that touch a Japanese character (see the top of this
 * file). Applying it twice gives the same text as applying it once.
 */
export declare function removeJapaneseSpaces(text: string): string;
//# sourceMappingURL=japanese-spacing.d.ts.map