import { expect, test } from 'bun:test';
import { MAX_RAIL_TAB_SCALE, MIN_RAIL_TAB_SCALE, nextRailTabScale } from '../src/app/session-list-tab-layout.js';

test('one wheel notch changes the rail tab size by 10%', () => {
  expect(nextRailTabScale(1, -100)).toBe(1.1);
  expect(nextRailTabScale(1.1, 100)).toBe(1);
});

test('rail tab size stays between the compact height and three times it', () => {
  expect(nextRailTabScale(1, 100)).toBe(MIN_RAIL_TAB_SCALE);
  expect(nextRailTabScale(2.9, -100)).toBe(MAX_RAIL_TAB_SCALE);
  expect(nextRailTabScale(Number.NaN, -100)).toBe(MIN_RAIL_TAB_SCALE);
});
