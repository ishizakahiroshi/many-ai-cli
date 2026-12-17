// 子セッション起動の確認待ちを保持する、DOM に一切触れない純粋なストア。
//
// spawn-confirm.ts（ダイアログの markup 生成・イベント配線）から意図的に分離している。
// spawn-confirm.ts は session-list.js を import しており、それが terminal.ts /
// settings.ts / chat-history.ts 等の巨大な import グラフを引き込む。その中には
// `document.addEventListener(...)` のようなトップレベル副作用があるモジュールが含まれ、
// DOM の無い Bun テスト環境（web/tests/*.test.ts、bun:test）で import すると
// ReferenceError で落ちる。ここに置いた純粋関数だけは、その import グラフに触れずに
// 単体テストできる（web/tests/spawn-confirm-store.test.ts）。
//
// plan_spawn-orchestration-backlog-closeout_c4_spawn-confirm-ui.md C3。

// 子が実際に起動する承認設定。Hub 側で権限の段の表を通して作ったものが
// provider × 段ごとに入っている（internal/hub/child_permission.go と
// internal/hub/orchestration.go の childApprovalPreviewTiers）。
// 全項目が空なら「Hub は何も足さない」＝ CLI 既定のまま。
import { providerIsBuiltin, providerIsHumanOnly } from './provider-declarations.js';

export interface ChildApproval {
  permissionMode: string;
  sandbox: string;
  askForApproval: string;
  // 段 2（bounded）で子に許す tool / コマンドパターン。他の段では空。
  allowedTools: string[];
  riskConfirmed: boolean;
  // 実際に適用される段（attended / bounded / full）。
  tier: string;
  // 要求された段がこの provider に無くて別の段へ落ちた場合、その要求された段。
  // 今日は "bounded" のみ（grok / cursor-agent / opencode には範囲を限る設定が無い）。
  fallbackFrom: string;
}

// Hub と wrapper の間だけで使う permission mode の内部マーカー。copilot は
// --allow-tool の列挙へ、opencode は opencode.json の規則へ変換されるので、
// この値は実 CLI のフラグ値としては存在しない（正本: config.PermissionModeBounded）。
// 画面でフラグ名として見せると、実在しない起動コマンドを読ませることになる。
export const INTERNAL_BOUNDED_PERMISSION_MODE = 'bounded';

export interface SpawnConfirmationRecord {
  id: string;
  parentId: number;
  role: string;
  provider: string;
  model: string;
  cwd: string;
  initialPrompt: string;
  // 起動要求の共通 3 項目（要求された値）。空文字は「指定なし」。
  // ダイアログはこれを初期表示し、承認時は select の実効値をそのまま決定 body に載せる。
  effort: string;
  executionMode: string;
  permissionPreset: string;
  // 登録した AI 用に AI が要求した承認モード。ダイアログは写像があるときだけ
  // select の初期値として見せる（見えなければ「未指定が選ばれている」誤解になる）。
  // 欄を持たない古い Hub からは空になる（=「指定なし」）。
  permissionMode: string;
  // 「この役割では次回もこの段を使う」チェックボックスの初期状態。Hub がその役割の
  // 段を既に覚えていれば true で開く。欄を持たない古い Hub からは false になり、
  // そのときは「覚えていない」と同じ見え方になる（承認しても記憶は増えない）。
  rememberPermission: boolean;
  // 「このフォルダを信頼済みとして登録する」を出してよい provider（Hub の
  // internal/clitrust が信頼を書ける CLI）。ダイアログで provider を差し替えても
  // 出し分けられるよう一覧で受け取る。欄を持たない古い Hub からは空で、そのときは
  // チェックボックスを出さない（Hub が受け取れない欄を送らない）。
  trustGrantProviders: string[];
  requestedAtMs: number;
  // provider → 段 → 実効権限。2 段のキーにするのは、ダイアログが承認前に
  // provider と段のどちらも差し替えられるため。選び直した瞬間に表示を切り替えられる
  // よう、組み合わせを先に全部受け取っておく（Hub への往復を挟まない）。
  // 内側の "" は「要求どおり」＝要求に載っていた permission_preset での実効値。
  approval: Record<string, Record<string, ChildApproval>>;
  // 画面なし実行の払い方（Issue #14）。この 1 回だけの選択で、次回へ覚えない。
  billing: SpawnBillingDisclosure;
  // AI の指揮役が始めたリレーの確認（子 1 つの起動ではない）。リレーの全ての役を
  // provider・実際に走る権限の段・フォルダと一緒に 1 回で見せる。無ければ通常の確認。
  relayRoles?: RelayRoleView[];
  // Hub が役の一覧から出した指紋。承認はこれを返したときだけ通る。
  relayPlanAck?: string;
  // 承認したら子がどこで動くか（新しい worktree か、フォルダのままか）。古い Hub からは無い。
  runsIn?: ChildRunsIn | null;
}

