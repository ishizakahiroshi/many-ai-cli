import { afterEach, describe, expect, test } from 'bun:test';
import { cacheProviderDeclarations, clearProviderDeclarations, providerModelChoice } from '../src/app/provider-declarations';
import { setLaunchOptionChoices } from '../src/app/spawn-confirm-store';
import { customSpawnFields, customSpawnModel, subscriptionForSpawnBody } from '../src/app/spawn-custom-fields';

// The declarations the Hub sends for an AI the person added that takes a model
// and an effort (like the Antigravity sample), and for one that takes neither.
function declare(): void {
  cacheProviderDeclarations([
    { id: 'claude', builtin: true },
    {
      id: 'synthetic-person',
      human_only: true,
      model_choice: { items: [{ id: 'synthetic-listed', label: 'Listed' }], allow_custom: true },
    },
    { id: 'synthetic-listed-only', model_choice: { items: [{ id: 'synthetic-listed' }] } },
    { id: 'synthetic-plain' },
  ]);
  setLaunchOptionChoices({ effort_levels: { claude: ['low', 'high'], 'synthetic-person': ['low', 'high'] } });
}

afterEach(() => {
  clearProviderDeclarations();
  setLaunchOptionChoices({ effort_levels: {} });
});

describe('the model field of an AI the person added', () => {
  test('is offered only when its definition takes a model', () => {
    declare();
    expect(providerModelChoice('synthetic-person')).toEqual({
      items: [{ id: 'synthetic-listed', label: 'Listed' }],
      allowCustom: true,
    });
    expect(providerModelChoice('synthetic-plain')).toBeNull();
    // The built-ins keep their own model list.
    expect(providerModelChoice('claude')).toBeNull();
  });

  test('takes a free name only when the definition allows it', () => {
    declare();
    expect(customSpawnModel('synthetic-person', ' synthetic-typed ')).toBe('synthetic-typed');
    expect(customSpawnModel('synthetic-listed-only', 'synthetic-listed')).toBe('synthetic-listed');
    expect(customSpawnModel('synthetic-listed-only', 'synthetic-typed')).toBeNull();
    expect(customSpawnModel('synthetic-plain', 'synthetic-typed')).toBe('');
  });
});

describe('the start request the new-session form sends for an added AI', () => {
  test('carries the model and the effort the person chose', () => {
    declare();
    expect(customSpawnFields('synthetic-person', 'synthetic-typed', 'high')).toEqual({
      fields: { model: 'synthetic-typed', effort: 'high' },
      modelRefused: false,
    });
    // A level the definition does not list, and an AI without a model mapping.
    expect(customSpawnFields('synthetic-person', '', 'max').fields).toEqual({});
    expect(customSpawnFields('synthetic-plain', 'synthetic-typed', 'high').fields).toEqual({});
    expect(customSpawnFields('synthetic-listed-only', 'synthetic-typed', '').modelRefused).toBe(true);
  });

  test('never carries the contract of another AI', () => {
    // The added AI has no profiles: the Claude profile left in the field is dropped.
    expect(subscriptionForSpawnBody('synthetic-claude-profile', [])).toBe('');
    expect(subscriptionForSpawnBody('auto', [])).toBe('');
    expect(subscriptionForSpawnBody('auto', ['synthetic-a'])).toBe('');
    // The AI's own profiles still go through.
    expect(subscriptionForSpawnBody('synthetic-a', ['synthetic-a', 'synthetic-b'])).toBe('synthetic-a');
    expect(subscriptionForSpawnBody('auto', ['synthetic-a', 'synthetic-b'])).toBe('auto');
    expect(subscriptionForSpawnBody('', ['synthetic-a'])).toBe('');
  });
});
