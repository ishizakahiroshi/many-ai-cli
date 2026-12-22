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

// ---- A4: 名前付きの起動プリセット（spawn.defaults['launch_presets'] へ保存） ----
// /api/user-prefs 経由で複数端末・スマホへ自動同期され、remember_approval_settings=false でも消えない。

export const LAUNCH_PRESETS_KEY = 'launch_presets';
export const MAX_LAUNCH_PRESETS = 20;
export const LAUNCH_PRESETS_CHANGED_EVENT = 'launch-presets-changed';

export interface LaunchPreset {
  id: string;
  name: string;
  provider: string;
  cwd: string;
  label?: string;
  subscription_profile_id?: string;
  model?: string;
  effort?: string;
  permission_mode?: string;
  sandbox?: string;
  ask_for_approval?: string;
  isolate_worktree?: boolean;
  delegation?: boolean;
  initial_prompt?: string;
  remote_attach_choice?: string;
}

const MAX_PRESET_NAME_LEN = 64;
const MAX_PRESET_FIELD_LEN = 256;
const MAX_PRESET_PROMPT_LEN = 4096;

function cleanPresetString(value: unknown, maxLen: number): string {
  if (typeof value !== 'string') return '';
  return value.trim().slice(0, maxLen);
}

function cleanOptionalPresetString(value: unknown, maxLen: number): string | undefined {
  const s = cleanPresetString(value, maxLen);
  return s ? s : undefined;
}

function cleanOptionalPresetBool(value: unknown): boolean | undefined {
  return typeof value === 'boolean' ? value : undefined;
}

export function normalizeLaunchPreset(raw: unknown): LaunchPreset | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const id = cleanPresetString(obj.id, 64);
  const name = cleanPresetString(obj.name, MAX_PRESET_NAME_LEN);
  const provider = cleanPresetString(obj.provider, 64);
  const cwd = cleanPresetString(obj.cwd, 1024);
  if (!id || !name || !provider || !cwd) return null;

  const out: LaunchPreset = { id, name, provider, cwd };
  const label = cleanOptionalPresetString(obj.label, MAX_PRESET_FIELD_LEN);
  if (label !== undefined) out.label = label;
  const sub = cleanOptionalPresetString(obj.subscription_profile_id, MAX_PRESET_FIELD_LEN);
  if (sub !== undefined) out.subscription_profile_id = sub;
  const model = cleanOptionalPresetString(obj.model, MAX_PRESET_FIELD_LEN);
  if (model !== undefined) out.model = model;
  const effort = cleanOptionalPresetString(obj.effort, 64);
  if (effort !== undefined) out.effort = effort;
  const perm = cleanOptionalPresetString(obj.permission_mode, 64);
  if (perm !== undefined) out.permission_mode = perm;
  const sandbox = cleanOptionalPresetString(obj.sandbox, 64);
  if (sandbox !== undefined) out.sandbox = sandbox;
  const ask = cleanOptionalPresetString(obj.ask_for_approval, 64);
  if (ask !== undefined) out.ask_for_approval = ask;
  const worktree = cleanOptionalPresetBool(obj.isolate_worktree);
  if (worktree !== undefined) out.isolate_worktree = worktree;
  const delegation = cleanOptionalPresetBool(obj.delegation);
  if (delegation !== undefined) out.delegation = delegation;
  const prompt = cleanOptionalPresetString(obj.initial_prompt, MAX_PRESET_PROMPT_LEN);
  if (prompt !== undefined) out.initial_prompt = prompt;
  const remote = cleanOptionalPresetString(obj.remote_attach_choice, MAX_PRESET_FIELD_LEN);
  if (remote !== undefined) out.remote_attach_choice = remote;
  return out;
}

export function parseLaunchPresets(raw: unknown): LaunchPreset[] {
  let parsed: unknown = raw;
  if (typeof raw === 'string') {
    const trimmed = raw.trim();
    if (!trimmed) return [];
    try {
      parsed = JSON.parse(trimmed);
    } catch (_) {
      return [];
    }
  }
  if (!Array.isArray(parsed)) return [];
  const out: LaunchPreset[] = [];
  const seen = new Set<string>();
  for (const item of parsed) {
    if (out.length >= MAX_LAUNCH_PRESETS) break;
    const normalized = normalizeLaunchPreset(item);
    if (!normalized || seen.has(normalized.id)) continue;
    seen.add(normalized.id);
    out.push(normalized);
  }
  return out;
}

export function serializeLaunchPresets(list: readonly LaunchPreset[]): string {
  const clean: LaunchPreset[] = [];
  const seen = new Set<string>();
  for (const item of list) {
    if (clean.length >= MAX_LAUNCH_PRESETS) break;
    const normalized = normalizeLaunchPreset(item);
    if (!normalized || seen.has(normalized.id)) continue;
    seen.add(normalized.id);
    clean.push(normalized);
  }
  return JSON.stringify(clean);
}

export function makeLaunchPresetId(name: string, existingIds: Iterable<string>): string {
  const used = new Set(existingIds);
  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 28) || 'preset';
  if (!used.has(slug)) return slug;
  for (let i = 2; i < 1000; i++) {
    const candidate = `${slug}-${i}`;
    if (!used.has(candidate)) return candidate;
  }
  return `preset-${Date.now()}`;
}

export function upsertLaunchPreset(
  list: readonly LaunchPreset[],
  incoming: LaunchPreset,
): LaunchPreset[] {
  const normalized = normalizeLaunchPreset(incoming);
  if (!normalized) return [...list];
  const next = [...list];
  const byId = next.findIndex((p) => p.id === normalized.id);
  if (byId >= 0) {
    next[byId] = normalized;
    return next;
  }
  const byName = next.findIndex((p) => p.name.toLowerCase() === normalized.name.toLowerCase());
  if (byName >= 0) {
    next[byName] = { ...normalized, id: next[byName].id };
    return next;
  }
  if (next.length >= MAX_LAUNCH_PRESETS) {
    next.pop();
  }
  next.unshift(normalized);
  return next;
}

export function removeLaunchPreset(list: readonly LaunchPreset[], id: string): LaunchPreset[] {
  return list.filter((p) => p.id !== id);
}

export function cwdBasename(cwd: string): string {
  const trimmed = cwd.replace(/[\\/]+$/, '');
  if (!trimmed) return cwd;
  const idx = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
  return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
}

export function launchPresetSubtitle(preset: LaunchPreset): string {
  const parts: string[] = [cwdBasename(preset.cwd)];
  if (preset.model) parts.push(preset.model);
  if (preset.effort) parts.push(preset.effort);
  if (preset.permission_mode && preset.permission_mode !== 'default') parts.push(preset.permission_mode);
  if (preset.sandbox && preset.sandbox !== 'workspace-write') parts.push(preset.sandbox);
  if (preset.ask_for_approval && preset.ask_for_approval !== 'on-request') parts.push(preset.ask_for_approval);
  return parts.filter(Boolean).join(' · ');
}
