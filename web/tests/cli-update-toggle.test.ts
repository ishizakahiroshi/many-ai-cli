import { describe, expect, test } from 'bun:test';
import { cliUpdateToggleShown } from '../src/app/cli-availability';
describe('the update switch on the CLI list', () => {
  test('is not shown for an AI only a person drives', () => {
    expect(cliUpdateToggleShown('human_only')).toBe(false);
    expect(cliUpdateToggleShown('trial_scope')).toBe(false);
    // An AI the person can switch on or off keeps it.
    expect(cliUpdateToggleShown('update_disabled')).toBe(true);
    expect(cliUpdateToggleShown(undefined)).toBe(true);
  });
});
