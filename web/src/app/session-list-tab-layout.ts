// Desktop placement of the session list tab bar. Mobile drawers keep the top strip.
export type SessionListTabLayout = 'top' | 'left' | 'right' | 'bottom';
// Where the tab cluster sits inside a vertical rail (left/right layouts only).
export type SessionListTabVAlign = 'top' | 'center' | 'bottom';

const STORAGE_KEY = 'sessionListTabsLayout';
const VALIGN_STORAGE_KEY = 'sessionListTabsVAlign';
const DESKTOP_QUERY = '(min-width: 721px) and (not (pointer: coarse))';
// Size of the vertical rail tabs, as a multiple of their base height (24px .. 72px).
const SCALE_STORAGE_KEY = 'sessionListTabsScale';
export const MIN_RAIL_TAB_SCALE = 1;
export const MAX_RAIL_TAB_SCALE = 3;

function parseLayout(value: string | null): SessionListTabLayout {
  if (value === 'vertical') return 'left'; // Original left-rail preference.
  if (value === 'left' || value === 'right' || value === 'bottom') return value;
  return 'top'; // Includes the original horizontal preference.
}

function parseVAlign(value: string | null): SessionListTabVAlign {
  if (value === 'center' || value === 'bottom') return value;
  return 'top';
}

function readLayout(): SessionListTabLayout {
  try { return parseLayout(localStorage.getItem(STORAGE_KEY)); }
  catch { return 'top'; }
}

function readVAlign(): SessionListTabVAlign {
  try { return parseVAlign(localStorage.getItem(VALIGN_STORAGE_KEY)); }
  catch { return 'top'; }
}

let preferredLayout: SessionListTabLayout = 'top';
let preferredVAlign: SessionListTabVAlign = 'top';

function clampRailTabScale(value: number): number {
  if (!Number.isFinite(value)) return MIN_RAIL_TAB_SCALE;
  return Math.round(Math.min(MAX_RAIL_TAB_SCALE, Math.max(MIN_RAIL_TAB_SCALE, value)) * 10000) / 10000;
}

/** One mouse notch (deltaY ±100px) changes the size by 10%, like the input buttons. */
export function nextRailTabScale(current: number, deltaPx: number): number {
  return clampRailTabScale(current * Math.pow(1.1, -deltaPx / 100));
}

function readScale(): number {
  try { return clampRailTabScale(Number(localStorage.getItem(SCALE_STORAGE_KEY) ?? MIN_RAIL_TAB_SCALE)); }
  catch { return MIN_RAIL_TAB_SCALE; }
}

let railTabScale = MIN_RAIL_TAB_SCALE;

function applyScale(): void {
  document.getElementById('session-list')?.style.setProperty('--rail-tab-scale', String(railTabScale));
}

// Ctrl+wheel (⌘+wheel on macOS) over the vertical rail resizes its tabs. The whole rail counts, not
// only the tabs themselves: tabs move while resizing, and a gap under the pointer must not zoom the page.
function onRailWheel(event: WheelEvent): void {
  if (!event.ctrlKey && !event.metaKey) return;
  if (!isSessionListTabsVertical()) return;
  if (!(event.target instanceof Element) || !event.target.closest('#session-list-tab-bar')) return;
  event.preventDefault();
  event.stopPropagation();
  if (!event.deltaY) return;
  const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 33
    : event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? 400 : 1;
  railTabScale = nextRailTabScale(railTabScale, event.deltaY * unit);
  try {
    if (railTabScale === MIN_RAIL_TAB_SCALE) localStorage.removeItem(SCALE_STORAGE_KEY);
    else localStorage.setItem(SCALE_STORAGE_KEY, String(railTabScale));
  } catch { /* Keep the size for this page when storage is unavailable. */ }
  applyScale();
}

export function isSessionListTabsVertical(): boolean {
  return document.getElementById('session-list')?.classList.contains('tabs-vertical') ?? false;
}

function applyLayout(): void {
  const desktop = window.matchMedia?.(DESKTOP_QUERY).matches;
  const position = desktop ? preferredLayout : 'top';
  const vertical = position === 'left' || position === 'right';
  const sidebar = document.getElementById('session-list');
  if (sidebar) {
    sidebar.dataset.tabPosition = position;
    sidebar.dataset.tabValign = preferredVAlign;
    sidebar.classList.toggle('tabs-vertical', vertical);
  }
  document.getElementById('session-list-tabs')?.setAttribute('aria-orientation', vertical ? 'vertical' : 'horizontal');
  for (const select of layoutSelectors()) select.value = preferredLayout;
  for (const select of valignSelectors()) select.value = preferredVAlign;
}

function layoutSelectors(): NodeListOf<HTMLSelectElement> {
  return document.querySelectorAll<HTMLSelectElement>('#session-tab-position, #session-list-tab-layout-select');
}

function valignSelectors(): NodeListOf<HTMLSelectElement> {
  return document.querySelectorAll<HTMLSelectElement>('#session-tab-valign, #session-list-tab-valign-select');
}

export function initSessionListTabLayout(): void {
  preferredLayout = readLayout();
  preferredVAlign = readVAlign();
  railTabScale = readScale();
  applyLayout();
  applyScale();
  // Window capture runs before the terminal's document-level wheel handler.
  window.addEventListener('wheel', onRailWheel, { passive: false, capture: true });
  for (const select of layoutSelectors()) {
    select.addEventListener('change', () => {
      preferredLayout = parseLayout(select.value);
      try {
        if (preferredLayout === 'top') localStorage.removeItem(STORAGE_KEY);
        else localStorage.setItem(STORAGE_KEY, preferredLayout);
      } catch { /* Keep the choice for this page when storage is unavailable. */ }
      applyLayout();
    });
  }
  for (const select of valignSelectors()) {
    select.addEventListener('change', () => {
      preferredVAlign = parseVAlign(select.value);
      try {
        if (preferredVAlign === 'top') localStorage.removeItem(VALIGN_STORAGE_KEY);
        else localStorage.setItem(VALIGN_STORAGE_KEY, preferredVAlign);
      } catch { /* Keep the choice for this page when storage is unavailable. */ }
      applyLayout();
    });
  }
  window.matchMedia?.(DESKTOP_QUERY).addEventListener('change', applyLayout);
}