// 承認したら子がどこで動くか（Hub の orchestration::child_launch::runs_in）。
export interface ChildRunsIn {
  kind: 'worktree' | 'folder';
  folder: string;
  repository: string;
  reason: '' | 'same_tree' | 'disabled' | 'not_git';
}

// Hub が確認の `data`（base64 の JSON）の runs_in に載せる、子の動く場所。読めなければ null。
export function runsInFromMessageData(data: unknown): ChildRunsIn | null {
  if (typeof data !== 'string' || !data || data.length > 65536) return null;
  let parsed: any;
  try {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    parsed = JSON.parse(new TextDecoder().decode(bytes))?.runs_in;
  } catch (_) {
    return null;
  }
  if (!parsed || (parsed.kind !== 'worktree' && parsed.kind !== 'folder')) return null;
  const text = (value: unknown): string => (typeof value === 'string' && value.length <= 4096 ? value : '');
  const reason = ['same_tree', 'disabled', 'not_git'].includes(parsed.reason) ? parsed.reason : '';
  return { kind: parsed.kind, folder: text(parsed.folder), repository: text(parsed.repository), reason };
}

// リレーの確認に載る 1 つの役。dangerous は権限の段が full の役（見た目で目立たせる）。
export interface RelayRoleView {
  role: string;
  provider: string;
  tier: string;
  folder: string;
  dangerous: boolean;
  runsIn: string;
  ownArgs: boolean;
}

// Hub が確認の `data`（base64 の JSON）の relay_roles に載せるリレーの全ての役。
// 欄を持たない古い Hub・通常の確認では空で、そのときは通常の起動確認として描く。
export function relayRolesFromMessageData(data: unknown): RelayRoleView[] {
  if (typeof data !== 'string' || !data || data.length > 65536) return [];
  let parsed: any;
  try {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    parsed = JSON.parse(new TextDecoder().decode(bytes));
  } catch (_) {
    return [];
  }
  if (!parsed || !Array.isArray(parsed.relay_roles)) return [];
  const text = (value: unknown, limit: number): string =>
    typeof value === 'string' && value.length <= limit ? value : '';
  return parsed.relay_roles.slice(0, 8).map((r: any) => ({
    role: text(r?.role, 40),
    provider: text(r?.provider, 64),
    tier: text(r?.tier, 20),
    folder: text(r?.folder, 1024),
    dangerous: r?.dangerous === true,
    runsIn: text(r?.runs_in, 1200),
    ownArgs: r?.own_args === true,
  })).filter((r: RelayRoleView) => r.role);
}

// Hub が確認の `data`（base64 の JSON）に載せる払い方の開示。取り出し方そのもの
// （コマンド）は載らない。欄を持たない古い Hub からは「プランのログイン・候補なし」。
export interface SpawnBillingProfile {
  id: string;
  displayName: string;
  provider: string;
  // 本人が headless-billing.json に書いた 1 回の上限（USD）。予算の欄はこれを超えられない。
  maxBudgetUsd: number;
}
export interface SpawnBillingDisclosure {
  // AI が要求した払い方。'plan-login'（既定）か 'api-key'。
  mode: 'plan-login' | 'api-key';
  profile: string;
  maxBudgetUsd: number | undefined;
  profiles: SpawnBillingProfile[];
  // 画面が見せた取り出し方の設定の版。承認にそのまま載せ、Hub が今の版と照合する。
  revision: string;
  // 設定が読めない・本人だけの権限になっていないときの理由（固定文）。
  unavailable: string;
}

export const BILLING_PLAN_LOGIN = 'plan-login';
export const BILLING_API_KEY = 'api-key';

