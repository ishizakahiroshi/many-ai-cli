export type InputMode = 'normal' | 'en' | 'kana';
export declare const INPUT_MODES: readonly InputMode[];
export declare function isInputMode(v: unknown): v is InputMode;
/** Recognition language for a mode. `baseLang` is what normal mode would use (e.g. navigator.language). */
export declare function recognitionLangFor(mode: InputMode, baseLang: string): string;
export interface ReplacementRule {
    from: string;
    to: string;
}
export declare const MAX_REPLACEMENT_RULES = 200;
/** Drops malformed entries, empty `from`, and duplicate `from` (ASCII case-insensitive); caps the count. */
export declare function normalizeReplacementRules(raw: unknown): ReplacementRule[];
/** Longest `from` first, left to right, non-overlapping. ASCII letters match case-insensitively. */
export declare function applyReplacements(text: string, rules: readonly ReplacementRule[]): string;
/**
 * Hiragana (U+3041..U+3096, ゝ, ゞ) and half-width katakana to full-width katakana, composing
 * half-width voiced marks (ｶﾞ -> ガ, ﾊﾟ -> パ). Kanji, Latin letters and symbols are unchanged.
 */
export declare function toKatakana(text: string): string;
/** Turns text that may contain kanji into its katakana reading. Supplied only when a dictionary ships. */
export type ReadingProvider = (text: string) => Promise<string>;
export interface TransformOptions {
    mode: InputMode;
    rules: readonly ReplacementRule[];
    /**
     * The transcript is Japanese and its Japanese spaces go (see `removeJapaneseSpaces()`): pass
     * the same value the recognizer was given, and only for a Japanese language. They are removed
     * from the text before the replacements (a recognizer with the option on already did), and
     * every rule's `from` is matched with its Japanese spaces removed the same way. Spaces in a
     * rule's `to` are kept. Default `false`: the text and the rules are used as they are.
     */
    removeJapaneseSpaces?: boolean;
}
export interface AsyncTransformOptions extends TransformOptions {
    reading?: ReadingProvider;
}
/** Synchronous transform (no reading). Used for interim results. */
export declare function transformTranscriptSync(text: string, options: TransformOptions): string;
/** (Japanese spaces) -> replacements -> (kana) reading -> toKatakana. Replaced spans are never given to `reading`. */
export declare function transformTranscript(text: string, options: AsyncTransformOptions): Promise<string>;
//# sourceMappingURL=input-modes.d.ts.map