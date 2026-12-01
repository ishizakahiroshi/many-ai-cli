import { describe, expect, test } from 'bun:test';
import {
  isOneTimeApproveOptionLabel,
  isRejectOptionLabel,
  pickApprovalButtons,
} from '../src/app/approval-option-intent.ts';

// 監査 U9-S1 / U9-S3: 承認する側の選択肢の文に、コマンドやフォルダ名の no・skip・abort が入る。
const claudeLike = [
  { num: 1, label: 'Yes' },
  { num: 2, label: "Yes, and don't ask again for git push --force --no-verify commands in /synthetic/abort-controller" },
  { num: 3, label: 'No, and tell Claude what to do differently (esc)' },
];

describe('approval option intent', () => {
  test('a reject is decided by the first word only', () => {
    expect(isRejectOptionLabel('No, and tell Claude what to do differently (esc)')).toBe(true);
    expect(isRejectOptionLabel('Deny')).toBe(true);
    expect(isRejectOptionLabel("Don't allow")).toBe(true);
    expect(isRejectOptionLabel('Do not run')).toBe(true);
    expect(isRejectOptionLabel(claudeLike[1].label)).toBe(false);
    expect(isRejectOptionLabel('Yes, skip the cancel step')).toBe(false);
    expect(isRejectOptionLabel('Nothing to add')).toBe(false);
  });

  test('a standing permission is never the approve button', () => {
    expect(isOneTimeApproveOptionLabel('Yes')).toBe(true);
    expect(isOneTimeApproveOptionLabel('Allow once')).toBe(true);
    expect(isOneTimeApproveOptionLabel('Yes, proceed (y)')).toBe(true);
    expect(isOneTimeApproveOptionLabel(claudeLike[1].label)).toBe(false);
    expect(isOneTimeApproveOptionLabel('Always allow')).toBe(false);
    expect(isOneTimeApproveOptionLabel('Yes, allow all edits during this session')).toBe(false);
    expect(isOneTimeApproveOptionLabel('No')).toBe(false);
  });

  test('the Reject button sends the reject option, not a standing approval', () => {
    const picked = pickApprovalButtons(claudeLike);
    expect(picked.reject?.num).toBe(3);
    expect(picked.approve?.num).toBe(1);
  });

  test('without exactly one of each, no button is offered', () => {
    expect(pickApprovalButtons([{ num: 1, label: 'Yes' }, { num: 2, label: 'Allow once' }, { num: 3, label: 'No' }]))
      .toEqual({ approve: null, reject: null });
    expect(pickApprovalButtons([{ num: 1, label: 'Yes' }, { num: 2, label: 'Tell me more' }]))
      .toEqual({ approve: null, reject: null });
    expect(pickApprovalButtons([{ num: 1, label: 'Yes' }, { num: 2, label: 'No' }, { num: 3, label: 'Deny' }]))
      .toEqual({ approve: null, reject: null });
  });
});