export function billingFromMessageData(data: unknown): SpawnBillingDisclosure {
  const none: SpawnBillingDisclosure = {
    mode: BILLING_PLAN_LOGIN, profile: '', maxBudgetUsd: undefined, profiles: [], revision: '', unavailable: '',
  };
  if (typeof data !== 'string' || !data || data.length > 65536) return none;
  let parsed: any;
  try {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    parsed = JSON.parse(new TextDecoder().decode(bytes));
  } catch (_) {
    return none;
  }
  if (!parsed || parsed.version !== 1) return none;
  const text = (value: unknown, limit: number): string =>
    typeof value === 'string' && value.length <= limit ? value : '';
  const budget = Number(parsed.max_budget_usd);
  const positive = (value: unknown): number | undefined => {
    const n = typeof value === 'number' ? value : NaN;
    return Number.isFinite(n) && n > 0 ? n : undefined;
  };
  return {
    mode: parsed.billing_mode === BILLING_API_KEY ? BILLING_API_KEY : BILLING_PLAN_LOGIN,
    profile: text(parsed.billing_profile, 80),
    maxBudgetUsd: parsed.max_budget_usd != null && Number.isFinite(budget) && budget > 0 ? budget : undefined,
    profiles: Array.isArray(parsed.billing_profiles)
      ? parsed.billing_profiles
        .filter((p: any) => text(p?.id, 80) && text(p?.display_name, 120) && text(p?.provider, 64)
          && positive(p?.max_budget_usd) !== undefined)
        .slice(0, 64)
        .map((p: any) => ({
          id: p.id, displayName: p.display_name, provider: p.provider, maxBudgetUsd: p.max_budget_usd,
        }))
      : [],
    revision: /^[a-f0-9]{64}$/.test(text(parsed.billing_revision, 64)) ? parsed.billing_revision : '',
    unavailable: text(parsed.billing_unavailable, 200),
  };
}

// 選んでいる CLI で選べる取り出し方の設定。
export function billingProfilesFor(billing: SpawnBillingDisclosure, provider: string): SpawnBillingProfile[] {
  const key = String(provider || '').trim();
  return billing.profiles.filter((p) => p.provider === key);
}

// 払い方の欄を出すか。AI がキー課金を求めたとき、または選んでいる CLI に取り出し方の
// 設定があるときだけ出す（設定の無い人の確認画面は今までと同じ）。
export function billingFieldShown(billing: SpawnBillingDisclosure, provider: string): boolean {
  return billing.mode === BILLING_API_KEY || billingProfilesFor(billing, provider).length > 0;
}

// 決定の本文に載せる払い方。欄を出していないときは undefined（欄ごと送らない）。
// キー課金は画面なし・取り出し方・正でその取り出し方の上限以下の予算がそろったときだけで、
// 欠けたら error を返す（上限は Hub も確かめる。ここは送る前に気づかせるため）。
export type BillingDecision =
  | { fields: Record<string, unknown> }
  | { error: 'headless_billing_invalid' };
export function billingDecision(input: {
  shown: boolean;
  approved: boolean;
  mode: string;
  executionMode: string;
  profile: string;
  budgetText: string;
  revision: string;
  profileMaxUsd?: number;
}): BillingDecision | undefined {
  if (!input.approved || !input.shown) return undefined;
  if (input.mode !== BILLING_API_KEY) return { fields: { billing_mode: BILLING_PLAN_LOGIN } };
  const budget = Number(String(input.budgetText || '').trim());
  if (input.executionMode !== 'headless' || !input.profile || !Number.isFinite(budget) || budget <= 0
    || (input.profileMaxUsd !== undefined && budget > input.profileMaxUsd)) {
    return { error: 'headless_billing_invalid' };
  }
  return {
    fields: {
      billing_mode: BILLING_API_KEY,
      billing_profile: input.profile,
      max_budget_usd: budget,
      billing_revision: input.revision,
    },
  };
}

// 起動要求の共通 3 項目の候補値。正本は Hub（internal/config/effort.go）で、
// /api/info が provider ごとの effort 候補とこの build で選べる実行モード・権限段を
// 返す。ここに置いてあるのは「まだ /api/info を読んでいないとき」の保守的な既定で、
// 画面の描画にしか使わない（受理の判断は常に Hub 側が行う）。
let effortLevelsByProvider: Record<string, string[]> = {};
// 登録型 provider ごとの、定義が起動引数へ写像している権限モード
// （/api/info の permission_modes）。写像の無い provider は欄ごと出さない。
let permissionModesByProvider: Record<string, string[]> = {};
let availableExecutionModes: string[] = ['auto', 'interactive'];
let availablePermissionPresets: string[] = ['attended', 'full'];

