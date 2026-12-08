// 新規セッションの「最初に渡す指示」を、起動先（provider）ごとに覚える。
// spawn.defaults の `initial_prompt_<provider>` があるときだけ「覚える」がオン
// （空文字でもオン）。オフの起動先には、ほかの起動先で覚えた指示を持ち込まない。
// 許可設定の「記憶する」（remember_approval_settings）とは別の、欄ごとの opt-in。
// DOM を持たないのは bun test から叩くため（spawn-approval-memory.ts と同じ理由）。

const PREFIX = 'initial_prompt_';

export function rememberedPrompt(defaults: Readonly<Record<string, unknown>>, provider: string): string | null {
  const v = defaults[PREFIX + provider];
  return typeof v === 'string' ? v : null;
}

/** text が null なら記憶を消す（オフ）。ほかのキーはそのまま通す。 */
export function withRememberedPrompt(
  defaults: Readonly<Record<string, unknown>>,
  provider: string,
  text: string | null,
): Record<string, unknown> {
  const next: Record<string, unknown> = { ...defaults };
  if (text === null) delete next[PREFIX + provider];
  else next[PREFIX + provider] = text;
  return next;
}

export interface PromptField {
  /** 欄の中身が記憶から来たものか。false なら、その場で打った一回きりの文。 */
  fromMemory: boolean;
  /** 記憶を表示している間、退避しておく一回きりの文。 */
  draft: string;
}

export const EMPTY_PROMPT_FIELD: PromptField = Object.freeze({ fromMemory: false, draft: '' });

/** 起動先を切り替えた（またはフォームを開き直した）ときの欄の中身を決める。 */
export function switchPromptField(
  field: PromptField,
  current: string,
  remembered: string | null,
): { field: PromptField; value: string } {
  const draft = field.fromMemory ? field.draft : current;
  if (remembered !== null) return { field: { fromMemory: true, draft }, value: remembered };
  return { field: { fromMemory: false, draft }, value: field.fromMemory ? draft : current };
}
