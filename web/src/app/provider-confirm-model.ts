// AI CLI の追加・削除を、本人が画面で確認するための表示モデル（DOM に触れない部分）。
//
// `many-ai-cli provider add` / `remove` を Hub のトークンだけで頼まれたとき、Hub はすぐには
// 反映せず、確認待ちとして画面へ知らせる（rust/src/hub/provider_confirmations.rs）。ここでは
// Hub が返す「何が起きるか」の要約を、画面で組める形に直す。要約は定義のコマンド・実行ファイルの
// 候補・引数・環境変数を全部含む（どれも fields の 1 件）。危険の判定は Hub が 1 か所で行い、
// 画面はその印をそのまま出す。

export interface ConfirmItem {
  text: string;
  dangerous: boolean;
}
export interface ConfirmField {
  // 定義の中の場所（例: launch.args、version_variants[0].launch.model_args）。
  path: string;
  group: 'command' | 'args' | 'env';
  items: ConfirmItem[];
  // 許可モードの名前（permissions.modes.<名前>、launch.permission_args.<名前>）。
  name: string;
  nameDangerous: boolean;
  notInChoices: boolean;
  dangerous: boolean;
}
export interface ConfirmSummary {
  kind: 'add' | 'remove';
  id: string;
  displayName: string;
  command: string;
  fields: ConfirmField[];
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
function field(value: unknown): ConfirmField | null {
  const raw = (value ?? {}) as Record<string, unknown>;
  const path = text(raw.path);
  if (!path) return null;
  const group = raw.group === 'command' || raw.group === 'env' ? raw.group : 'args';
  const items = Array.isArray(raw.items)
    ? raw.items.map((item) => {
        const entry = (item ?? {}) as Record<string, unknown>;
        return { text: text(entry.text), dangerous: entry.dangerous === true };
      })
    : [];
  return {
    path,
    group,
    items,
    name: text(raw.name),
    nameDangerous: raw.name_dangerous === true,
    notInChoices: raw.not_in_choices === true,
    dangerous: raw.dangerous === true,
  };
}

export function parseSummary(value: unknown): ConfirmSummary | null {
  const raw = (value ?? {}) as Record<string, unknown>;
  const kind = raw.kind === 'add' || raw.kind === 'remove' ? raw.kind : null;
  const id = text(raw.id);
  if (!kind || !id) return null;
  const fields = Array.isArray(raw.fields)
    ? raw.fields.map(field).filter((f): f is ConfirmField => f !== null)
    : [];
  return {
    kind,
    id,
    displayName: text(raw.display_name),
    command: text(raw.command),
    fields,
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

// 文字の並びを入れ替える制御文字（bidi）と、幅のない文字。見えないまま画面に出すと、
// コマンドや引数の見え方を本人に気づかれず入れ替えられるので、U+XXXX の形で見える文字にする。
const INVISIBLE = /[\u00AD\u034F\u061C\u115F\u1160\u17B4\u17B5\u180B-\u180E\u200B-\u200F\u202A-\u202E\u2060-\u206F\u3164\uFE00-\uFE0F\uFEFF\uFFA0]/g;
export function hasInvisible(value: string): boolean {
  return new RegExp(INVISIBLE.source).test(value);
}
export function showInvisible(value: string): string {
  return value.replace(INVISIBLE, (ch) => `⟦U+${ch.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0')}⟧`);
}

// 同じ依頼のダイアログを、本人が「あとで決める」で閉じた直後に開き直さない間隔。
export const REOPEN_INTERVAL_MS = 60_000;
// この依頼を今出してよいか。同じ id を最後に出してから間隔が空くまでは出さない。
export function dueForDisplay(id: string, shownAt: Map<string, number>, now: number): boolean {
  const last = shownAt.get(id);
  return last === undefined || now - last >= REOPEN_INTERVAL_MS;
}