// headless の定義がある provider（/api/info の headless_providers）。実行モードの
// 選択肢そのものは全 provider で出るが、定義が無い CLI へ headless を明示すると
// Hub は 400 で返す。この一覧はその refusal を押す前に 1 行で言うためだけにあり、
// 判定の正本ではない（正本は起動時の解決）。空のままなら「分からない」なので
// 注意書きを出さない＝古い Hub では今までどおり何も出ない。
let headlessProviders: string[] = [];

// 無人の空段が着地する段（/api/info の child_permission_default）。Hub の
// ChildPermissionDefaultTier と同じ語彙。欠けている（古い Hub）ときは full。
// 派生ダイアログが headless+段未指定の開示を引くときだけ使う。body の
// permission_preset は空のまま送る。
let childPermissionDefault = 'full';

// 画面から立てる子（origin: "ui"）の実効権限。provider → 段 → 実効フラグで、
// 形は spawn 確認ダイアログが WS で受け取るものと同じ（Hub 側は同じ
// childApprovalPreviewTiers が作る）。確認ダイアログには対になる要求があるが、
// 派生ダイアログには「これから作る要求」しか無いので /api/info から先に受け取る。
// 空のままなら呼び出し側は開示欄を出さない（古い Hub では欄ごと無い）。
let childPermissionPreview: Record<string, Record<string, ChildApproval>> = {};

// 役割 → 「次回もこの段を使う」で覚えた段（/api/info の role_permission）。派生ダイアログ
// が役割を選んだ時点の初期値に使う。**Hub は UI 起点の要求をこの記憶で埋め直さない**ので、
// 画面がここから入れた段を人が変えたら、変えた段がそのまま送られる。
// 空のままなら「覚えていない」＝今までどおり段の select は「指定なし」で開く。
let rolePermissionMemory: Record<string, string> = {};

// スキーマ（この build で選べない値も含む）。選べない値は disabled で見せる:
// 「まだ無い」ことが分かる方が、欄ごと消えて理由が分からないより良い。
export const EXECUTION_MODE_SCHEMA = ['auto', 'interactive', 'headless'] as const;
export const PERMISSION_PRESET_SCHEMA = ['attended', 'bounded', 'full'] as const;

// /api/info の応答から候補値を取り込む。欄が無い（古い Hub）ときは既定のまま。
export function setLaunchOptionChoices(info: any): void {
  const levels = info?.effort_levels;
  if (levels && typeof levels === 'object') {
    const next: Record<string, string[]> = {};
    for (const [provider, value] of Object.entries(levels as Record<string, any>)) {
      const key = String(provider || '').trim();
      if (!key || !Array.isArray(value)) continue;
      const list = value.map((v) => String(v)).filter((v) => v);
      if (list.length) next[key] = list;
    }
    effortLevelsByProvider = next;
  }
  const permissionModes = info?.permission_modes;
  if (permissionModes && typeof permissionModes === 'object') {
    const next: Record<string, string[]> = {};
    for (const [provider, value] of Object.entries(permissionModes as Record<string, any>)) {
      const key = String(provider || '').trim();
      if (!key || !Array.isArray(value)) continue;
      const list = value.map((v) => String(v)).filter((v) => v);
      if (list.length) next[key] = list;
    }
    permissionModesByProvider = next;
  }
  if (Array.isArray(info?.execution_modes)) {
    const list = info.execution_modes.map((v: any) => String(v)).filter((v: string) => v);
    if (list.length) availableExecutionModes = list;
  }
  if (Array.isArray(info?.permission_presets)) {
    const list = info.permission_presets.map((v: any) => String(v)).filter((v: string) => v);
    if (list.length) availablePermissionPresets = list;
  }
  if (Array.isArray(info?.headless_providers)) {
    headlessProviders = info.headless_providers.map((v: any) => String(v).trim()).filter((v: string) => v);
  }
  if (info?.child_permission_preview && typeof info.child_permission_preview === 'object') {
    childPermissionPreview = approvalsFromMessage(info.child_permission_preview);
  }
  if (info?.role_permission && typeof info.role_permission === 'object') {
    const next: Record<string, string> = {};
    for (const [role, value] of Object.entries(info.role_permission as Record<string, any>)) {
      const key = String(role || '').trim();
      const tier = String(value ?? '').trim();
      if (key && tier) next[key] = tier;
    }
    rolePermissionMemory = next;
  }
  const defaultTier = String(info?.child_permission_default ?? '').trim();
  childPermissionDefault = defaultTier === 'attended' || defaultTier === 'bounded' || defaultTier === 'full'
    ? defaultTier
    : 'full';
}

