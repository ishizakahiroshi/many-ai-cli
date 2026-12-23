// Browser-local sidebar buckets. Never add these fields to user-prefs' full-snapshot PUT.
// Placement/families come from buildSidebarTree; tabs only filter that authoritative tree.
import type { SessionSnapshot } from '../types/proto.js';
import { isValidTabName, type TabName } from './project-view-memory.js';
import { buildSidebarTree, flattenSidebarTree, type SidebarProjectNode } from './sidebar-tree.js';

export const SESSION_LIST_TABS_KEY = 'many-ai-cli-session-list-tabs-v1';
export const SESSION_LIST_TAB_DRAG = 'application/x-many-ai-cli-session-list-tab';
export const SESSION_LIST_CARD_DRAG = 'application/x-many-ai-cli-session-list-card';
export const SESSION_LIST_GROUP_DRAG = 'application/x-many-ai-cli-session-list-group';
/**
 * Same values and order as MultiPaneScope in multi-scope.ts. Kept here as a local copy so this
 * browser-local store never imports the multi-pane scope module (that file belongs to another change).
 */
export const SESSION_LIST_TAB_SCOPES = ['all', 'box', 'tab'] as const;
export type SessionListTabScope = (typeof SESSION_LIST_TAB_SCOPES)[number];
export interface SessionListTab { id: string; name: string; }
export interface SessionListTabState {
  version: 1;
  tabs: SessionListTab[];
  defaultId: string;
  selectedId: string;
  memberships: Record<string, string>;
  scroll: Record<string, number>;
  /** Per tab, the lifecycle identity of the session last opened while it belonged to that tab. */
  active: Record<string, string>;
  /** Per tab, the last view the user looked at. Missing means "keep the current view when switching". */
  views: Record<string, TabName>;
  /** Per tab, the multi scope pinned to that tab. Missing means "follow the device scope". */
  scopes: Record<string, SessionListTabScope>;
}
type StorageLike = Pick<Storage, 'getItem' | 'setItem'>;
const own = (value: object, key: string) => Object.prototype.hasOwnProperty.call(value, key);
const record = (value: unknown): Record<string, unknown> =>
  value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {};
const validIdentity = (key: string) => /^session:[1-9]\d*:.{1,256}$/.test(key) && Number.isSafeInteger(Number(key.split(':')[1]));
const validTabId = (id: unknown): id is string => typeof id === 'string' && /^[a-zA-Z0-9_-]{1,100}$/.test(id);
const validScope = (value: unknown): value is SessionListTabScope =>
  typeof value === 'string' && (SESSION_LIST_TAB_SCOPES as readonly string[]).includes(value);

