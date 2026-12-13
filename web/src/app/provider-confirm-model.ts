// AI CLI の追加・削除を、本人が画面で確認するための表示モデル（DOM に触れない部分）。
//
// `many-ai-cli provider add` / `remove` を Hub のトークンだけで頼まれたとき、Hub はすぐには
// 反映せず、確認待ちとして画面へ知らせる（rust/src/hub/provider_confirmations.rs）。ここでは
// Hub が返す「何が起きるか」の要約を、画面で組める形に直す。危険の判定は Hub が 1 か所で
// 行う（自動で許可する引数、宣言した選択肢に無い許可モード）。画面はその印をそのまま出す。

export interface ConfirmArg {
  text: string;
  dangerous: boolean;
  from: string;
}
export interface ConfirmMode {
  name: string;
  args: ConfirmArg[];
  dangerous: boolean;
  notInChoices: boolean;
}
export interface ConfirmSummary {
  kind: 'add' | 'remove';
  id: string;
  displayName: string;
  command: string;
  args: ConfirmArg[];
  modes: ConfirmMode[];
  update: { command: string; args: ConfirmArg[] } | null;
  humanOnly: boolean;
  dangerous: boolean;
}
export interface PendingConfirmation {
  id: string;
  expiresInSeconds: number;
  summary: ConfirmSummary;
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : '';
}
function args(value: unknown): ConfirmArg[] {
  if (!Array.isArray(value)) return [];
  return value.map((item) => {
    const entry = (item ?? {}) as Record<string, unknown>;
    return { text: text(entry.text), dangerous: entry.dangerous === true, from: text(entry.from) };
  });
}

export function parseSummary(value: unknown): ConfirmSummary | null {
  const raw = (value ?? {}) as Record<string, unknown>;
  const kind = raw.kind === 'add' || raw.kind === 'remove' ? raw.kind : null;
  const id = text(raw.id);
  if (!kind || !id) return null;
  const modes = Array.isArray(raw.permission_modes)
    ? raw.permission_modes.map((item) => {
        const mode = (item ?? {}) as Record<string, unknown>;
        return {
          name: text(mode.name),
          args: args(mode.args),
          dangerous: mode.dangerous === true,
          notInChoices: mode.not_in_choices === true,
        };
      })
    : [];
  const update = raw.update && typeof raw.update === 'object'
    ? { command: text((raw.update as Record<string, unknown>).command), args: args((raw.update as Record<string, unknown>).args) }
    : null;
  return {
    kind,
    id,
    displayName: text(raw.display_name),
    command: text(raw.command),
    args: args(raw.args),
    modes,
    update,
    humanOnly: raw.human_only === true,
    dangerous: raw.dangerous === true,
  };
}

// Hub の `GET /api/providers/confirmations` の応答を、確認待ちの一覧に直す。読めないものは捨てる。
export function parsePending(value: unknown): PendingConfirmation[] {
  const list = (value as { pending?: unknown } | null)?.pending;
  if (!Array.isArray(list)) return [];
  const out: PendingConfirmation[] = [];
  for (const item of list) {
    const entry = (item ?? {}) as Record<string, unknown>;
    const id = text(entry.id);
    const summary = parseSummary(entry.summary);
    if (!id || !summary) continue;
    out.push({ id, expiresInSeconds: typeof entry.expires_in_seconds === 'number' ? entry.expires_in_seconds : 0, summary });
  }
  return out;
}

// 承認・拒否の結果を画面に出す文言のキー。承認は Hub が実際に反映した結果（status）で決める。
export function decisionResultKey(action: 'approve' | 'deny', response: { ok: boolean; status: number }, applied: { status?: number } | null): string {
  if (action === 'deny') return response.ok ? 'provider_confirm_denied_done' : 'provider_confirm_failed';
  if (!response.ok) return response.status === 404 ? 'provider_confirm_gone' : 'provider_confirm_failed';
  const status = applied?.status ?? 0;
  return status >= 200 && status < 300 ? 'provider_confirm_applied' : 'provider_confirm_not_applied';
}
