import { describe, expect, test } from 'bun:test';
import {
  LAUNCH_PRESETS_KEY,
  MAX_LAUNCH_PRESETS,
  cwdBasename,
  launchPresetSubtitle,
  makeLaunchPresetId,
  parseLaunchPresets,
  removeLaunchPreset,
  serializeLaunchPresets,
  upsertLaunchPreset,
  type LaunchPreset,
} from '../src/app/spawn-prompt-memory.js';

const sampleA: LaunchPreset = {
  id: 'work-strong',
  name: '仕事の AI 強め',
  provider: 'provider-alpha',
  cwd: 'X:\\work\\project-a',
  subscription_profile_id: 'work',
  model: 'model-v2',
  effort: 'high',
  permission_mode: 'acceptEdits',
  isolate_worktree: true,
  initial_prompt: 'git status を確認して',
};

describe('launch-presets', () => {
  test('round-trips through JSON string storage and strips malformed entries', () => {
    const raw = serializeLaunchPresets([sampleA]);
    expect(parseLaunchPresets(raw)).toEqual([sampleA]);

    const noisy = JSON.stringify([
      null,
      { id: 'bad-missing-cwd', name: 'x', provider: 'p' },
      sampleA,
      { ...sampleA, name: 'duplicate id ignored' },
    ]);
    expect(parseLaunchPresets(noisy)).toEqual([sampleA]);
    expect(parseLaunchPresets('not-json')).toEqual([]);
    expect(parseLaunchPresets('')).toEqual([]);
    expect(LAUNCH_PRESETS_KEY).toBe('launch_presets');
  });

  test('enforces MAX_LAUNCH_PRESETS cap on parse and upsert', () => {
    const many: LaunchPreset[] = Array.from({ length: MAX_LAUNCH_PRESETS + 5 }, (_, i) => ({
      id: `p-${i}`,
      name: `Preset ${i}`,
      provider: 'provider-alpha',
      cwd: `/repo/${i}`,
    }));
    const parsed = parseLaunchPresets(JSON.stringify(many));
    expect(parsed.length).toBe(MAX_LAUNCH_PRESETS);

    const added = upsertLaunchPreset(parsed, {
      id: 'newest',
      name: 'Newest',
      provider: 'provider-beta',
      cwd: '/repo/new',
    });
    expect(added.length).toBe(MAX_LAUNCH_PRESETS);
    expect(added[0].id).toBe('newest');
  });

  test('upserts by id or case-insensitive name and removes cleanly', () => {
    let list = upsertLaunchPreset([], sampleA);
    list = upsertLaunchPreset(list, { ...sampleA, id: 'other-id', name: sampleA.name, effort: 'low' });
    expect(list.length).toBe(1);
    expect(list[0].id).toBe(sampleA.id);
    expect(list[0].effort).toBe('low');

    const nextId = makeLaunchPresetId('Work Strong', list.map((p) => p.id));
    expect(nextId).toBe('work-strong-2');

    expect(removeLaunchPreset(list, sampleA.id)).toEqual([]);
  });

  test('builds compact subtitle and basename for Windows and Unix paths', () => {
    expect(cwdBasename('X:\\work\\project-a\\')).toBe('project-a');
    expect(cwdBasename('/opt/work/repo/')).toBe('repo');
    expect(launchPresetSubtitle(sampleA)).toBe('project-a · model-v2 · high · acceptEdits');
  });
});