/** Same lifecycle identity as pane placement. Missing timestamps never become durable memberships. */
export function sessionListIdentity(session: SessionSnapshot | undefined): string | null {
  if (!session || !Number.isSafeInteger(session.id) || session.id <= 0 ||
      typeof session.started_at !== 'string' || !session.started_at || session.started_at.length > 256) return null;
  return `session:${session.id}:${session.started_at}`;
}
export function normalizeSessionListTabs(raw: unknown, defaultName = 'Tab 1'): SessionListTabState {
  const source = record(raw);
  const data = source.version === undefined || source.version === 0 || source.version === 1 ? source : {};
  const tabs: SessionListTab[] = [];
  // Older local representations may keep memberships on each tab; bare numeric IDs are unsafe.
  const oldMembers: Array<[string, unknown[]]> = [];
  if (data.version === undefined || data.version === 0 || data.version === 1) {
    for (const candidate of Array.isArray(data.tabs) ? data.tabs : []) {
      const tab = record(candidate);
      if (!validTabId(tab.id) || tabs.some(item => item.id === tab.id)) continue;
      const name = typeof tab.name === 'string' ? tab.name.trim() : '';
      tabs.push({ id: tab.id, name: name || defaultName });
      if (Array.isArray(tab.sessions)) oldMembers.push([tab.id, tab.sessions]);
    }
  }
  if (!tabs.length) tabs.push({ id: 'tab-1', name: defaultName });
  const exists = (id: unknown): id is string => tabs.some(tab => tab.id === id);
  const defaultId = exists(data.defaultId) ? data.defaultId : tabs[0].id;
  const memberships: Record<string, string> = Object.create(null);
  for (const [id, keys] of oldMembers) {
    for (const key of keys) if (typeof key === 'string' && validIdentity(key) && !own(memberships, key)) memberships[key] = id;
  }
  for (const [key, id] of Object.entries(record(data.memberships))) {
    if (validIdentity(key)) memberships[key] = exists(id) ? id : defaultId;
  }
  const scroll: Record<string, number> = Object.create(null);
  for (const tab of tabs) {
    const value = record(data.scroll)[tab.id];
    scroll[tab.id] = typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : 0;
  }
  const active: Record<string, string> = Object.create(null);
  for (const tab of tabs) {
    const key = record(data.active)[tab.id];
    if (typeof key === 'string' && validIdentity(key)) active[tab.id] = key;
  }
  // Views/scopes were added without a version bump: an older value simply has neither and reads empty.
  const views: Record<string, TabName> = Object.create(null);
  for (const [id, view] of Object.entries(record(data.views))) {
    if (exists(id) && isValidTabName(view) && !own(views, id)) views[id] = view;
  }
  const scopes: Record<string, SessionListTabScope> = Object.create(null);
  for (const [id, scope] of Object.entries(record(data.scopes))) {
    if (exists(id) && validScope(scope) && !own(scopes, id)) scopes[id] = scope;
  }
  // An older nextNumber field (a lifetime counter) is dropped here and disappears on the next save.
  return { version: 1, tabs, defaultId, selectedId: exists(data.selectedId) ? data.selectedId : defaultId,
    memberships, scroll, active, views, scopes };
}
/** Numbered after the tabs that remain, so deleted tabs never push a fourth tab to "Tab 10"; a name still in use is skipped. */
export function nextSessionListTabName(state: SessionListTabState, format: (number: number) => string): string {
  const names = new Set(state.tabs.map(tab => tab.name));
  let number = state.tabs.length + 1;
  while (names.has(format(number))) number++;
  return format(number);
}
export function loadSessionListTabs(storage: StorageLike, defaultName: string): SessionListTabState {
  try { return normalizeSessionListTabs(JSON.parse(storage.getItem(SESSION_LIST_TABS_KEY) || 'null'), defaultName); }
  catch { return normalizeSessionListTabs(null, defaultName); }
}
export function saveSessionListTabs(storage: StorageLike, state: SessionListTabState): boolean {
  try { storage.setItem(SESSION_LIST_TABS_KEY, JSON.stringify(state)); return true; }
  catch { return false; }
}
export function addSessionListTab(state: SessionListTabState, name: string, uniqueId: string): SessionListTab | null {
  if (!name.trim() || !validTabId(uniqueId) || state.tabs.some(tab => tab.id === uniqueId)) return null;
  const tab = { id: uniqueId, name: name.trim() };
  state.tabs.push(tab);
  state.selectedId = tab.id;
  state.scroll[tab.id] = 0;
  return tab;
}
export function renameSessionListTab(state: SessionListTabState, id: string, name: string): boolean {
  const tab = state.tabs.find(tab => tab.id === id);
  if (!tab || !name.trim()) return false;
  tab.name = name.trim();
  return true;
}
/** Destination is mandatory even when currently disconnected: hidden saved members must survive too. */
export function deleteSessionListTab(state: SessionListTabState, id: string, destination: string): boolean {
  if (state.tabs.length <= 1 || id === destination || !state.tabs.some(tab => tab.id === id) ||
      !state.tabs.some(tab => tab.id === destination)) return false;
  for (const key of Object.keys(state.memberships)) {
    if (state.memberships[key] === id) state.memberships[key] = destination;
  }
  if (state.defaultId === id) state.defaultId = destination;
  if (state.selectedId === id) state.selectedId = destination;
  state.tabs = state.tabs.filter(tab => tab.id !== id);
  delete state.scroll[id];
  delete state.active[id];
  delete state.views[id];
  delete state.scopes[id];
  return true;
}
/** Remember the view a tab last showed. Unknown tab IDs and view names are ignored. */
export function rememberSessionListView(state: SessionListTabState, tabId: string, viewName: TabName): boolean {
  if (!isValidTabName(viewName) || !state.tabs.some(tab => tab.id === tabId) || state.views[tabId] === viewName) return false;
  state.views[tabId] = viewName;
  return true;
}
/** The view a tab last showed. null means "no memory", i.e. keep the current view instead of falling back. */
export function restoreViewFor(state: SessionListTabState, tabId: string): TabName | null {
  return own(state.views, tabId) && isValidTabName(state.views[tabId]) ? state.views[tabId] : null;
}
/** Pin a multi scope to one tab. Unknown tab IDs and scope values are ignored; false when unchanged. */
export function pinSessionListScope(state: SessionListTabState, tabId: string, scope: SessionListTabScope): boolean {
  if (!validScope(scope) || !state.tabs.some(tab => tab.id === tabId) || state.scopes[tabId] === scope) return false;
  state.scopes[tabId] = scope;
  return true;
}
/** Remove a tab's pinned scope, letting it follow the device scope again. False when nothing was pinned. */
export function unpinSessionListScope(state: SessionListTabState, tabId: string): boolean {
  if (!own(state.scopes, tabId)) return false;
  delete state.scopes[tabId];
  return true;
}
export function reorderSessionListTab(state: SessionListTabState, id: string, target: string, after: boolean): boolean {
  if (id === target || !state.tabs.some(tab => tab.id === id) || !state.tabs.some(tab => tab.id === target)) return false;
  const [tab] = state.tabs.splice(state.tabs.findIndex(tab => tab.id === id), 1);
  state.tabs.splice(state.tabs.findIndex(tab => tab.id === target) + (after ? 1 : 0), 0, tab);
  return true;
}
/** No pruning against an incomplete startup/reconnect map. Only observed ID reuse proves a stale identity. */
export function reconcileSessionListTabs(state: SessionListTabState, sessions: SessionSnapshot[]): boolean {
  let changed = false;
  const live = new Map(sessions.map(session => [session.id, sessionListIdentity(session)]));
  for (const key of Object.keys(state.memberships)) {
    const id = Number(key.split(':')[1]);
    const identity = live.get(id);
    if (identity && identity !== key) { delete state.memberships[key]; changed = true; }
  }
  return changed;
}
/** Whole families, including collapsed grandchildren, as decided by the one sidebar tree. */
export function sessionListFamilies(sessions: SessionSnapshot[]): Map<number, number[]> {
  const result = new Map<number, number[]>();
  for (const project of buildSidebarTree({ sessions, order: [] })) {
    for (const root of project.children) {
      const ids = flattenSidebarTree([{ ...project, children: [root] }]);
      for (const id of ids) result.set(id, ids);
    }
  }
  return result;
}
export function sessionListOwners(state: SessionListTabState, sessions: SessionSnapshot[]): Map<number, string> {
  const byId = new Map(sessions.map(session => [session.id, session]));
  const owners = new Map<number, string>();
  for (const [id, family] of sessionListFamilies(sessions)) {
    const key = sessionListIdentity(byId.get(family[0]));
    const saved = key ? state.memberships[key] : undefined;
    owners.set(id, state.tabs.some(tab => tab.id === saved) ? saved! : state.defaultId);
  }
  return owners;
}
/** A display orphan is visible, but it is not proof that the whole family can be moved. */
export function canMoveSessionListFamily(sessions: SessionSnapshot[], id: number): boolean {
  const byId = new Map(sessions.map(session => [session.id, session]));
  let current = byId.get(id);
  const seen = new Set<number>();
  while (current) {
    if (seen.has(current.id)) return false;
    seen.add(current.id);
    const parent = Number(current.parent_session_id || 0);
    if (!parent) return !!sessionListIdentity(current);
    current = byId.get(parent);
  }
  return false;
}
export function moveSessionListFamily(state: SessionListTabState, sessions: SessionSnapshot[], id: number, target: string): boolean {
  if (!state.tabs.some(tab => tab.id === target) || !canMoveSessionListFamily(sessions, id)) return false;
  const family = sessionListFamilies(sessions).get(id);
  if (!family) return false;
  const byId = new Map(sessions.map(session => [session.id, session]));
  const rootKey = sessionListIdentity(byId.get(family[0]));
  if (!rootKey) return false; // Wait for lifecycle metadata rather than keying a reusable ID.
  for (const member of family) {
    const key = sessionListIdentity(byId.get(member));
    if (key) state.memberships[key] = target;
  }
  return true;
}
/** Roots of one project that the given tab currently owns, as decided by the one sidebar tree. */
export function sessionListProjectRoots(state: SessionListTabState, sessions: SessionSnapshot[],
    projectKey: string, tabId: string): number[] {
  const project = buildSidebarTree({ sessions, order: [] }).find(item => item.key === projectKey);
  if (!project) return [];
  const owners = sessionListOwners(state, sessions);
  return project.children.map(root => root.id).filter(id => owners.get(id) === tabId);
}
/**
 * Move every root family of one project that belongs to fromTabId into target, leaving the same
 * project's roots in other tabs alone. Unresolvable families are skipped; false when nothing moved.
 */
