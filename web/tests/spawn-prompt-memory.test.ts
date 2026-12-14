import { describe, expect, test } from 'bun:test';
import {
  EMPTY_PROMPT_FIELD,
  rememberedPrompt,
  switchPromptField,
  withRememberedPrompt,
} from '../src/app/spawn-prompt-memory.ts';

describe('spawn initial prompt memory', () => {
  test('is kept per provider and off by default', () => {
    const defaults = withRememberedPrompt({ provider: 'shell' }, 'shell', 'ssh host');
    expect(rememberedPrompt(defaults, 'shell')).toBe('ssh host');
    expect(rememberedPrompt(defaults, 'claude')).toBeNull();
  });

  test('an empty value still counts as on, and null turns it off', () => {
    const on = withRememberedPrompt({}, 'shell', '');
    expect(rememberedPrompt(on, 'shell')).toBe('');
    expect(rememberedPrompt(withRememberedPrompt(on, 'shell', null), 'shell')).toBeNull();
  });

  test('does not carry a remembered prompt to a provider that has it off', () => {
    const shell = switchPromptField(EMPTY_PROMPT_FIELD, '', 'ssh host');
    expect(shell.value).toBe('ssh host');
    expect(switchPromptField(shell.field, shell.value, null).value).toBe('');
  });

  test('keeps a one-off text across a provider that remembers its own', () => {
    const shell = switchPromptField(EMPTY_PROMPT_FIELD, 'one-off', 'ssh host');
    const codex = switchPromptField(shell.field, shell.value, 'read the plan');
    expect(codex.value).toBe('read the plan');
    expect(switchPromptField(codex.field, codex.value, null).value).toBe('one-off');
  });

  test('leaves typed text alone between providers that have it off', () => {
    expect(switchPromptField(EMPTY_PROMPT_FIELD, 'one-off', null).value).toBe('one-off');
  });
});
