// 承認の選択肢の文が「拒否」か「一度だけの承認」かを決める唯一の場所（監査 U9-S1 / U9-S3）。
//
// 承認する側の選択肢の文には、コマンドやパスがそのまま入る（例「Yes, and don't ask again for
// git push --no-verify」）。文のどこかに no・skip・abort があるかで決めると、その選択肢を
// 拒否と取り違え、承認だけの画面の Reject ボタンが恒久許可を送り、高リスクの長押しも外れていた。
// ここでは文の先頭の語だけで決める。恒久許可（always・don't ask・session など）は、
// rust/src/approval/selection.rs の is_explicit_positive_label と同じく、一度だけの承認に数えない。
//
// このモジュールは DOM に触らない（web/tests から直接試すため）。

const NEGATIVE_START = /^(?:no|deny|reject|cancel|decline|abort|skip|don't\s+(?:allow|run)|do\s+not\s+(?:allow|run)|拒否|許可しない|中止|いいえ)(?![a-z0-9])/;
const POSITIVE_START = /^(?:yes|allow|approve|run|proceed|continue|confirm|accept|execute|ok|許可|実行|続行|はい)(?![a-z0-9])/;
const STANDING = /always|don't\s+ask|dont\s+ask|do\s+not\s+ask|all\s+similar|session/;

function normalizeLabel(label: unknown): string {
  return String(label ?? '')
    .replace(/[’‘]/g, "'")
    .toLowerCase()
    .replace(/\s+/g, ' ')
    .trim()
    // 描画の名残（カーソル・番号）が付いていても先頭の語で決められるようにする。
    .replace(/^(?:[>❯›❱*•-]\s*)?(?:\d{1,2}[.)]\s*)?/, '');
}

/** 文の先頭が拒否の語で始まる選択肢。 */
export function isRejectOptionLabel(label: unknown): boolean {
  return NEGATIVE_START.test(normalizeLabel(label));
}

/** 文の先頭が承認の語で始まり、恒久許可を含まない選択肢。 */
export function isOneTimeApproveOptionLabel(label: unknown): boolean {
  const text = normalizeLabel(label);
  return !NEGATIVE_START.test(text) && POSITIVE_START.test(text) && !STANDING.test(text);
}

export interface ApprovalButtonPick<T> {
  approve: T | null;
  reject: T | null;
}

/**
 * 承認と拒否のボタンに使う選択肢。どちらも、ちょうど 1 つに決まるときだけ返す。
 * 決まらないときは両方 null（呼び出し側はフル Hub で答えてもらう）。
 */
export function pickApprovalButtons<T extends { num?: unknown; label?: unknown }>(
  options: readonly T[],
): ApprovalButtonPick<T> {
  const usable = options.filter((option) => option && typeof option.num === 'number');
  const rejects = usable.filter((option) => isRejectOptionLabel(option.label));
  const approves = usable.filter((option) => isOneTimeApproveOptionLabel(option.label));
  if (rejects.length !== 1 || approves.length !== 1) return { approve: null, reject: null };
  return { approve: approves[0], reject: rejects[0] };
}