export function moveSessionListProject(state: SessionListTabState, sessions: SessionSnapshot[],
    projectKey: string, fromTabId: string, target: string): boolean {
  if (!state.tabs.some(tab => tab.id === target)) return false;
  let moved = false;
  for (const root of sessionListProjectRoots(state, sessions, projectKey, fromTabId)) {
    if (sessionListOwners(state, sessions).get(root) === target) continue;
    if (moveSessionListFamily(state, sessions, root, target)) moved = true;
  }
  return moved;
}
/** Record an opened session under the tab that owns it. Without a lifecycle identity nothing is kept. */
export function rememberSessionListActive(state: SessionListTabState, sessions: SessionSnapshot[], id: number): boolean {
  const key = sessionListIdentity(sessions.find(session => session.id === id));
  const owner = sessionListOwners(state, sessions).get(id);
  if (!key || !owner || state.active[owner] === key) return false;
  state.active[owner] = key;
  return true;
}
/**
 * The session a tab shows when the user switches to it: the one last opened there while it still
 * belongs to the tab, otherwise the first in sidebar order. null only for a tab without sessions.
 */
export function sessionListTabSession(state: SessionListTabState, sessions: SessionSnapshot[], tabId: string, order: number[]): number | null {
  const owners = sessionListOwners(state, sessions);
  const key = state.active[tabId];
  const remembered = key ? sessions.find(session => sessionListIdentity(session) === key) : undefined;
  if (remembered && owners.get(remembered.id) === tabId) return remembered.id;
  return order.find(id => owners.get(id) === tabId) ?? null;
}
/** Pick a neighbor in the selected tab first, preferring the same project within that tab. */
export function sessionListCloseNeighbor<T extends { id: number }>(ordered: T[], closingId: number,
    inSelectedTab: (session: T) => boolean, sameProject: (session: T) => boolean): number | null {
  const local = ordered.filter(inSelectedTab);
  const scope = local.some(session => session.id !== closingId) ? local : ordered;
  const project = scope.filter(sameProject);
  const pool = project.some(session => session.id === closingId) && project.length > 1 ? project : scope;
  const index = pool.findIndex(session => session.id === closingId);
  if (index > 0) return pool[index - 1].id;
  if (index === 0 && pool.length > 1) return pool[1].id;
  return null;
}
export function filterSessionListTree(tree: SidebarProjectNode[], owners: Map<number, string>, tabId: string): SidebarProjectNode[] {
  return tree.map(project => ({ ...project, children: project.children
    .filter(root => owners.get(root.id) === tabId)
    .map(root => ({ ...root, children: root.children.filter(child => owners.get(child.id) === tabId) })) }))
    .filter(project => project.children.length > 0);
}
function sessionListWaiting(session: SessionSnapshot, pending: (id: number) => boolean): boolean {
  return !!(session.awaiting_user || session.awaiting_approval || session.activity?.awaiting_user ||
    session.activity?.awaiting_approval || session.state === 'waiting' || pending(session.id));
}
export function sessionListWaitingCounts(state: SessionListTabState, sessions: SessionSnapshot[], pending: (id: number) => boolean = () => false): Map<string, number> {
  const counts = new Map(state.tabs.map(tab => [tab.id, 0]));
  const owners = sessionListOwners(state, sessions);
  for (const session of sessions) {
    if (sessionListWaiting(session, pending)) {
      const owner = owners.get(session.id) || state.defaultId;
      counts.set(owner, (counts.get(owner) || 0) + 1);
    }
  }
  return counts;
}

