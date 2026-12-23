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
  // 認めると、本人が画面の前にいなくても、看板で任された仕事でこの AI の会話を Hub が開き、
  // 最初の頼みを送る（unattended_board_runs）。
  unattendedBoardRuns: boolean;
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
    unattendedBoardRuns: raw.unattended_board_runs === true,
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
  // 404 は、その依頼が Hub にもう無い（答え済みか時間切れ）。送れなかったのではない。
  if (!response.ok) return response.status === 404 ? 'provider_confirm_gone' : 'provider_confirm_failed';
  if (action === 'deny') return 'provider_confirm_denied_done';
  const status = applied?.status ?? 0;
  return status >= 200 && status < 300 ? 'provider_confirm_applied' : 'provider_confirm_not_applied';
}

// 見えない文字を U+XXXX の形で見せる処理は、承認カード・子の起動・relay の確認と共通の部品
// （visible-text.ts）にある。ここからも同じ名前で使えるようにしておく。
export { hasInvisible, showInvisible } from './visible-text.js';

// 同じ依頼のダイアログを、本人が「あとで決める」で閉じた直後に開き直さない間隔。
export const REOPEN_INTERVAL_MS = 60_000;
// この依頼を今出してよいか。同じ id を最後に出してから間隔が空くまでは出さない。
export function dueForDisplay(id: string, shownAt: Map<string, number>, now: number): boolean {
  const last = shownAt.get(id);
  return last === undefined || now - last >= REOPEN_INTERVAL_MS;
}

// 待っている依頼のうち、今出してよい最初の 1 件。「あとで決める」で閉じた依頼は間隔が空くまで
// 飛ばし、その後ろに待っている依頼を出す（先頭の 1 件だけを見ると、2 件目が出なくなる）。
export function nextDueConfirmation(list: PendingConfirmation[], shownAt: Map<string, number>, now: number): PendingConfirmation | null {
  return list.find((pending) => pending.expiresInSeconds > 0 && dueForDisplay(pending.id, shownAt, now)) ?? null;
}

// 開いている確認を、Hub の時間切れに合わせて閉じるまでの時間（ミリ秒）。Hub の秒数をそのまま使う。
export function expiryDelayMs(pending: PendingConfirmation): number {
  return Math.max(0, Math.floor(pending.expiresInSeconds * 1000));
}
