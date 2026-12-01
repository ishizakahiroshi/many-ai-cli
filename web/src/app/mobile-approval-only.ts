// P-81: PWA shortcut destination for clearing approvals with the smallest
// possible surface. It deliberately reuses sendChoice and P-09's guard.

import { approvalQuestionContext, pendingSessionIds, sessionTitle } from './approval-queue-tab.js';
import { pickApprovalButtons } from './approval-option-intent.js';
import { bindHighRiskApproval, isHighRiskApprovalSelection, pendingApprovalOptions, sendChoice } from './approval.js';
import { sessions } from './state.js';
import { escapeHtml } from './util.js';

const ROUTE = '/mobile/approvals';
// 2026-09-03: モードの記憶と復元を撤去した（docs/local/bugfix_mobile-approval-route-pins-hub_2026-09-03.md）。
// 旧実装はこのキーへ 'approval' を書き、以後ルートを開くたびに承認専用画面へ
// リダイレクトしていた。入口ボタンは 2026-07-12 に撤去済みだが、書き込み済みの値は
// 利用者のブラウザに残り続けて PC でもフル Hub を開けなくする。読まなくするだけでは
// 残骸が消えないので、初期化のたびに 1 度消して回収する。
const LEGACY_MODE_KEY = 'many-ai-cli.mobile.approval-only';

function isApprovalRoute(): boolean {
  return window.location.pathname.replace(/\/+$/, '') === ROUTE;
}

function dropLegacyMode(): void {
  try { localStorage.removeItem(LEGACY_MODE_KEY); } catch (_) {}
}

function fullHubUrl(): string {
  return `${window.location.origin}/${window.location.search}${window.location.hash}`;
}

// Audit U9-S1: the buttons send only an option whose first word approves once or
// rejects, each found exactly once; anything else is answered in the full Hub.
function selectOptions(id: number): { approve: any | null; reject: any | null } {
  const options = pendingApprovalOptions(id);
  if (!Array.isArray(options) || !(options as any[]).length || (options as any[]).some((option: any) => Array.isArray(option?.options))) {
    return { approve: null, reject: null };
  }
  return pickApprovalButtons(options as any[]);
}

// The button names the option it sends, so what is sent can be seen.
function choiceText(action: string, option: any): string {
  return `${action}: ${option.num}. ${String(option.label || '').trim()}`;
}

function optionButton(text: string, className: string, onClick: () => void): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = `ui-button ui-button--secondary ui-button--regular ui-button--touch ${className}`;
  button.textContent = text;
  button.addEventListener('click', onClick);
  return button;
}

function renderApprovalOnly(): void {
  const root = document.getElementById('mobile-approval-only');
  if (!root) return;
  root.replaceChildren();

  const heading = document.createElement('header');
  heading.className = 'mao-header';
  const title = document.createElement('div');
  title.innerHTML = '<strong>承認キュー</strong><span>外出先の詰まりを片づける</span>';
  const full = optionButton('フル Hub へ', 'mao-full-hub', () => window.location.assign(fullHubUrl()));
  heading.append(title, full);
  root.appendChild(heading);

  const ids = pendingSessionIds();
  if (ids.length === 0) {
    const empty = document.createElement('section');
    empty.className = 'mao-empty';
    empty.innerHTML = '<strong>✓ 詰まりはありません</strong><span>すべてのセッションが進行できます。</span>';
    root.appendChild(empty);
    return;
  }

  const list = document.createElement('main');
  list.className = 'mao-list';
  for (const id of ids) {
    const options = pendingApprovalOptions(id);
    const card = document.createElement('section');
    card.className = 'mao-card';
    const summary = Array.isArray(options) ? (options as any)._summary : null;
    const risk = summary?.risk === 'high' ? 'HIGH' : summary?.risk === 'low' ? 'LOW' : 'MID';
    const cardHeader = document.createElement('div');
    cardHeader.className = 'mao-card-header';
    cardHeader.innerHTML = `<span class="mao-risk mao-risk-${risk.toLowerCase()}">${risk}</span><strong>${escapeHtml(sessionTitle(sessions.get(id)))}</strong><span>#${id}</span>`;
    card.appendChild(cardHeader);
    const context = approvalQuestionContext(options);
    const prompt = document.createElement('p');
    prompt.className = 'mao-prompt';
    prompt.textContent = context.question || context.preamble || '承認待ちの内容を確認しています';
    card.appendChild(prompt);
    const selected = selectOptions(id);
    const actions = document.createElement('div');
    actions.className = 'mao-actions';
    if (selected.approve && selected.reject) {
      const approve = optionButton(choiceText('Approve', selected.approve), 'mao-approve', () => sendChoice(id, selected.approve.num));
      // P-09: high-risk positive actions must be held or confirmed (same check as the full Hub).
      if (isHighRiskApprovalSelection(id, selected.approve.num)) {
        bindHighRiskApproval(approve, id, selected.approve.num);
      }
      actions.appendChild(approve);
      actions.appendChild(optionButton(choiceText('Reject', selected.reject), 'mao-reject', () => sendChoice(id, selected.reject.num)));
    } else {
      const fallback = optionButton('フル Hub で回答', 'mao-full-hub', () => window.location.assign(fullHubUrl()));
      actions.appendChild(fallback);
    }
    card.appendChild(actions);
    list.appendChild(card);
  }
  root.appendChild(list);
}

export function initMobileApprovalOnly(): void {
  dropLegacyMode();
  if (!isApprovalRoute()) return;
  document.body.classList.add('mobile-approval-only-view');
  const root = document.createElement('div');
  root.id = 'mobile-approval-only';
  document.body.appendChild(root);
  renderApprovalOnly();
  window.addEventListener('approval-queue-updated', renderApprovalOnly);
}