// Sessions that finished a turn and have not been opened since ("newly stopped"). The tab badge
// counts them and their cards draw the standby dot yellow, so both always agree. Browser-local like
// the tabs, keyed by lifecycle identity so a reused numeric ID never inherits a mark.
export const SESSION_LIST_STOPPED_KEY = 'many-ai-cli-session-list-stopped-v1';
const STOPPED_LIMIT = 200;
export function loadSessionListStopped(storage: StorageLike): Set<string> {
  try {
    const raw = JSON.parse(storage.getItem(SESSION_LIST_STOPPED_KEY) || 'null');
    const keys = (Array.isArray(raw) ? raw : []).filter((key): key is string => typeof key === 'string' && validIdentity(key));
    return new Set(keys.slice(-STOPPED_LIMIT));
  } catch { return new Set(); }
}
export function saveSessionListStopped(storage: StorageLike, unseen: Set<string>): boolean {
  try { storage.setItem(SESSION_LIST_STOPPED_KEY, JSON.stringify([...unseen])); return true; }
  catch { return false; }
}
/**
 * Record one observed turn end of a session the user is not looking at (the caller decides that).
 * Sessions in the selected tab are marked too: seeing the list is not opening the session.
 */
export function noteSessionListStopped(sessions: SessionSnapshot[], unseen: Set<string>, id: number): boolean {
  const key = sessionListIdentity(sessions.find(session => session.id === id));
  if (!key) return false;
  unseen.delete(key);
  unseen.add(key);
  while (unseen.size > STOPPED_LIMIT) unseen.delete(unseen.values().next().value!);
  return true;
}
/** The session was opened (shown in the terminal). Returns whether a mark was removed. */
export function clearSessionListStopped(sessions: SessionSnapshot[], unseen: Set<string>, id: number): boolean {
  const key = sessionListIdentity(sessions.find(session => session.id === id));
  return !!key && unseen.delete(key);
}
/** A marked session shows the mark only while it is plain standby (not running, not waiting on the user). */
export function isSessionListStoppedShown(session: SessionSnapshot | undefined, unseen: Set<string>,
    pending: (id: number) => boolean = () => false): boolean {
  const key = sessionListIdentity(session);
  return !!key && unseen.has(key) && (session!.state || 'standby') === 'standby' && !sessionListWaiting(session!, pending);
}
/**
 * One pass per render. A mark ends only when the session is opened (clearSessionListStopped) or its
 * ID is reused. Running again or waiting on the user hides it without ending it: a short redraw
 * must not erase it, and a session nobody opened is still unopened when it stops again.
 * Absent sessions keep their mark, like memberships, because startup/reconnect maps can be incomplete.
 */
