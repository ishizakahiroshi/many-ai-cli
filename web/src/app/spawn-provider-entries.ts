// spawn-provider-entries.ts — 「＋新しいセッション」の AI の一覧（spawn-panel.ts のドロップダウン）に
// 並べる項目と、その HTML。DOM に触らない（依存は呼び出し側が渡す）。
//
// 端末の AI は、ネイティブの <select id="spawn-provider"> の選択肢がそのまま項目になる（選ぶと、その AI
// が起動の対象になる）。ACP の AI（人が直接操作する会話で、端末ではない）は <select> に入れず、端末の AI
// の後ろに区切りを挟んで並べる。選んでも起動の対象にはならず、「エージェントセッション」の画面を、
// その AI を選んだ状態で開くだけ（many-ai-cli#59）。<select> に入らないので、端末の起動の要求に ACP の
// id が載る道は無い。自動の経路（子・relay・定期実行）から外す決まりは orchestration-roles.ts と Hub の
// まま変えない。
//
// 一覧は「定義がある」ことしか示さない。この環境で起動できるか・ログインできているかは、開始してみるまで
// 分からないので、ここでは言わない（PATH に実行ファイルが無いときの「未検出」だけは端末の AI と同じに出す）。
//
// ACP の AI が 1 本も無いときは、項目も HTML も、この分け方を入れる前と同じになる。

export type SpawnProviderEntryKind = 'terminal' | 'agent-session';

export type SpawnProviderEntry = {
  value: string;
  label: string;
  kind: SpawnProviderEntryKind;
  // 一覧の <li> の id（aria-activedescendant が指す）。並びの番号から作る。
  id: string;
};

// 区切りの見出しの id。ACP の項目は aria-describedby でこれを指し、読み上げでも「エージェント
// セッションの画面で開く」と分かるようにする。
export const SPAWN_PROVIDER_AGENT_GROUP_ID = 'spawn-provider-agent-session-group';

export const SPAWN_PROVIDER_AGENT_GROUP_KEY = 'spawn_provider_agent_session_group';

// 端末の AI の項目だけを選ぶ CSS の選択子。並べ替え（ドラッグ）と並び順の保存は、この項目だけが対象。
export const SPAWN_PROVIDER_TERMINAL_ITEM_SELECTOR = '.spawn-provider-option:not([data-kind="agent-session"])';

type Choice = { value: string; label: string };

// 端末の AI（並べ替え済み）のあとに、ACP の AI を並べる。端末の AI と同じ id の ACP の項目と、
// 空の id・重なりは捨てる。
export function spawnProviderEntries(
  terminal: ReadonlyArray<Choice>,
  agentSessions: ReadonlyArray<Choice>,
): SpawnProviderEntry[] {
  const taken = new Set(terminal.map((entry) => entry.value));
  const acp: Choice[] = [];
  for (const entry of agentSessions) {
    if (!entry.value || taken.has(entry.value)) continue;
    taken.add(entry.value);
    acp.push(entry);
  }
  return [
    ...terminal.map((entry) => ({ value: entry.value, label: entry.label, kind: 'terminal' as const })),
    ...acp.map((entry) => ({ value: entry.value, label: entry.label, kind: 'agent-session' as const })),
  ].map((entry, index) => ({ ...entry, id: `spawn-provider-option-${index}` }));
}

export type SpawnProviderListView = {
  // ネイティブの <select> の値（起動の対象）。ACP の項目は、これに一致しても選択中にしない。
  selectedValue: string;
  // キーボードで指している項目の番号。一覧が閉じているときは -1。
  activeIndex: number;
  // PATH に実行ファイルが見つからない AI か（「未検出」の印を付ける）。
  missing: (value: string) => boolean;
  iconHtml: (value: string) => string;
  escapeHtml: (text: string) => string;
  t: (key: string) => string;
};

function missingBadge(view: SpawnProviderListView, missing: boolean): string {
  return missing
    ? `<span class="spawn-provider-option-missing">${view.escapeHtml(view.t('spawn_cli_missing_badge'))}</span>`
    : '';
}

function terminalItemHtml(entry: SpawnProviderEntry, index: number, view: SpawnProviderListView): string {
  const selected = entry.value === view.selectedValue;
  const active = index === view.activeIndex;
  const missing = view.missing(entry.value);
  return (
    `<li id="${entry.id}" class="spawn-provider-option${selected ? ' is-selected' : ''}${active ? ' is-active' : ''}${missing ? ' is-missing' : ''}" ` +
    `role="option" aria-selected="${selected ? 'true' : 'false'}" data-value="${view.escapeHtml(entry.value)}" draggable="true" tabindex="-1">` +
    `<span class="spawn-provider-option-icon" aria-hidden="true">${view.iconHtml(entry.value)}</span>` +
    `<span class="spawn-provider-option-label">${view.escapeHtml(entry.label)}</span>` +
    missingBadge(view, missing) +
    `<span class="spawn-provider-option-check" aria-hidden="true">${selected ? '✓' : ''}</span>` +
    `</li>`
  );
}

// ACP の項目。選択中にはならない（起動の対象にしない）ので、✓ の代わりに「別の画面で開く」の印（↗）を出す。
// 並べ替えの対象にもしない（draggable="false"）。
function agentSessionItemHtml(entry: SpawnProviderEntry, index: number, view: SpawnProviderListView): string {
  const active = index === view.activeIndex;
  const missing = view.missing(entry.value);
  return (
    `<li id="${entry.id}" class="spawn-provider-option spawn-provider-option--agent-session${active ? ' is-active' : ''}${missing ? ' is-missing' : ''}" ` +
    `role="option" aria-selected="false" aria-describedby="${SPAWN_PROVIDER_AGENT_GROUP_ID}" ` +
    `data-value="${view.escapeHtml(entry.value)}" data-kind="agent-session" draggable="false" tabindex="-1">` +
    `<span class="spawn-provider-option-icon" aria-hidden="true">${view.iconHtml(entry.value)}</span>` +
    `<span class="spawn-provider-option-label">${view.escapeHtml(entry.label)}</span>` +
    missingBadge(view, missing) +
    `<span class="spawn-provider-option-check spawn-provider-option-opens" aria-hidden="true">↗</span>` +
    `</li>`
  );
}

// 区切りの見出し。選べる項目ではないので role="presentation"。読み上げは、ACP の項目の
// aria-describedby から届く（見出しそのものは一覧の項目として読ませない）。
function agentSessionGroupHtml(view: SpawnProviderListView): string {
  return (
    `<li id="${SPAWN_PROVIDER_AGENT_GROUP_ID}" class="spawn-provider-group" role="presentation" aria-hidden="true">` +
    `${view.escapeHtml(view.t(SPAWN_PROVIDER_AGENT_GROUP_KEY))}</li>`
  );
}

export function spawnProviderListHtml(entries: ReadonlyArray<SpawnProviderEntry>, view: SpawnProviderListView): string {
  let html = '';
  let grouped = false;
  entries.forEach((entry, index) => {
    if (entry.kind === 'agent-session') {
      if (!grouped) {
        grouped = true;
        html += agentSessionGroupHtml(view);
      }
      html += agentSessionItemHtml(entry, index, view);
      return;
    }
    html += terminalItemHtml(entry, index, view);
  });
  return html;
}