// その役割で覚えている段。覚えていなければ空文字（＝指定なし）。
// この build で選べない段が入っていたら空を返す: 選択肢に無い値を select へ入れると、
// 見えている段と送る段が食い違う。
export function rememberedRolePermission(role: string): string {
  const tier = rolePermissionMemory[String(role || '').trim()] || '';
  return tier && isPermissionPresetAvailable(tier) ? tier : '';
}

// 組み込みの 7 種か（Hub の宣言の builtin。Hub の子の一覧と同じ）。これ以外で shell でもない id は、
// 利用者が登録した AI CLI。登録した AI には組み込みの権限・モデルの引数を渡さない
// （新しいセッションの画面と同じ扱い）ので、確認の画面もその欄を出さない。
export function isRegisteredChildProvider(provider: string): boolean {
  const id = String(provider ?? '').trim();
  return id !== '' && id !== 'shell' && !providerIsBuiltin(id);
}

export interface RegisteredChildProviderChoice {
  value: string;
  label: string;
}

// /api/providers の一覧から、子に選べる登録済みの AI を取り出す。有効で、起動の定義を
// 持つものだけ（Hub が受け付ける条件と同じ）。表示名が無ければ id を見せる。
export function registeredChildProviderChoices(
  entries: ReadonlyArray<{ id?: unknown; display_name?: unknown; enabled?: unknown; capabilities?: { launch?: unknown } | null }>,
): RegisteredChildProviderChoice[] {
  const out: RegisteredChildProviderChoice[] = [];
  for (const entry of entries) {
    const value = typeof entry?.id === 'string' ? entry.id.trim() : '';
    if (!isRegisteredChildProvider(value)) continue;
    if (entry.enabled === false || entry.capabilities?.launch === false) continue;
    // 人だけが動かす AI は子にできない（Hub も断る）。
    if (providerIsHumanOnly(value)) continue;
    if (out.some((choice) => choice.value === value)) continue;
    const name = typeof entry.display_name === 'string' ? entry.display_name.trim() : '';
    out.push({ value, label: name || value });
  }
  return out;
}

// この provider を headless で起動できるか。
//
// 返り値は 3 値ではなく 2 値だが、「分からない」は false ではなく **true** 側へ倒す:
// 一覧が空（古い Hub・/api/info をまだ読んでいない）ときに「この CLI は headless に
// 対応していません」と書くと、対応している CLI について嘘をつくことになる。出せる
// 注意書きが 1 つ減るだけの側へ倒す。
export function isHeadlessCapable(provider: string): boolean {
  if (!headlessProviders.length) return true;
  return headlessProviders.includes(String(provider || '').trim());
}

// 実行モードの選択と provider の組み合わせが、押した瞬間に Hub で弾かれるか。
// headless を明示したときだけ true になる（auto は対応していなければ対話へ倒れるので
// 弾かれない・親 plan D2）。ダイアログはこれを見て注意書きを 1 行出す。
export function headlessUnsupportedForSelection(provider: string, executionMode: string): boolean {
  return String(executionMode || '').trim() === 'headless' && !isHeadlessCapable(provider);
}

// 派生ダイアログが「今の選択でこの子に何が渡るか」を引くための窓。返り値をそのまま
// spawn-confirm.ts の approvalDisplayHtml へ渡す（同じ表示を 2 通り書かない）。
// 表が空（古い Hub）なら undefined で、呼び出し側は開示欄を出さない。
//
// executionMode が headless かつ段が空のときは、表の ""（UI 対話既定 = attended）ではなく
// child_permission_default の行を出す。Hub の defaultChildPermissionTier と同じ順。
// 段を明示したときはその段。spawn 確認ダイアログは pending body 込みの表を
// approvalForSelection で引くので、こちらは使わない。
export function childPermissionPreviewFor(provider: string, tier: string, executionMode = ''): ChildApproval | undefined {
  const preset = String(tier ?? '').trim();
  const mode = String(executionMode || '').trim();
  if (mode === 'headless' && !preset) {
    return approvalForSelection(childPermissionPreview, provider, childPermissionDefault);
  }
  return approvalForSelection(childPermissionPreview, provider, preset);
}

// 登録型 provider の定義が写像している権限モード。無ければ空配列（欄ごと出さない）。
export function permissionModesFor(provider: string): string[] {
  const list = permissionModesByProvider[String(provider || '').trim()];
  return Array.isArray(list) ? list.slice() : [];
}