export function settleSessionListStopped(state: SessionListTabState, sessions: SessionSnapshot[], unseen: Set<string>,
    pending: (id: number) => boolean = () => false): { counts: Map<string, number>; changed: boolean } {
  const counts = new Map(state.tabs.map(tab => [tab.id, 0]));
  const owners = sessionListOwners(state, sessions);
  const live = new Map(sessions.map(session => [session.id, session]));
  let changed = false;
  for (const key of [...unseen]) {
    const session = live.get(Number(key.split(':')[1]));
    if (!session) continue;
    if (sessionListIdentity(session) !== key) {
      unseen.delete(key);
      changed = true;
      continue;
    }
    if (!isSessionListStoppedShown(session, unseen, pending)) continue;
    const owner = owners.get(session.id) || state.defaultId;
    counts.set(owner, (counts.get(owner) || 0) + 1);
  }
  return { counts, changed };
}

// ---- 会話ごとの「前に居たタブ」（最近の会話タブ） ----------------------------------
// タブの構成はこのブラウザだけにあるので、会話の行の番号との対もここに持つ。
// 動いているセッションは行の番号を知らないため、始めた時刻・AI・フォルダ（DB の行と同じ文字列）で
// 控えておき、そのセッションが行として返ってきたときに行の番号へ結ぶ。
export const CONVERSATION_TABS_KEY = 'many-ai-cli-conversation-tabs-v1';
const CONVERSATION_ROWS_LIMIT = 5000;
const CONVERSATION_LIVE_LIMIT = 500;
export interface ConversationTabs {
  /** 行の番号 → タブ ID。 */
  rows: Record<string, string>;
  /** 始めた時刻|AI|フォルダ → タブ ID。空文字は「別のタブに同じ組があり決められない」。 */
  live: Record<string, string>;
}
export interface ConversationRef { session_db_id: number; started_at: string; provider: string; cwd: string; }
const conversationKey = (s: { started_at?: string; provider?: string; cwd?: string }) =>
  s.started_at ? `${s.started_at}|${s.provider || ''}|${s.cwd || ''}` : '';
