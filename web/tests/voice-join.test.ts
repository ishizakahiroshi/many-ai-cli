import { describe, expect, test } from 'bun:test';
import { voiceJoinSeparator } from '../src/app/voice-join.js';

/** voice.ts と同じつなぎ方: 区切りを挟んで認識結果を足す（確定のあとに空白は足さない）。 */
const join = (before: string, next: string) => before + voiceJoinSeparator(before, next) + next;

describe('voice input join separator', () => {
  test('Japanese utterances are joined without a space', () => {
    expect(join('', '音声入力テスト')).toBe('音声入力テスト');
    expect(join('音声入力テスト', '次の文です')).toBe('音声入力テスト次の文です');
    expect(join(join('', '音声入力テスト'), '次の文です')).toBe('音声入力テスト次の文です');
  });

  test('two English words keep one space between them', () => {
    expect(join('hello', 'world')).toBe('hello world');
    expect(join('Done.', 'Next')).toBe('Done. Next');
    expect(join('Windows 11', '"quoted"')).toBe('Windows 11 "quoted"');
  });

  test('no space between Japanese and Latin letters or digits, either way', () => {
    expect(join('GitHub', 'の設定を確認')).toBe('GitHubの設定を確認');
    expect(join('設定を', 'Visual Studio Code')).toBe('設定をVisual Studio Code');
    expect(join('12', '月1日')).toBe('12月1日');
  });

  test('nothing is added when the field is empty or already ends in whitespace', () => {
    expect(voiceJoinSeparator('', 'hello')).toBe('');
    expect(voiceJoinSeparator('hello ', 'world')).toBe('');
    expect(voiceJoinSeparator('一行目\n', 'next')).toBe('');
    expect(voiceJoinSeparator('東京　', 'Osaka')).toBe('');
  });

  test('nothing is added for an empty result or one that starts with whitespace', () => {
    expect(voiceJoinSeparator('hello', '')).toBe('');
    expect(voiceJoinSeparator('hello', ' world')).toBe('');
  });
});