// provider に effort の写像が無ければ空配列。呼び出し側は空なら欄ごと出さない
// （候補の無い select を見せない）。
export function effortLevelsFor(provider: string): string[] {
  const list = effortLevelsByProvider[String(provider || '').trim()];
  return Array.isArray(list) ? list.slice() : [];
}

// New Session フォームが送る effort を決める純関数。写像が無い provider（欄が
// 隠れている）と「指定なし」はどちらも空を返し、呼び出し側は空ならキーごと送らない。
// 前の provider で選んだ値が残っていても、新しい provider の候補に無ければ空にする
// （Hub はその組み合わせを 400 で弾くため、送ると起動できなくなる）。
export function effortForSpawnBody(provider: string, selected: string): string {
  const level = String(selected || '').trim();
  if (!level) return '';
  return effortLevelsFor(provider).includes(level) ? level : '';
}

// 同じ provider の候補を更新しただけなら、フォームで選び直した値を保つ。
// provider 切替やフォーム再表示では保存値を優先し、前 provider の値が候補に
// 含まれていても引き継がない。
export function resolveSpawnEffortSelection(
  levels: readonly string[],
  current: string,
  remembered: string,
  restoreRemembered: boolean,
): string {
  const preferred = restoreRemembered
    ? remembered
    : (levels.includes(current) ? current : remembered);
  return levels.includes(preferred) ? preferred : '';
}

export function isExecutionModeAvailable(mode: string): boolean {
  return availableExecutionModes.includes(mode);
}

export function isPermissionPresetAvailable(preset: string): boolean {
  return availablePermissionPresets.includes(preset);
}

export interface SpawnConfirmationClosedController {
  applyClosed: (m: any) => void;
}

// Hub がまだ持っている（決定が付いていない）確認の一覧。
// spawn_confirmation_requested（新規要求 / 再接続時の再送のどちらも同じ型）で追加し、
// spawn_confirmation_closed で取り除く。
const pendingSpawnConfirmations = new Map<string, SpawnConfirmationRecord>();

// 現在ダイアログとして開いている確認 ID → その結果反映コールバック。
const openDialogControllers = new Map<string, SpawnConfirmationClosedController>();

export function recordFromMessage(m: any): SpawnConfirmationRecord {
  return {
    id: String(m?.spawn_confirmation_id || ''),
    parentId: Number(m?.session_id || 0),
    role: String(m?.role || ''),
    provider: String(m?.provider || ''),
    model: String(m?.model || ''),
    cwd: String(m?.cwd || ''),
    initialPrompt: String(m?.initial_prompt || ''),
    effort: String(m?.effort || ''),
    executionMode: String(m?.execution_mode || ''),
    permissionPreset: String(m?.permission_preset || ''),
    permissionMode: String(m?.permission_mode || ''),
    rememberPermission: Boolean(m?.remember_permission),
    trustGrantProviders: Array.isArray(m?.trust_grant_providers)
      ? m.trust_grant_providers.map((v: any) => String(v ?? '').trim()).filter((v: string) => v)
      : [],
    requestedAtMs: Number(m?.spawn_requested_at_ms || 0) || Date.now(),
    approval: approvalsFromMessage(m?.spawn_child_approval),
    billing: billingFromMessageData(m?.data),
    relayRoles: relayRolesFromMessageData(m?.data),
    relayPlanAck: relayPlanAckFromMessageData(m?.data),
    runsIn: runsInFromMessageData(m?.data),
  };
}

// リレーの確認の `data` にある指紋。無い・壊れていれば空。
export function relayPlanAckFromMessageData(data: unknown): string {
  if (typeof data !== 'string' || !data || data.length > 65536) return '';
  try {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    const ack = JSON.parse(new TextDecoder().decode(bytes))?.relay_plan_ack;
    return typeof ack === 'string' && /^[0-9a-f]{64}$/.test(ack) ? ack : '';
  } catch (_) {
    return '';
  }
}

// リレーの確認なのに役の一覧か指紋を読めない。通常の確認として描いてはいけない
//（承認すると別の確認として通るため）。拒否だけを許す。
export function relayConfirmationUnreadable(record: { role: string; relayRoles?: RelayRoleView[]; relayPlanAck?: string }): boolean {
  return record.role === 'relay' && (!(record.relayRoles?.length) || !record.relayPlanAck);
}