function trimOldest(map: Record<string, string>, limit: number): void {
  const keys = Object.keys(map);
  for (const key of keys.slice(0, Math.max(0, keys.length - limit))) delete map[key];
}
export function loadConversationTabs(storage: StorageLike): ConversationTabs {
  const out: ConversationTabs = { rows: {}, live: {} };
  try {
    const raw = record(JSON.parse(storage.getItem(CONVERSATION_TABS_KEY) || 'null'));
    for (const part of ['rows', 'live'] as const) {
      for (const [key, id] of Object.entries(record(raw[part]))) {
        if (id === '' || validTabId(id)) out[part][key] = id as string;
      }
    }
  } catch { /* 壊れていたら空から */ }
  return out;
}
export function saveConversationTabs(storage: StorageLike, map: ConversationTabs): boolean {
  trimOldest(map.rows, CONVERSATION_ROWS_LIMIT);
  trimOldest(map.live, CONVERSATION_LIVE_LIMIT);
  try { storage.setItem(CONVERSATION_TABS_KEY, JSON.stringify(map)); return true; }
  catch { return false; }
}
/** 今動いている（一覧に居る）親セッションのタブを控える。変わったら true。 */
export function noteConversationTabs(map: ConversationTabs, state: SessionListTabState, sessions: SessionSnapshot[]): boolean {
  const owners = sessionListOwners(state, sessions);
  const current = new Map<string, string>();
  for (const session of sessions) {
    const key = conversationKey(session);
    const owner = owners.get(session.id);
    if (!key || !owner || Number(session.parent_session_id || 0)) continue;
    const seen = current.get(key);
    current.set(key, seen === undefined || seen === owner ? owner : '');
  }
  let changed = false;
  for (const [key, tab] of current) {
    if (map.live[key] === tab) continue;
    delete map.live[key];
    map.live[key] = tab;
    changed = true;
  }
  return changed;
}
/** 控えた分を行の番号へ結ぶ。変わったら true。 */
export function bindConversationTabs(map: ConversationTabs, refs: ConversationRef[]): boolean {
  let changed = false;
  for (const ref of refs) {
    const tab = map.live[conversationKey(ref)];
    if (tab === undefined) continue;
    const id = String(ref.session_db_id);
    if (tab) { if (map.rows[id] !== tab) { map.rows[id] = tab; changed = true; } }
    else if (own(map.rows, id)) { delete map.rows[id]; changed = true; }
  }
  return changed;
}
/** その会話が前に居たタブ。記録が無いか、タブが消えていれば null。 */
export function conversationTab(map: ConversationTabs, state: SessionListTabState, sessionDbId: number): string | null {
  const id = map.rows[String(sessionDbId)];
  return state.tabs.some(tab => tab.id === id) ? id : null;
}