// Hub が払い方を理由に承認を断った応答か。払い方の固定文（Hub の BillingError と
// 払い方の選択の検査の文言）か、人の確認が要るという断りのときだけ true。モデルの
// 不一致など払い方と関係ない 400 は false にして、今までどおりの扱いに任せる。
export function billingRefusalDetail(status: number, body: any): string | undefined {
  if (status !== 400 && status !== 403) return undefined;
  const detail = typeof body?.detail === 'string' ? body.detail : '';
  if (!detail) return undefined;
  const billing = body?.error === 'human_confirmation_required'
    || (status === 400 && /\b(headless billing|API key billing)\b/.test(detail));
  return billing ? detail.slice(0, 300) : undefined;
}

// 取り出し方の設定が変わって Hub が承認を断ったとき（409 billing_profile_changed）、
// 応答に付いてきた今の開示で、まだ保留中の同じ確認だけを差し替える。閉じた確認は
// 生き返らせない。
export function refreshSpawnConfirmationDisclosure(id: string, parentId: number, message: any): boolean {
  const previous = pendingSpawnConfirmations.get(id);
  if (!previous || previous.parentId !== parentId
    || message?.type !== 'spawn_confirmation_requested'
    || message?.spawn_confirmation_id !== id || Number(message?.session_id) !== parentId) return false;
  pendingSpawnConfirmations.set(id, recordFromMessage(message));
  return true;
}

// 選んでいる provider で「このフォルダを信頼済みとして登録する」を出すか。
export function folderTrustOffered(record: SpawnConfirmationRecord, provider: string): boolean {
  return record.trustGrantProviders.includes(String(provider || '').trim());
}

// 決定の本文に載せる grant_folder_trust。承認し、かつチェックボックスを出している
// ときだけ値を返す。それ以外は undefined で、呼び出し側は欄ごと送らない:
// 拒否や対象外の CLI で「書かない」をわざわざ送る意味は無く、Hub も欄なしを
// 「書かない」と読む。
export function folderTrustDecision(offered: boolean, checked: boolean, approved: boolean): boolean | undefined {
  if (!approved || !offered) return undefined;
  return checked;
}

// 決定の本文に載せる subscription_profile_id（issue #43）。承認し、契約の欄を
// 出している（有効な契約が 2 件以上の CLI）ときは、見えている選択をそのまま返す:
// 「既定」は空文字で、Hub は「既定のログインを選んだ」決定として AI の要求を
// 取り消す。欄を出していない（選択肢の無い CLI）ときだけ undefined で、
// 呼び出し側は欄ごと送らない（= 要求をそのまま通す）。
export function subscriptionDecision(shown: boolean, selected: string, approved: boolean): string | undefined {
  if (!approved || !shown) return undefined;
  return String(selected || '').trim();
}

// 旧 Hub から届いた（このフィールドを持たない）メッセージでも落ちないよう、
// 欠けていれば空の表として扱う。呼び出し側は「エントリが無い＝不明」ではなく
// 「何も足されない」と読める形に寄せている。
export function approvalsFromMessage(raw: any): Record<string, Record<string, ChildApproval>> {
  const out: Record<string, Record<string, ChildApproval>> = {};
  if (!raw || typeof raw !== 'object') return out;
  for (const [provider, tiers] of Object.entries(raw as Record<string, any>)) {
    const key = String(provider || '').trim();
    if (!key) continue;
    const byTier: Record<string, ChildApproval> = {};
    if (tiers && typeof tiers === 'object') {
      for (const [tier, value] of Object.entries(tiers as Record<string, any>)) {
        byTier[String(tier ?? '')] = {
          permissionMode: String(value?.permission_mode || ''),
          sandbox: String(value?.sandbox || ''),
          askForApproval: String(value?.ask_for_approval || ''),
          allowedTools: Array.isArray(value?.allowed_tools)
            ? value.allowed_tools.map((v: any) => String(v)).filter((v: string) => v)
            : [],
          riskConfirmed: Boolean(value?.risk_confirmed),
          tier: String(value?.tier || ''),
          fallbackFrom: String(value?.fallback_from || ''),
        };
      }
    }
    out[key] = byTier;
  }
  return out;
}

// ダイアログが今まさに見せるべき 1 件を選ぶ。provider と段の select の現在値で引き、
// その組み合わせが無ければ「要求どおり」（内側の ""）へ落とす。純関数にしてあるのは、
// 「選び直したら表示も追随する」が DOM 無しで検証できる唯一の形だから。
export function approvalForSelection(
  approval: Record<string, Record<string, ChildApproval>>,
  provider: string,
  tier: string,
): ChildApproval | undefined {
  const byTier = approval[String(provider || '').trim()];
  if (!byTier) return undefined;
  return byTier[String(tier ?? '')] ?? byTier[''];
}

// spawn_confirmation_requested を受けたらストアへ積む。同じ ID の再送（UI 再接続時の
// resend）では単に上書きする。
export function noteSpawnConfirmationRequested(m: any): void {
  const record = recordFromMessage(m);
  if (!record.id) return;
  pendingSpawnConfirmations.set(record.id, record);
}

// parentId の保留件数（サイドバーの印・× 無効化の両方から使う）。
export function pendingSpawnConfirmationCount(parentId: number): number {
  let n = 0;
  for (const rec of pendingSpawnConfirmations.values()) {
    if (rec.parentId === parentId) n++;
  }
  return n;
}

// parentId の保留のうち、isOpen(id) が false のものだけを対象に、最も古い
// （requestedAtMs が最小の）ものを 1 件返す。「開いている確認をもう一度開かない」
// 「古い順に開く」の 2 つのルールを、任意の Map を渡して検証できるようにしている。
export function selectOldestPendingConfirmation(
  records: Map<string, SpawnConfirmationRecord>,
  parentId: number,
  isOpen: (id: string) => boolean,
): SpawnConfirmationRecord | null {
  let best: SpawnConfirmationRecord | null = null;
  for (const rec of records.values()) {
    if (rec.parentId !== parentId) continue;
    if (isOpen(rec.id)) continue;
    if (!best || rec.requestedAtMs < best.requestedAtMs) best = rec;
  }
  return best;
}

// spawn-confirm.ts の openNextSpawnConfirmationFor から使う、モジュール内シングルトンの
// ストアに対する薄いラッパー。
export function selectOldestPendingConfirmationFor(parentId: number): SpawnConfirmationRecord | null {
  return selectOldestPendingConfirmation(pendingSpawnConfirmations, parentId, (id) => openDialogControllers.has(id));
}

export function registerDialogController(id: string, controller: SpawnConfirmationClosedController): void {
  if (!id) return;
  openDialogControllers.set(id, controller);
}

export function unregisterDialogController(id: string): void {
  openDialogControllers.delete(id);
}

export function isDialogControllerOpen(id: string): boolean {
  return openDialogControllers.has(id);
}

// spawn_confirmation_closed を受けたらストアから外し、開いているダイアログが
// あればそちらへ結果を渡す。開いていなければ（サイドバーの印を消すだけで）何もしない。
export function closeSpawnConfirmation(m: any): void {
  const id = String(m?.spawn_confirmation_id || '');
  if (!id) return;
  pendingSpawnConfirmations.delete(id);
  const controller = openDialogControllers.get(id);
  if (controller) controller.applyClosed(m);
}

// Hub 再起動検出時にローカル状態を破棄する purgeLocalStateForHubRestart から呼ぶ。
// 開いているダイアログも道連れで閉じる（保留自体が Hub 上で消えているため）。
export function clearAllSpawnConfirmationsForHubRestart(): void {
  pendingSpawnConfirmations.clear();
  for (const [id, controller] of Array.from(openDialogControllers.entries())) {
    controller.applyClosed({ spawn_confirmation_id: id, reason: 'parent_gone' });
  }
}

// After POST /spawn-confirm returns 2xx the Hub has accepted the decision, but
// the dialog still waits for spawn_confirmation_closed. That broadcast can be
// lost if the UI WebSocket is down or stale. HTTP 200 is written before
// performSpawn, so a missing close event must not leave the overlay stuck in
// deciding with Escape disabled and no Close button.
export const SPAWN_CONFIRM_CLOSED_FALLBACK_MS = 4000;

export type SpawnConfirmHttpDecision = {
  waitForCloseBroadcast: boolean;
  fallbackMs: number;
  terminalReason: '' | 'expired' | 'decided_elsewhere' | 'submit_failed';
};

export function spawnConfirmDecisionFromHttp(ok: boolean, status: number): SpawnConfirmHttpDecision {
  if (ok) {
    return { waitForCloseBroadcast: true, fallbackMs: SPAWN_CONFIRM_CLOSED_FALLBACK_MS, terminalReason: '' };
  }
  if (status === 404) {
    return { waitForCloseBroadcast: false, fallbackMs: 0, terminalReason: 'expired' };
  }
  if (status === 409) {
    return { waitForCloseBroadcast: false, fallbackMs: 0, terminalReason: 'decided_elsewhere' };
  }
  return { waitForCloseBroadcast: false, fallbackMs: 0, terminalReason: 'submit_failed' };
}

